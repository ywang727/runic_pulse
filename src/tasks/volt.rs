use crate::resource::AdcVolt;
use embassy_futures::select::{Either, select};
use embassy_nrf::bind_interrupts;
use embassy_nrf::saadc::{
    ChannelConfig, Config, Gain, Reference, Resistor, Saadc, Time, VddhDiv5Input,
};

use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::channel::Sender as EmbassySender;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};
use statig::prelude::*;

pub struct VoltContext {
    pub adc: AdcVolt,
}

impl VoltContext {
    pub fn new(adc: AdcVolt) -> Self {
        Self { adc }
    }
}

#[derive(Clone, Copy, defmt::Format, PartialEq)]
pub enum VoltAck {
    OneShot(f32),
    Ok,
    Error,
}

#[derive(Clone, Copy, Debug, defmt::Format, PartialEq)]
pub enum VoltError {
    Timeout,
    HardwareError,
    InvalidResponse,
}

#[derive(Clone, Copy)]
pub enum VoltMode {
    OneShot,
    Repeat {
        interval: Duration,
        sender: EmbassySender<'static, ThreadModeRawMutex, f32, 4>,
    },
    Stop,
}

impl defmt::Format for VoltMode {
    fn format(&self, fmt: defmt::Formatter) {
        match self {
            VoltMode::OneShot => defmt::write!(fmt, "OneShot"),
            VoltMode::Repeat { interval, .. } => {
                defmt::write!(fmt, "Repeat {{ interval: {} }}", interval)
            }
            VoltMode::Stop => defmt::write!(fmt, "Stop"),
        }
    }
}

#[derive(Clone, Copy)]
pub struct VoltConfig {
    pub mode: VoltMode,
    pub ack: &'static Signal<ThreadModeRawMutex, VoltAck>,
}

pub static VOLT_SIGNAL: Signal<ThreadModeRawMutex, VoltConfig> = Signal::new();

bind_interrupts!(struct Irqs {
    SAADC => embassy_nrf::saadc::InterruptHandler;
});

pub struct VoltFSM {
    pub saadc: Saadc<'static, 1>,
    pub current_config: Option<VoltConfig>,
}

impl VoltFSM {
    pub fn new(ctx: VoltContext) -> Self {
        let mut channel_config = ChannelConfig::single_ended(VddhDiv5Input);

        channel_config.gain = Gain::GAIN1_2;
        channel_config.reference = Reference::INTERNAL;
        channel_config.resistor = Resistor::BYPASS;
        channel_config.time = Time::_20US;

        let config = Config::default();
        let saadc = Saadc::new(ctx.adc.saadc, Irqs, config, [channel_config]);

        Self {
            saadc,
            current_config: None,
        }
    }

    async fn read_voltage(&mut self) -> Result<f32, ()> {
        let mut buf = [0; 1];
        // 50ms 底层硬件超时保护
        match embassy_time::with_timeout(Duration::from_millis(50), self.saadc.sample(&mut buf))
            .await
        {
            Ok(_) => {
                let raw_val = buf[0] as f32;
                let vddh = (raw_val * 0.6) / (4095.0 * 0.5 * 0.2);
                Ok(vddh)
            }
            Err(_) => {
                defmt::error!("SAADC hardware sample TIMEOUT!");
                Err(())
            }
        }
    }
}

#[derive(Clone, Copy)]
pub enum VoltEvent {
    Configure(VoltConfig),
    Tick,
    Done,
}

#[state_machine(
    initial = "State::stop()",
    state(derive(Debug, defmt::Format, PartialEq)),
    superstate(derive(Debug, defmt::Format)),
    after_transition = "Self::after_transition",
    //before_transition = "Self::before_transition"
)]
impl VoltFSM {
    // ---------------------------------------------
    // Stop State
    // ---------------------------------------------
    #[action]
    async fn enter_stop(&mut self) {
        defmt::info!("Entered Stop state");
        if let Some(config) = self.current_config {
            if matches!(config.mode, VoltMode::Stop) {
                config.ack.signal(VoltAck::Ok);
            }
        }
    }

    #[state(entry_action = "enter_stop")]
    async fn stop(&mut self, event: &VoltEvent) -> Outcome<State> {
        match event {
            VoltEvent::Configure(config) => {
                self.current_config = Some(*config);
                match config.mode {
                    VoltMode::OneShot => Transition(State::one_shot()),
                    VoltMode::Repeat { .. } => Transition(State::repeat()),
                    VoltMode::Stop => {
                        // Already stopped, signal ack immediately
                        config.ack.signal(VoltAck::Ok);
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
        defmt::info!("VoltFSM: Entered OneShot state");
        if let Some(config) = self.current_config {
            match self.read_voltage().await {
                Ok(val) => {
                    let volt = (val * 100.0) as i32 as f32 / 100.0;
                    defmt::info!("VoltFSM: voltage = {}V", volt);
                    config.ack.signal(VoltAck::OneShot(volt));
                }
                Err(_) => {
                    config.ack.signal(VoltAck::Error);
                }
            }
        }
    }

    #[state(entry_action = "enter_one_shot")]
    async fn one_shot(&mut self, event: &VoltEvent) -> Outcome<State> {
        match event {
            VoltEvent::Configure(config) => {
                self.current_config = Some(*config);
                match config.mode {
                    VoltMode::OneShot => Transition(State::one_shot()),
                    VoltMode::Repeat { .. } => Transition(State::repeat()),
                    VoltMode::Stop => Transition(State::stop()),
                }
            }
            VoltEvent::Done => Transition(State::stop()),
            _ => Super,
        }
    }

    // ---------------------------------------------
    // Repeat State
    // ---------------------------------------------
    #[action]
    async fn enter_repeat(&mut self) {
        defmt::info!("Entered Repeat state");
        if let Some(config) = self.current_config {
            if let VoltMode::Repeat { sender, .. } = config.mode {
                match self.read_voltage().await {
                    Ok(val) => {
                        defmt::info!("Initial Repeat measurement: val={}", val);
                        let _ = sender.try_send(val);
                        config.ack.signal(VoltAck::Ok);
                    }
                    Err(_) => {
                        config.ack.signal(VoltAck::Error);
                    }
                }
            }
        }
    }

    #[state(entry_action = "enter_repeat")]
    async fn repeat(&mut self, event: &VoltEvent) -> Outcome<State> {
        match event {
            VoltEvent::Configure(config) => {
                self.current_config = Some(*config);
                match config.mode {
                    VoltMode::OneShot => Transition(State::one_shot()),
                    VoltMode::Repeat { .. } => Transition(State::repeat()),
                    VoltMode::Stop => Transition(State::stop()),
                }
            }
            VoltEvent::Tick => {
                if let Some(config) = self.current_config {
                    if let VoltMode::Repeat { sender, .. } = config.mode {
                        if let Ok(val) = self.read_voltage().await {
                            defmt::info!("Periodic Repeat measurement: Voltage = {}V", val);
                            // Periodic data goes solely to the sender
                            let _ = sender.try_send(val);
                        }
                    }
                }
                Handled
            }
            _ => Super,
        }
    }
}

impl VoltFSM {
    async fn after_transition(&mut self, source: &State, target: &State, _context: &mut ()) {
        defmt::info!("VoltFSM:  State [{}] -> [{}]", source, target);
    }

    // async fn before_transition(&mut self, source: &State, target: &State, _context: &mut ()) {
    //     defmt::info!("VoltFSM: transitioning from {} to {}", source, target);
    // }
}

/// 任务入口，该任务中包含了状态机
#[embassy_executor::task]
pub async fn volt_task(ctx: VoltContext) {
    defmt::info!("Volt measuring task started");
    let mut state_machine = VoltFSM::new(ctx).state_machine();

    loop {
        match state_machine.state() {
            State::Stop {} => {
                // Wait for configuration in Stop state
                let config = VOLT_SIGNAL.wait().await;
                state_machine.handle(&VoltEvent::Configure(config)).await;
            }
            State::OneShot {} => {
                // Immediately transition back to Stop after doing the entry action work
                state_machine.handle(&VoltEvent::Done).await;
            }
            State::Repeat {} => {
                // Get the Repeat interval from current_config
                let interval = state_machine
                    .current_config
                    .as_ref()
                    .and_then(|c| match c.mode {
                        VoltMode::Repeat { interval, .. } => Some(interval),
                        _ => None,
                    })
                    .unwrap_or(Duration::from_secs(1));

                match select(VOLT_SIGNAL.wait(), Timer::after(interval)).await {
                    Either::First(new_config) => {
                        state_machine
                            .handle(&VoltEvent::Configure(new_config))
                            .await;
                    }
                    Either::Second(_) => {
                        state_machine.handle(&VoltEvent::Tick).await;
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Public Interface
// --------------------------------------------------------------------------

pub async fn volt_oneshot_read() -> Result<f32, VoltError> {
    static ACK_SIGNAL: Signal<ThreadModeRawMutex, VoltAck> = Signal::new();

    VOLT_SIGNAL.signal(VoltConfig {
        mode: VoltMode::OneShot,
        ack: &ACK_SIGNAL,
    });

    match embassy_time::with_timeout(Duration::from_secs(1), ACK_SIGNAL.wait()).await {
        Ok(VoltAck::OneShot(val)) => Ok(val),
        Ok(VoltAck::Error) => {
            defmt::error!("volt_oneshot_read: FSM reported hardware error");
            Err(VoltError::HardwareError)
        }
        Ok(_) => {
            defmt::error!("volt_oneshot_read: invalid ack received");
            Err(VoltError::InvalidResponse)
        }
        Err(_) => {
            defmt::error!("volt_oneshot_read: response timeout (volt_task might be dead)");
            Err(VoltError::Timeout)
        }
    }
}

/// 启动周期性测量模式，测量数据将流入传入的 sender，带有超时保护
pub async fn volt_repeat_start(
    interval: Duration,
    sender: EmbassySender<'static, ThreadModeRawMutex, f32, 4>,
) -> Result<(), VoltError> {
    static ACK_SIGNAL: Signal<ThreadModeRawMutex, VoltAck> = Signal::new();

    VOLT_SIGNAL.signal(VoltConfig {
        mode: VoltMode::Repeat { interval, sender },
        ack: &ACK_SIGNAL,
    });

    match embassy_time::with_timeout(Duration::from_secs(1), ACK_SIGNAL.wait()).await {
        Ok(VoltAck::Ok) => Ok(()),
        Ok(VoltAck::Error) => {
            defmt::error!("volt_repeat_start: FSM reported hardware error during initialization");
            Err(VoltError::HardwareError)
        }
        Ok(_) => {
            defmt::error!("volt_repeat_start: invalid ack received");
            Err(VoltError::InvalidResponse)
        }
        Err(_) => {
            defmt::error!("volt_repeat_start: response timeout");
            Err(VoltError::Timeout)
        }
    }
}

/// 停止电压测量任务，带有超时保护
pub async fn volt_stop() -> Result<(), VoltError> {
    static ACK_SIGNAL: Signal<ThreadModeRawMutex, VoltAck> = Signal::new();

    VOLT_SIGNAL.signal(VoltConfig {
        mode: VoltMode::Stop,
        ack: &ACK_SIGNAL,
    });

    match embassy_time::with_timeout(Duration::from_secs(1), ACK_SIGNAL.wait()).await {
        Ok(VoltAck::Ok) => Ok(()),
        Ok(VoltAck::Error) => {
            defmt::error!("reported hardware error");
            Err(VoltError::HardwareError)
        }
        Ok(_) => {
            defmt::error!("invalid ack received");
            Err(VoltError::InvalidResponse)
        }
        Err(_) => {
            defmt::error!("response timeout");
            Err(VoltError::Timeout)
        }
    }
}
