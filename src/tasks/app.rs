use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::Duration;
use statig::prelude::*;

use crate::tasks::lte_manager::manager::lte_cmd_send;
use crate::tasks::lte_manager::{LteManagerCmd, LteStatus};
use crate::tasks::sensors::sensors_oneshot_read;
use crate::tasks::volt::volt_oneshot_read;

pub static APP_SIGNAL: Signal<ThreadModeRawMutex, AppEvent> = Signal::new();
pub static LTE_STATUS: Signal<ThreadModeRawMutex, LteStatus> = Signal::new();

#[derive(Debug, Clone, Copy, defmt::Format)]
#[allow(non_camel_case_types)]
pub enum AppEvent {
    Evt_Ext_AppStart,
    Evt_Ext_VoltReply(bool),
    Evt_Ext_SensorsReply(bool),
    Evt_Ext_ConnectReply(bool),
    Evt_Ext_PostReply,
    Evt_Ext_Timeout,
    Evt_Ext_DataSent,
}

// Timeout handler for the app FSM
pub const APP_SLEEP_TIMER_ID: usize = 1;
struct AppTimeout;
impl crate::tasks::timer::TimeoutHandler for AppTimeout {
    fn on_timeout(&self) {
        APP_SIGNAL.signal(AppEvent::Evt_Ext_Timeout);
    }
}
static APP_TIMEOUT: AppTimeout = AppTimeout;

pub struct AppFSM;

#[state_machine(
    initial = "State::stop()",
    state(derive(Debug, defmt::Format)),
    superstate(derive(Debug, defmt::Format)),
    after_transition = "Self::after_transition",
    //before_transition = "Self::before_transition"
)]
impl AppFSM {
    // ----------------------------------------------------------------
    // Stop State
    // ----------------------------------------------------------------
    #[action]
    fn enter_stop(&mut self) {
        defmt::info!("Entered Stop state");
    }

    #[state(entry_action = "enter_stop")]
    async fn stop(event: &AppEvent) -> Outcome<State> {
        match event {
            AppEvent::Evt_Ext_AppStart => Transition(State::batt_check()),
            _ => Super,
        }
    }

    // ----------------------------------------------------------------
    // BattCheck State
    // ----------------------------------------------------------------
    #[action]
    async fn enter_batt_check(&mut self) {
        defmt::info!("Entered BattCheck state, clearing cache and reading battery voltage...");
        crate::tasks::datahub::store_clear().await;
        match volt_oneshot_read().await {
            Ok(volt) => {
                crate::tasks::datahub::store_volt(volt).await;
                APP_SIGNAL.signal(AppEvent::Evt_Ext_VoltReply(true));
            }
            Err(e) => {
                defmt::error!("volt_oneshot_read error: {:?}", e);
                APP_SIGNAL.signal(AppEvent::Evt_Ext_VoltReply(false));
            }
        }
    }

    #[state(entry_action = "enter_batt_check")]
    async fn batt_check(event: &AppEvent) -> Outcome<State> {
        match event {
            AppEvent::Evt_Ext_VoltReply(success) => {
                defmt::info!("Battery voltage read success: {}", success);
                if *success {
                    Transition(State::sensor_read())
                } else {
                    Transition(State::idle())
                }
            }
            AppEvent::Evt_Ext_Timeout => {
                defmt::warn!("Battery voltage read TIMEOUT!");
                Transition(State::idle())
            }
            _ => Super,
        }
    }

    // ----------------------------------------------------------------
    // SensorRead State
    // ----------------------------------------------------------------
    #[action]
    async fn enter_sensor_read(&mut self) {
        defmt::info!("Entered SensorRead state, reading sensors...");
        match sensors_oneshot_read().await {
            Ok(data) => {
                crate::tasks::datahub::store_sensors(data).await;
                APP_SIGNAL.signal(AppEvent::Evt_Ext_SensorsReply(true));
            }
            Err(e) => {
                defmt::error!("sensors_oneshot_read error: {:?}", e);
                APP_SIGNAL.signal(AppEvent::Evt_Ext_SensorsReply(false));
            }
        }
    }

    #[state(entry_action = "enter_sensor_read")]
    async fn sensor_read(event: &AppEvent) -> Outcome<State> {
        match event {
            AppEvent::Evt_Ext_SensorsReply(success) => {
                defmt::info!("Sensors read success: {}", success);
                if *success {
                    Transition(State::connect())
                } else {
                    Transition(State::idle())
                }
            }
            AppEvent::Evt_Ext_Timeout => {
                defmt::warn!("Sensor read TIMEOUT!");
                Transition(State::idle())
            }
            _ => Super,
        }
    }

    // ----------------------------------------------------------------
    // Connect State
    // ----------------------------------------------------------------
    #[action]
    async fn enter_connect(&mut self) {
        defmt::info!("Entered Connect state, starting LTE/GPS...");
        use crate::tasks::lte_manager::{LteConfig, TransProto};
        let mut host = heapless::String::new();
        let _ = host.push_str(crate::tasks::lte_manager::comm::DEFAULT_MQTT_HOST);
        lte_cmd_send(LteManagerCmd::Start(LteConfig {
            proto: TransProto::Mqtt,
            host,
            port: crate::tasks::lte_manager::comm::DEFAULT_MQTT_PORT,
        }));

        match embassy_time::with_timeout(Duration::from_secs(300), LTE_STATUS.wait()).await {
            Ok(status) => {
                if matches!(status, LteStatus::Ok) {
                    APP_SIGNAL.signal(AppEvent::Evt_Ext_ConnectReply(true));
                } else {
                    defmt::error!("LTE connect failed with status: {:?}", status);
                    APP_SIGNAL.signal(AppEvent::Evt_Ext_ConnectReply(false));
                }
            }
            Err(_) => {
                defmt::warn!("LTE connect TIMEOUT!");
                APP_SIGNAL.signal(AppEvent::Evt_Ext_Timeout);
            }
        }
    }

    #[action]
    fn exit_connect(&mut self) {
        // Force power off modem on exit (either timeout or success) to save power
        //lte_cmd_send(LteManagerCmd::PowerOff);
    }

    #[state(entry_action = "enter_connect", exit_action = "exit_connect")]
    async fn connect(event: &AppEvent) -> Outcome<State> {
        match event {
            AppEvent::Evt_Ext_ConnectReply(success) => {
                defmt::info!("LTE connect completed, success={}", success);
                Transition(State::post())
            }
            AppEvent::Evt_Ext_Timeout => {
                defmt::warn!("LTE connect TIMEOUT!");
                Transition(State::idle())
            }
            _ => Super,
        }
    }

    // ----------------------------------------------------------------
    // Post State
    // ----------------------------------------------------------------
    #[action]
    async fn enter_post(&mut self) {
        defmt::info!("Entered Post state, starting 30s safety timeout and committing payload...");
        // Start a 30-second watchdog timer for the transmission cycle
        crate::tasks::timer::start_timer(APP_SLEEP_TIMER_ID, Duration::from_secs(30), &APP_TIMEOUT);
        crate::tasks::datahub::commit_payload().await;
    }

    #[action]
    fn exit_post(&mut self) {
        crate::tasks::timer::cancel_timer(APP_SLEEP_TIMER_ID);
    }

    #[state(entry_action = "enter_post", exit_action = "exit_post")]
    async fn post(event: &AppEvent) -> Outcome<State> {
        match event {
            AppEvent::Evt_Ext_DataSent => {
                defmt::info!(
                    "AppFSM: Received Evt_Ext_DataSent. All data transmitted successfully!"
                );
                Transition(State::idle())
            }
            AppEvent::Evt_Ext_Timeout => {
                defmt::warn!(
                    "AppFSM: Post state watchdog timed out before all data could be acknowledged."
                );
                Transition(State::idle())
            }
            _ => Super,
        }
    }

    // ----------------------------------------------------------------
    // Idle State
    // ----------------------------------------------------------------
    #[action]
    fn enter_idle(&mut self) {
        defmt::info!("Entered Idle state, sleeping for 1 minute...");
        lte_cmd_send(LteManagerCmd::PowerOff);
        crate::tasks::timer::start_timer(APP_SLEEP_TIMER_ID, Duration::from_secs(60), &APP_TIMEOUT);
    }

    #[action]
    fn exit_idle(&mut self) {
        crate::tasks::timer::cancel_timer(APP_SLEEP_TIMER_ID);
    }

    #[state(entry_action = "enter_idle", exit_action = "exit_idle")]
    async fn idle(event: &AppEvent) -> Outcome<State> {
        match event {
            AppEvent::Evt_Ext_Timeout => Transition(State::batt_check()),
            _ => Super,
        }
    }
}

impl AppFSM {
    async fn after_transition(&mut self, source: &State, target: &State, _context: &mut ()) {
        defmt::info!("AppFSM: State [{}] -> [{}]", source, target);
    }

    // async fn before_transition(&mut self, source: &State, target: &State, _context: &mut ()) {
    //     defmt::info!("AppFSM: transitioning from {} to {}", source, target);
    // }
}

// ----------------------------------------------------------------
// App Task
// ----------------------------------------------------------------

#[embassy_executor::task]
pub async fn app_task() {
    defmt::info!("App task started");

    let mut state_machine = AppFSM.state_machine();
    loop {
        let event = APP_SIGNAL.wait().await;
        state_machine.handle(&event).await;
    }
}
