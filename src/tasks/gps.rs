use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer};
use statig::prelude::*;

use crate::tasks::at::{AtError, AtParserHandle};
use crate::tasks::lte_manager::{LteEvent, manager::lte_event_push};

static GPS_SIGNAL: Signal<ThreadModeRawMutex, GpsCmd> = Signal::new();
static GPS_EVENT_CHANNEL: Channel<ThreadModeRawMutex, GpsEvent, 8> = Channel::new();

#[derive(Clone, Debug, defmt::Format)]
pub struct GpsFixInfo {
    pub loc: heapless::String<128>,
}

pub use crate::utils::{GpsData, parse_gps_loc};



#[derive(Clone, Debug)]
pub enum GpsCmd {
    GetGps { timeout: Duration },
}

#[derive(Clone, Debug, defmt::Format)]
pub enum GpsAck {
    Success(GpsFixInfo),
    ConfigFailed,
    Timeout,
}

#[derive(Clone, Debug)]
pub enum GpsEvent {
    Start { timeout: Duration },
    ConfigSuccess,
    ConfigFailed,
    QueryTick,
    FixObtained(GpsFixInfo),
    QueryTimeout,
}

pub struct GpsFSM {
    pub at: AtParserHandle,
    pub timeout: Duration,
    pub start_time: Option<Instant>,
    pub fix: Option<GpsFixInfo>,
    pub config_failed: bool,
}

impl GpsFSM {
    pub fn new(at: AtParserHandle) -> Self {
        Self {
            at,
            timeout: Duration::from_secs(60),
            start_time: None,
            fix: None,
            config_failed: false,
        }
    }
}

#[state_machine(
    initial = "State::idle()",
    state(derive(Debug, defmt::Format, PartialEq)),
    superstate(derive(Debug, defmt::Format)),
    after_transition = "Self::after_transition",
    //before_transition = "Self::before_transition"
)]
impl GpsFSM {
    // ---------------------------------------------
    // Idle State
    // ---------------------------------------------
    #[action]
    async fn enter_idle(&mut self) {
        defmt::info!("Entered Idle state");

        if self.start_time.is_some() {
            // Turn off GPS to save power
            defmt::info!("Turning off GPS...");
            let _ = self.at.send("AT+QGPSEND", Duration::from_millis(100)).await;

            if let Some(fix) = self.fix.take() {
                defmt::info!("GPS query completed with Success");
                lte_event_push(LteEvent::GpsResult(GpsAck::Success(fix))).await;
            } else if self.config_failed {
                defmt::info!("GPS query completed with Configuration Failure");
                lte_event_push(LteEvent::GpsResult(GpsAck::ConfigFailed)).await;
            } else {
                defmt::info!("GPS query completed with Timeout/Failure");
                lte_event_push(LteEvent::GpsResult(GpsAck::Timeout)).await;
            }
            self.start_time = None;
            self.config_failed = false;
        }
    }

    #[state(entry_action = "enter_idle")]
    async fn idle(&mut self, event: &GpsEvent) -> Outcome<State> {
        match event {
            GpsEvent::Start { timeout } => {
                self.timeout = *timeout;
                self.start_time = Some(Instant::now());
                self.fix = None;
                self.config_failed = false;
                Transition(State::configuring())
            }
            _ => Super,
        }
    }

    // ---------------------------------------------
    // Configuring State
    // ---------------------------------------------
    async fn run_gps_config(&mut self) -> Result<(), AtError> {
        self.at
            .send_ok_retry("ATE0", Duration::from_millis(100), 3)
            .await?;
        self.at
            .send_ok_retry(
                "AT+QGPSCFG=\"outport\",\"none\"",
                Duration::from_millis(100),
                3,
            )
            .await?;

        self.at
            .send_ok_retry(
                "AT+QGPSCFG=\"gpsnmeatype\",4",
                Duration::from_millis(100),
                3,
            )
            .await?;

        self.at
            .send_ok_retry(
                "AT+QGPSCFG=\"glonassnmeatype\",1",
                Duration::from_millis(100),
                3,
            )
            .await?;

        self.at
            .send_ok_retry("AT+QGPSCFG=\"nmeasrc\",1", Duration::from_millis(100), 3)
            .await?;
        self.at
            .send_ok_retry("AT+QGPS=1,3", Duration::from_millis(100), 3)
            .await?;

        Ok(())
    }

    async fn do_enter_configuring(&mut self) {
        defmt::info!("Entering Configuring state");
        match self.run_gps_config().await {
            Ok(_) => {
                defmt::info!("GPS configuration succeeded");
                let _ = GPS_EVENT_CHANNEL.sender().try_send(GpsEvent::ConfigSuccess);
            }
            Err(e) => {
                defmt::error!("GPS configuration failed: {:?}", e);
                self.config_failed = true;
                let _ = GPS_EVENT_CHANNEL.sender().try_send(GpsEvent::ConfigFailed);
            }
        }
    }

    #[action]
    async fn enter_configuring(&mut self) {
        self.do_enter_configuring().await;
    }

    #[state(entry_action = "enter_configuring")]
    async fn configuring(&mut self, event: &GpsEvent) -> Outcome<State> {
        match event {
            GpsEvent::ConfigSuccess => Transition(State::querying()),
            GpsEvent::ConfigFailed => Transition(State::idle()),
            _ => Super,
        }
    }

    // ---------------------------------------------
    // Querying State
    // ---------------------------------------------
    #[action]
    async fn enter_querying(&mut self) {
        defmt::info!("Entering Querying state");
        let _ = GPS_EVENT_CHANNEL.sender().try_send(GpsEvent::QueryTick);
    }

    async fn do_querying(&mut self, event: &GpsEvent) -> Outcome<State> {
        match event {
            GpsEvent::QueryTick => {
                let elapsed = self.start_time.unwrap().elapsed();
                if elapsed >= self.timeout {
                    defmt::warn!("Query timed out");
                    Transition(State::idle())
                } else {
                    // Query GPS coordinates
                    let res = self
                        .at
                        .send_parse("AT+QGPSLOC=0", Duration::from_millis(500), |resp| {
                            for line in resp {
                                if line.starts_with("+QGPSLOC:") {
                                    let loc_str = line["+QGPSLOC:".len()..].trim();
                                    if let Ok(s) = heapless::String::try_from(loc_str) {
                                        return Some(GpsFixInfo { loc: s });
                                    }
                                }
                            }
                            None
                        })
                        .await;

                    match res {
                        Ok(fix) => {
                            defmt::info!("Location fixed!");
                            self.fix = Some(fix);
                            Transition(State::idle())
                        }
                        Err(_) => {
                            // If not fixed, wait 2 seconds and tick again
                            Timer::after(Duration::from_secs(1)).await;
                            let _ = GPS_EVENT_CHANNEL.sender().try_send(GpsEvent::QueryTick);
                            Handled
                        }
                    }
                }
            }
            _ => Super,
        }
    }

    #[state(entry_action = "enter_querying")]
    async fn querying(&mut self, event: &GpsEvent) -> Outcome<State> {
        self.do_querying(event).await
    }
}

impl GpsFSM {
    async fn after_transition(&mut self, source: &State, target: &State, _context: &mut ()) {
        defmt::info!("GpsFSM:State [{}] -> [{}]", source, target);
    }

    // async fn before_transition(&mut self, source: &State, target: &State, _context: &mut ()) {
    //     defmt::info!("GpsFSM: transitioning from {} to {}", source, target);
    // }
}

#[embassy_executor::task]
pub async fn gps_task(at: AtParserHandle) {
    defmt::info!("GPS task started");
    let mut fsm = GpsFSM::new(at).state_machine();

    use embassy_futures::select::{Either, select};

    loop {
        match select(GPS_EVENT_CHANNEL.receiver().receive(), GPS_SIGNAL.wait()).await {
            Either::First(event) => {
                fsm.handle(&event).await;
            }
            Either::Second(cmd) => match cmd {
                GpsCmd::GetGps { timeout } => {
                    let _ = GPS_EVENT_CHANNEL
                        .sender()
                        .try_send(GpsEvent::Start { timeout });
                }
            },
        }
    }
}

// ---------------------------------------------------------------------------
// GPS Public Interfaces
// ---------------------------------------------------------------------------
pub fn gps_cmd_send(cmd: GpsCmd) {
    GPS_SIGNAL.signal(cmd);
}
