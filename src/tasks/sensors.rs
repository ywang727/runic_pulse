use crate::resource::Sensors;

use bme280::{Bme280Builder, Bme280I2C, FilterMode, Normal, OsrsH, OsrsP, OsrsT, TsbMode};
use embassy_embedded_hal::shared_bus::asynch::i2c::I2cDevice;
use embassy_nrf::twim::{self, Twim};
use embassy_nrf::{bind_interrupts, peripherals};
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::Duration;
use static_cell::StaticCell;
use statig::prelude::*;

use veml6030::builder::VemlBuilder;
use veml6030::regs::{ALSGain, ALSIt};
use veml6030::sensor::Veml6030;

bind_interrupts!(struct Irqs {
    TWISPI0 => twim::InterruptHandler<peripherals::TWISPI0>;
});

#[derive(Clone, Copy, defmt::Format, PartialEq)]
pub enum SensorError {
    Timeout,
    I2cError,
}

#[derive(Clone, Copy, defmt::Format, PartialEq)]
pub enum SensorAck {
    OneShot(SensorsData),
    Ok,
    Error,
}

#[derive(Clone, Copy)]
pub struct SensorConfig {
    pub mode: SensorMode,
    pub ack: &'static Signal<ThreadModeRawMutex, SensorAck>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SensorMode {
    OneShot,
    Stop,
}

pub struct SensorContext {
    sensor_res: Sensors,
}

impl SensorContext {
    pub fn new(sensor_res: Sensors) -> Self {
        Self { sensor_res }
    }
}

pub type I2c1Bus = Mutex<NoopRawMutex, Twim<'static>>;
pub type SharedI2c = I2cDevice<'static, NoopRawMutex, Twim<'static>>;

pub static SENSOR_SIGNAL: Signal<ThreadModeRawMutex, SensorConfig> = Signal::new();

pub struct SensorFSM {
    pub veml6030: Veml6030<SharedI2c>,
    pub bme280: Bme280I2C<SharedI2c, Normal>,
    pub current_config: Option<SensorConfig>,
}

impl SensorFSM {
    pub async fn new(ctx: SensorContext) -> Self {
        let (veml_i2c, bme_i2c) = sensor_task_init(ctx);

        let veml6030 = match VemlBuilder::new(veml_i2c, 0x48)
            .gain(ALSGain::AlsX2)
            .integration_time(ALSIt::It100ms)
            .build()
            .await
        {
            Ok(s) => s,
            Err(e) => {
                defmt::panic!("VEML6030 init failed: {:?}", e);
            }
        };

        let mut bme280 = Bme280Builder::new()
            .oversampling_temp(OsrsT::X2)
            .oversampling_pressure(OsrsP::X16)
            .oversampling_humidity(OsrsH::X1)
            .filter(FilterMode::F4)
            .standby(TsbMode::SB125)
            .build_i2c(bme_i2c, 0x77);

        if let Err(e) = bme280.init().await {
            defmt::error!("BME280 Init failed: {:?}", defmt::Debug2Format(&e));
        }

        embassy_time::Timer::after(Duration::from_millis(500)).await;

        defmt::info!("Entering Normal Mode...");
        let normal_sensor = match bme280.into_normal_mode().await {
            Ok(s) => s,
            Err(e) => {
                defmt::panic!("Failed to enter Normal Mode: {:?}", defmt::Debug2Format(&e));
            }
        };

        Self {
            veml6030,
            bme280: normal_sensor,
            current_config: None,
        }
    }

    async fn read_veml6030(&mut self) -> Result<u16, SensorError> {
        // Read ALS value. VEML6030 crate has read_als() method.
        match embassy_time::with_timeout(Duration::from_millis(200), self.veml6030.read_als()).await
        {
            Ok(Ok(val)) => Ok(val),
            Ok(Err(_)) => Err(SensorError::I2cError),
            Err(_) => Err(SensorError::Timeout),
        }
    }

    async fn read_bme280(&mut self) -> Result<(f32, f32, f32), SensorError> {
        match embassy_time::with_timeout(Duration::from_millis(2000), async {
            self.bme280.read_all().await
        })
        .await
        {
            Ok(Ok(val)) => Ok(val),
            Ok(Err(_)) => Err(SensorError::I2cError),
            Err(_) => Err(SensorError::Timeout),
        }
    }
}

#[derive(Clone, Copy)]
pub enum SensorEvent {
    Configure(SensorConfig),
    Done,
}

impl SensorFSM {
    async fn after_transition(&mut self, source: &State, target: &State, _context: &mut ()) {
        defmt::info!("SensorFSM: State [{}] -> [{}]", source, target);
    }

    // async fn before_transition(&mut self, source: &State, target: &State, _context: &mut ()) {
    //     defmt::info!("SensorFSM: transitioning from {} to {}", source, target);
    // }
}

#[state_machine(
    initial = "State::stop()",
    state(derive(Debug, defmt::Format, PartialEq)),
    superstate(derive(Debug, defmt::Format)),
    after_transition = "Self::after_transition",
    //before_transition = "Self::before_transition"
)]
impl SensorFSM {
    // ---------------------------------------------
    // Stop State
    // ---------------------------------------------
    #[action]
    async fn enter_stop(&mut self) {
        defmt::info!("Entered Stop state");
        if let Some(config) = self.current_config {
            if matches!(config.mode, SensorMode::Stop) {
                config.ack.signal(SensorAck::Ok);
            }
        }
    }

    #[state(entry_action = "enter_stop")]
    async fn stop(&mut self, event: &SensorEvent) -> Outcome<State> {
        match event {
            SensorEvent::Configure(config) => {
                self.current_config = Some(*config);
                match config.mode {
                    SensorMode::OneShot => Transition(State::one_shot()),
                    SensorMode::Stop => {
                        // Already stopped, signal ack immediately
                        config.ack.signal(SensorAck::Ok);
                        Handled
                    }
                }
            }
            _ => Super,
        }
    }

    // ---------------------------------------------
    // OneShot State
    // ---------------------------------------------
    #[action]
    async fn enter_one_shot(&mut self) {
        defmt::info!("SensorFSM: Entered OneShot state");
        if let Some(config) = self.current_config {
            let mut data = SensorsData::default();

            // Read VEML6030
            match self.read_veml6030().await {
                Ok(val) => {
                    defmt::info!("VEML6030 Reading: {}", val);
                    data.lux = Some(val);
                }
                Err(e) => {
                    defmt::error!("VEML6030 error: {:?}", e);
                }
            }

            // Read BME280
            match self.read_bme280().await {
                Ok((temp, pressure, humidity)) => {
                    defmt::info!(
                        "BME280: temp={}, pressure={}, humidity={}",
                        temp,
                        pressure,
                        humidity
                    );
                    data.temp = Some(temp);
                    data.pressure = Some(pressure);
                    data.humidity = Some(humidity);
                }
                Err(e) => {
                    defmt::error!("BME280 error: {:?}", e);
                }
            }

            config.ack.signal(SensorAck::OneShot(data));
        }
    }

    #[state(entry_action = "enter_one_shot")]
    async fn one_shot(&mut self, event: &SensorEvent) -> Outcome<State> {
        match event {
            SensorEvent::Configure(config) => {
                self.current_config = Some(*config);
                match config.mode {
                    SensorMode::OneShot => Transition(State::one_shot()),
                    SensorMode::Stop => Transition(State::stop()),
                }
            }
            SensorEvent::Done => Transition(State::stop()),
        }
    }
}

#[embassy_executor::task]
pub async fn sensors_task(ctx: SensorContext) {
    defmt::info!("Sensor task started");
    let mut state_machine = SensorFSM::new(ctx).await.state_machine();

    loop {
        match state_machine.state() {
            State::Stop {} => {
                // Wait for configuration in Stop state
                let config = SENSOR_SIGNAL.wait().await;
                state_machine.handle(&SensorEvent::Configure(config)).await;
            }
            State::OneShot {} => {
                // Immediately transition back to Stop after doing the entry action work
                state_machine.handle(&SensorEvent::Done).await;
            }
        }
    }
}

fn sensor_task_init(ctx: SensorContext) -> (SharedI2c, SharedI2c) {
    let res = ctx.sensor_res;

    let config = twim::Config::default();
    static RAM_BUFFER: StaticCell<[u8; 16]> = StaticCell::new();
    // Shared I2C bus
    let i2c = Twim::new(
        res.i2cid,
        Irqs,
        res.sda,
        res.scl,
        config,
        RAM_BUFFER.init([0; 16]),
    );

    static I2C_BUS_CELL: StaticCell<I2c1Bus> = StaticCell::new();
    let i2c_bus = I2C_BUS_CELL.init(Mutex::new(i2c));

    let veml6030_i2c = I2cDevice::new(i2c_bus);
    let bme280_i2c = I2cDevice::new(i2c_bus);

    (veml6030_i2c, bme280_i2c)
}

#[derive(Debug, Clone, Copy, PartialEq, defmt::Format, Default)]
pub struct SensorsData {
    pub temp: Option<f32>,
    pub humidity: Option<f32>,
    pub pressure: Option<f32>,
    pub lux: Option<u16>,
}

// ---------------------------------------------------------------------------
// Public Interface
// --------------------------------------------------------------------------

pub async fn sensors_oneshot_read() -> Result<SensorsData, SensorError> {
    static ACK_SIGNAL: Signal<ThreadModeRawMutex, SensorAck> = Signal::new();

    SENSOR_SIGNAL.signal(SensorConfig {
        mode: SensorMode::OneShot,
        ack: &ACK_SIGNAL,
    });

    match embassy_time::with_timeout(Duration::from_secs(3), ACK_SIGNAL.wait()).await {
        Ok(SensorAck::OneShot(data)) => Ok(data),
        Ok(SensorAck::Error) => {
            defmt::error!("FSM reported hardware error");
            Err(SensorError::I2cError)
        }
        _ => {
            defmt::error!("response timeout");
            Err(SensorError::Timeout)
        }
    }
}
