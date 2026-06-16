use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_nrf::uarte::{self, Uarte};
use embassy_nrf::{bind_interrupts, peripherals};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};
use statig::prelude::*;

use crate::resource::BG95;
use crate::tasks::at;
use crate::tasks::at::{AtError, RegStatus, ResponseBuf, Urc};

use crate::tasks::gps::{GpsAck, GpsCmd};
use crate::tasks::gps::{gps_cmd_send, gps_task};
use crate::tasks::lte_manager::{LteEvent, LteManagerCmd, lte_init, urc};
use crate::tasks::timer::LTE_PSM_WAIT_TIMER_ID;

use crate::tasks::lte_manager::LteStatus;

// ---------------------------------------------------------------------------
// External Signals and Commands for the LTE Manager
// ---------------------------------------------------------------------------

static LTE_SIGNAL: Signal<ThreadModeRawMutex, LteManagerCmd> = Signal::new();

// ---------------------------------------------------------------------------
// FSM Event Queue and Definition
// ---------------------------------------------------------------------------

static EVENT_CHANNEL: Channel<ThreadModeRawMutex, LteEvent, 8> = Channel::new();

pub struct LteFSM {
    pub pwrkey: Output<'static>,
    pub rstn: Output<'static>,
    pub pwrctrl: Output<'static>,
    pub at: at::AtParserHandle,
    pub lte_status: &'static Signal<ThreadModeRawMutex, LteStatus>,
    pub modem_info: Option<lte_init::ModemInfo>,
}

impl LteFSM {
    pub fn new(
        pwrkey: Output<'static>,
        rstn: Output<'static>,
        pwrctrl: Output<'static>,
        at: at::AtParserHandle,
        lte_status: &'static Signal<ThreadModeRawMutex, LteStatus>,
    ) -> Self {
        Self {
            pwrkey,
            rstn,
            pwrctrl,
            at,
            lte_status,
            modem_info: None,
        }
    }

    async fn send_lte_status_to_app(&self, status: LteStatus) {
        self.lte_status.signal(status);
    }
}

#[state_machine(
    initial = "State::pwr_off()",
    state(derive(Debug, defmt::Format, PartialEq, Clone, Copy)),
    superstate(derive(Debug, defmt::Format)),
    after_transition = "Self::after_transition",
    //before_transition = "Self::before_transition"
)]
impl LteFSM {
    // ---------------------------------------------
    // PwrOff State
    // ---------------------------------------------
    #[action]
    async fn enter_pwr_off(&mut self) {
        defmt::info!("Entered PwrOff state");
        self.pwrctrl.set_low();
    }

    #[state(entry_action = "enter_pwr_off")]
    async fn pwr_off(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::Start(config) => {
                defmt::info!("PowerOnCmd received with config: {:?}, pulsing pwrkey pin...", config);
                match config.proto {
                    crate::tasks::lte_manager::TransProto::Coap => {
                        crate::tasks::lte_manager::comm::set_protocol(0);
                        crate::tasks::lte_manager::comm::set_coap_config(config.host.as_str(), config.port);
                    }
                    crate::tasks::lte_manager::TransProto::Mqtt => {
                        crate::tasks::lte_manager::comm::set_protocol(1);
                        crate::tasks::lte_manager::comm::set_mqtt_config(config.host.as_str(), config.port);
                    }
                }
                // Turn on BG95 power supply control
                self.pwrctrl.set_high();
                Timer::after(Duration::from_millis(2000)).await;

                self.pwrkey.set_high();
                Timer::after(Duration::from_millis(600)).await;
                self.pwrkey.set_low();
                Transition(State::booting())
            }
            _ => Super,
        }
    }

    // ---------------------------------------------
    // Booting State
    // ---------------------------------------------
    #[action]
    async fn enter_booting(&mut self) {
        defmt::info!("Entered Booting state, waiting for APP RDY URC...");
        crate::tasks::timer::start_timer(
            LTE_PSM_WAIT_TIMER_ID,
            Duration::from_secs(10),
            &GENERAL_TIMEOUT,
        );
    }

    #[action]
    fn exit_booting(&mut self) {
        crate::tasks::timer::cancel_timer(LTE_PSM_WAIT_TIMER_ID);
    }

    #[state(
        superstate = "global",
        entry_action = "enter_booting",
        exit_action = "exit_booting"
    )]
    async fn booting(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::AppRdyReceived => {
                defmt::info!("Boot confirmed via APP RDY");
                Transition(State::pwr_on())
            }
            LteEvent::Timeout => {
                defmt::error!("Boot timeout");
                // return status to APP
                self.lte_status.signal(LteStatus::PowerOnFailed);
                Transition(State::idle())
            }
            _ => Super,
        }
    }

    // ---------------------------------------------
    // PSM  State
    // ---------------------------------------------
    #[action]
    async fn enter_psm(&mut self) {
        defmt::info!("Entering PSM state");

        //wait for PSM urc and comfirm then sleep here
    }

    #[state(entry_action = "enter_psm")]
    async fn psm(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::Start(config) => {
                defmt::info!("WakeupCmd received with config: {:?}, pulsing pwrkey pin...", config);
                match config.proto {
                    crate::tasks::lte_manager::TransProto::Coap => {
                        crate::tasks::lte_manager::comm::set_protocol(0);
                        crate::tasks::lte_manager::comm::set_coap_config(config.host.as_str(), config.port);
                    }
                    crate::tasks::lte_manager::TransProto::Mqtt => {
                        crate::tasks::lte_manager::comm::set_protocol(1);
                        crate::tasks::lte_manager::comm::set_mqtt_config(config.host.as_str(), config.port);
                    }
                }
                // toggle pwrkey to wake up from psm
                self.pwrkey.set_high();
                Timer::after(Duration::from_millis(500)).await;
                self.pwrkey.set_low();
                Transition(State::waiting())
            }
            _ => Super,
        }
    }
    // ---------------------------------------------
    // Waiting State
    // ---------------------------------------------
    #[action]
    async fn enter_waiting(&mut self) {
        defmt::info!("Entered waiting state");
        crate::tasks::timer::start_timer(
            LTE_PSM_WAIT_TIMER_ID,
            Duration::from_secs(5),
            &GENERAL_TIMEOUT,
        );
    }

    #[action]
    fn exit_waiting(&mut self) {
        crate::tasks::timer::cancel_timer(LTE_PSM_WAIT_TIMER_ID);
    }

    #[state(
        superstate = "global",
        entry_action = "enter_waiting",
        exit_action = "exit_waiting"
    )]
    async fn waiting(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::Timeout => {
                defmt::info!("Waked up from PSM");
                Transition(State::pwr_on())
            }
            _ => Super,
        }
    }

    // ---------------------------------------------
    // PwrOn State
    // ---------------------------------------------
    #[action]
    async fn enter_pwr_on(&mut self) {
        defmt::info!("Entered PwrOn state, sending AT initialization...");
        match lte_init::modem_init(&self.at).await {
            Ok(_) => {
                defmt::info!("Modem initialization success");
                match lte_init::query_modem_info(&self.at).await {
                    Ok(info) => {
                        defmt::info!("Queried modem info successfully: {:?}", info);
                        self.modem_info = Some(info.clone());
                        crate::tasks::datahub::store_lte(info).await;
                    }
                    Err(e) => {
                        defmt::error!("Failed to query modem info: {:?}", e);
                    }
                }
                let _ = EVENT_CHANNEL.sender().try_send(LteEvent::LteModeOk);
            }
            Err(e) => {
                //even if some at cmds failed ,still move on ,just report it
                defmt::warn!("Some Modem initialization cmd failed: {:?}", e);
                let _ = EVENT_CHANNEL.sender().try_send(LteEvent::LteModeOk);
            }
        }
    }

    #[state(superstate = "global", entry_action = "enter_pwr_on")]
    async fn pwr_on(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::LteModeOk => Transition(State::gps_mode()),

            _ => Super,
        }
    }

    // ---------------------------------------------
    // GpsMode State
    // ---------------------------------------------
    #[action]
    fn enter_gps_mode(&mut self) {
        defmt::info!("Entered GpsMode, requesting GPS info...");
        gps_cmd_send(GpsCmd::GetGps {
            timeout: Duration::from_secs(60),
        });
    }

    #[state(superstate = "global", entry_action = "enter_gps_mode")]
    async fn gps_mode(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::GpsResult(ack) => {
                match ack {
                    GpsAck::Success(fix) => {
                        defmt::info!("GPS query returned valid GPS data: {:?}", fix);
                        if let Some(gps_data) = crate::tasks::gps::parse_gps_loc(&fix.loc) {
                            crate::tasks::datahub::store_gps(gps_data).await;
                        } else {
                            defmt::error!("Failed to parse GPS location string: {}", fix.loc);
                        }

                        if let Some(ts) = crate::tasks::time_sync::parse_gps_time(&fix.loc) {
                            defmt::info!(
                                "GPS time synced successfully: {} (seconds since epoch)",
                                ts
                            );
                            crate::tasks::time_sync::set_system_time(ts);
                        } else {
                            defmt::warn!("Failed to parse UTC time from GPS response");
                        }
                    }
                    GpsAck::Timeout => {
                        defmt::warn!("GPS query timed out");
                    }
                    GpsAck::ConfigFailed => {
                        defmt::error!("GPS query configuration failed");
                    }
                }
                Transition(State::lte_mode())
            }
            _ => Super,
        }
    }

    // ---------------------------------------------
    // LteMode State
    // ---------------------------------------------
    #[action]
    async fn enter_lte_mode(&mut self) {
        defmt::info!("Entered LteMode, setting modem CFUN to LTE...");
        const MAX_RETRIES: usize = 3;
        let mut success = false;

        for attempt in 1..=MAX_RETRIES {
            let res: Result<ResponseBuf, AtError> =
                self.at.send_ok("AT+CFUN=1", Duration::from_secs(5)).await;
            match res {
                Ok(_) => {
                    defmt::info!("CFUN=1 success (attempt {})", attempt);
                    success = true;
                    break;
                }
                Err(e) => {
                    defmt::warn!(
                        "CFUN=1 failed (attempt {}/{}): {:?}",
                        attempt,
                        MAX_RETRIES,
                        e
                    );
                    if attempt < MAX_RETRIES {
                        Timer::after(Duration::from_secs(1)).await;
                    }
                }
            }
        }

        if success {
            let _ = EVENT_CHANNEL.sender().try_send(LteEvent::LteModeOk);
        } else {
            defmt::error!("CFUN=1 permanently failed after {} retries", MAX_RETRIES);
            let _ = EVENT_CHANNEL.sender().try_send(LteEvent::EnterLteModeError);
        }
    }

    #[state(superstate = "global", entry_action = "enter_lte_mode")]
    async fn lte_mode(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::LteModeOk => Transition(State::registered()),
            LteEvent::EnterLteModeError => {
                defmt::error!("enter_lte_mode permanently failed");
                self.send_lte_status_to_app(LteStatus::ModemInitFailed)
                    .await;
                Transition(State::idle())
            }
            _ => Super,
        }
    }

    // ---------------------------------------------
    // register State
    // ---------------------------------------------
    #[action]
    async fn enter_registered(&mut self) {
        defmt::info!("Entered registered state, applying modem configurations...");
        //let cmds = ["AT+CEREG?", "AT+QCFG=\"nwscanseq\",0203"];
        //let mut ok = true;

        let ret = self
            .at
            .send_poll(
                "AT+CEREG?",
                Duration::from_millis(100),
                Duration::from_millis(1000),
                Duration::from_secs(60),
                |resp: &ResponseBuf| {
                    for line in resp {
                        if line.starts_with("+CEREG:") {
                            let rest = &line["+CEREG:".len()..];
                            // 提取第二个字段 <stat>
                            if let Some(parts) = rest.split(',').nth(1) {
                                if let Ok(stat) = parts.trim().parse::<u8>() {
                                    let status = RegStatus::from_u8(stat);
                                    // 1 代表注册本地网络，5 代表注册漫游网络
                                    if status == RegStatus::Home || status == RegStatus::Roaming {
                                        return Some(true);
                                    }
                                }
                            }
                        }
                    }
                    None
                },
            )
            .await;

        if ret.is_ok() {
            defmt::info!("Configuration commands applied successfully");
            let _ = EVENT_CHANNEL.sender().try_send(LteEvent::ConfigOk);
        } else {
            defmt::error!("Modem configuration failed");
            let _ = EVENT_CHANNEL.sender().try_send(LteEvent::ErrorOccurred);
        }
    }

    #[state(superstate = "global", entry_action = "enter_registered")]
    async fn registered(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::ConfigOk => Transition(State::connected()),

            _ => Super,
        }
    }

    // ---------------------------------------------
    // Connected State
    // ---------------------------------------------
    #[action]
    async fn enter_connected(&mut self) {
        defmt::info!("Entered Connected state, checking registration...");
        let res = self
            .at
            .send_parse("AT+CEREG?", Duration::from_secs(2), |resp| {
                for line in resp {
                    if line.starts_with("+CEREG:") {
                        let rest = &line["+CEREG:".len()..];
                        if let Some(parts) = rest.split(',').nth(1) {
                            if let Ok(stat) = parts.trim().parse::<u8>() {
                                let status = RegStatus::from_u8(stat);
                                if status == RegStatus::Home || status == RegStatus::Roaming {
                                    return Some(true);
                                }
                            }
                        }
                    }
                }
                None
            })
            .await;

        if let Ok(true) = res {
            defmt::info!("Already registered on EPS network");
            let _ = EVENT_CHANNEL.sender().try_send(LteEvent::ConnectedOk);
        } else {
            defmt::info!("Not yet registered, waiting for URC...");
        }
    }

    #[state(superstate = "global", entry_action = "enter_connected")]
    async fn connected(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::ConnectedOk => {
                defmt::info!("Network connection confirmed");

                // Only query network time via AT+CCLK? if GPS did not already sync time
                if !crate::tasks::time_sync::is_time_synced() {
                    defmt::info!("Time not synced yet, querying network time...");
                    let time_res = self
                        .at
                        .send_parse("AT+CCLK?", Duration::from_secs(2), |resp| {
                            for line in resp {
                                if line.starts_with("+CCLK:") {
                                    if let Some(ts) = crate::tasks::time_sync::parse_cclk_time(line)
                                    {
                                        return Some(ts);
                                    }
                                }
                            }
                            None
                        })
                        .await;

                    match time_res {
                        Ok(ts) => {
                            defmt::info!(
                                "Network time synced successfully: {} (seconds since epoch)",
                                ts
                            );
                            crate::tasks::time_sync::set_system_time(ts);
                        }
                        Err(e) => {
                            defmt::warn!("Failed to sync network time via AT+CCLK: {:?}", e);
                        }
                    }
                } else {
                    defmt::info!("Time already synced via GPS, skipping network time query.");
                }

                self.send_lte_status_to_app(LteStatus::Ok).await;
                Transition(State::idle())
            }
            //LteEvent::PsmCmd => Transition(State::psm()),
            _ => Super,
        }
    }

    // // ---------------------------------------------
    // // DataSending State
    // // ---------------------------------------------
    // #[action]
    // fn enter_data_sending(&mut self) {
    //     defmt::info!("LteFSM: Entered DataSending state, instructing Dataack task to send...");
    //     DATAACK_SIGNAL.signal(DataackCmd::SendData);
    // }

    // #[state(superstate = "global", entry_action = "enter_data_sending")]
    // async fn data_sending(&mut self, event: &LteEvent) -> Outcome<State> {
    //     match event {
    //         LteEvent::DataAckResult(ack) => {
    //             match ack {
    //                 DataackAck::Success => defmt::info!("LteFSM: Dataack task reported SUCCESS"),
    //                 DataackAck::Timeout => defmt::warn!("LteFSM: Dataack task reported TIMEOUT"),
    //             }
    //             Transition(State::psm())
    //         }
    //         LteEvent::PsmCmd => Transition(State::psm()),
    //         _ => Super,
    //     }
    // }

    // ---------------------------------------------
    // Psm State
    // ---------------------------------------------
    #[action]
    async fn enter_idle(&mut self) {
        defmt::info!("LteFSM: Entered Idle state ");
        // let _ = self.at.send("AT+CFUN=0", Duration::from_secs(5)).await;
    }

    #[state(superstate = "global", entry_action = "enter_idle")]
    async fn idle(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::PowerOffCmd => Transition(State::pwr_off()),
            LteEvent::PSMCmd => Transition(State::psm()),
            _ => Super,
        }
    }

    // ---------------------------------------------
    // Sleep state
    // ---------------------------------------------
    // #[action]
    // async fn enter_sleep(&mut self) {
    //     defmt::info!("LteFSM: Entered Sleep state ");
    //     self.pwrctrl.set_low();
    //     // let _ = self.at.send("AT+CFUN=0", Duration::from_secs(5)).await;
    // }

    // #[state(superstate = "global", entry_action = "enter_sleep")]
    // async fn sleep(&mut self, event: &LteEvent) -> Outcome<State> {
    //     match event {
    //         LteEvent::PSMCmd => Transition(State::psm()),
    //         _ => Super,
    //     }
    // }

    // ---------------------------------------------
    // Global Superstate
    // ---------------------------------------------
    #[superstate]
    async fn global(&mut self, event: &LteEvent) -> Outcome<State> {
        match event {
            LteEvent::PowerOffCmd => {
                defmt::info!("PowerOffCmd in global");
                Transition(State::pwr_off())
            }
            LteEvent::ErrorOccurred => {
                defmt::error!("ErrorOccurred in global superstate, powering off...");
                self.send_lte_status_to_app(LteStatus::UnknownError).await;
                Transition(State::pwr_off())
            }
            LteEvent::UrcReceived(Urc::EpsNetworkReg(RegStatus::Denied))
            | LteEvent::UrcReceived(Urc::NetworkReg(RegStatus::Denied)) => {
                defmt::error!("Network Registration Denied in global superstate, powering off...");
                self.send_lte_status_to_app(LteStatus::RegisterFailed).await;
                Transition(State::pwr_off())
            }
            _ => Super,
        }
    }
}

impl LteFSM {
    async fn after_transition(&mut self, source: &State, target: &State, _context: &mut ()) {
        defmt::info!("LteFSM: State [{}] -> [{}]", source, target);
    }

    // async fn before_transition(&mut self, source: &State, target: &State, _context: &mut ()) {
    //     //defmt::info!("LteFSM: transitioning from {} to {}", source, target);
    // }
}

bind_interrupts!(pub struct Irqs {
    UARTE0 => uarte::InterruptHandler<peripherals::UARTE0>;
});

pub struct LteContext {
    pub bg95: BG95,
    pub lte_status: &'static Signal<ThreadModeRawMutex, LteStatus>,
}

impl LteContext {
    pub fn new(bg95: BG95, lte_status: &'static Signal<ThreadModeRawMutex, LteStatus>) -> Self {
        Self { bg95, lte_status }
    }
}

#[embassy_executor::task]
pub async fn lte_manager_task(spawner: Spawner, ctx: LteContext) {
    defmt::info!("LTE Manager task started");

    let mut config = uarte::Config::default();
    config.parity = uarte::Parity::EXCLUDED;
    config.baudrate = uarte::Baudrate::BAUD115200;

    let uarte = Uarte::new(ctx.bg95.uarte, ctx.bg95.rx, ctx.bg95.tx, Irqs, config);

    // Configure internal pull-up on RX pin (P0_23) after Uarte has initialized it
    // or pull up physically with a resistor if needed

    embassy_nrf::pac::P0.pin_cnf(23).write(|w| {
        w.set_dir(embassy_nrf::pac::gpio::vals::Dir::INPUT);
        w.set_input(embassy_nrf::pac::gpio::vals::Input::CONNECT);
        w.set_pull(embassy_nrf::pac::gpio::vals::Pull::PULLUP);
        w.set_drive(embassy_nrf::pac::gpio::vals::Drive::S0S1);
        w.set_sense(embassy_nrf::pac::gpio::vals::Sense::DISABLED);
    });

    let (tx, rx) = uarte.split_with_idle(ctx.bg95.timer, ctx.bg95.ppi_ch0, ctx.bg95.ppi_ch1);

    // Initialize the AT client & dispatcher tasks
    let at_handle = at::init(&spawner, tx, rx, Some(urc::BG95_BASIC_URCS)).await;

    let pwrkey = Output::new(ctx.bg95.pwrkey, Level::Low, OutputDrive::Standard);
    let rstn = Output::new(ctx.bg95.rstn, Level::Low, OutputDrive::Standard);
    let pwrctrl = Output::new(ctx.bg95.pwrctrl, Level::Low, OutputDrive::Standard);
    let mut fsm = LteFSM::new(pwrkey, rstn, pwrctrl, at_handle, ctx.lte_status).state_machine();

    // Spawn tasks
    spawner.spawn(gps_task(at_handle).unwrap());

    spawner.spawn(urc::urc_listener_task(at_handle).unwrap());

    spawner.spawn(crate::tasks::datahub::datasend_task(at_handle).expect("failed to spawn datasend_task"));

    loop {
        match select(EVENT_CHANNEL.receiver().receive(), LTE_SIGNAL.wait()).await {
            Either::First(event) => {
                fsm.handle(&event).await;
            }
            Either::Second(cmd) => {
                let event = match cmd {
                    LteManagerCmd::Start(config) => LteEvent::Start(config),
                    LteManagerCmd::PowerOff => LteEvent::PowerOffCmd,
                    LteManagerCmd::Psm => LteEvent::PSMCmd,
                };
                fsm.handle(&event).await;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Public Interface
// --------------------------------------------------------------------------
pub fn lte_cmd_send(cmd: LteManagerCmd) {
    LTE_SIGNAL.signal(cmd);
}

pub async fn lte_event_push(evt: LteEvent) {
    EVENT_CHANNEL.sender().send(evt).await;
}

pub fn lte_event_try_push(evt: LteEvent) {
    let _ = EVENT_CHANNEL.sender().try_send(evt);
}

pub async fn lte_event_recv() -> LteEvent {
    EVENT_CHANNEL.receiver().receive().await
}

// boot timeout
struct GeneralTimeout;

impl crate::tasks::timer::TimeoutHandler for GeneralTimeout {
    fn on_timeout(&self) {
        lte_event_try_push(LteEvent::Timeout);
    }
}
static GENERAL_TIMEOUT: GeneralTimeout = GeneralTimeout;
