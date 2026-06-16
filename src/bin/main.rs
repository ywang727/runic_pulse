#![no_std]
#![no_main]

use embassy_executor::Spawner;
use {defmt_rtt as _, panic_persist as _};

use runic_pulse::built_info;
use runic_pulse::resource::*;
use runic_pulse::split_resources;
use runic_pulse::tasks::app::app_task;
use runic_pulse::tasks::button::{ButtonContext, button_task};
use runic_pulse::tasks::led::{LedContext, led_task};
#[cfg(feature = "board-work")]
use runic_pulse::tasks::lte_manager::manager::{LteContext, lte_manager_task};
#[cfg(feature = "board-work")]
use runic_pulse::tasks::sensors::{SensorContext, sensors_task};
#[cfg(feature = "board-work")]
use runic_pulse::tasks::volt::{VoltContext, volt_task};

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    built_info::print_info();

    let p = embassy_nrf::init(Default::default());

    // Initialize the datahub from uninitialized RAM
    unsafe {
        runic_pulse::tasks::datahub::init_datahub();
    }

    let r = split_resources!(p);

    if let Some(msg) = panic_persist::get_panic_message_utf8() {
        defmt::info!("Last panic message: {}", msg);
    } else {
        defmt::info!("No panic message found");
    }

    let led_state = LedContext::new(r.leds);
    spawner.spawn(led_task(led_state).expect("failed to spawn led-task"));

    let button_state = ButtonContext::new(r.buttons);
    spawner.spawn(button_task(button_state).expect("failed to spawn button-task"));

    spawner.spawn(
        runic_pulse::tasks::timer::timer_service_task().expect("failed to spawn timer-task"),
    );
    spawner.spawn(app_task().expect("failed to spawn app_task"));

    let volt_state = VoltContext::new(r.volt_adc);
    spawner.spawn(volt_task(volt_state).expect("failed to spawn volt-task"));

    let sensor_state = SensorContext::new(r.sensors_int);
    spawner.spawn(sensors_task(sensor_state).expect("failed to spawn sensor-task"));

    let lte_ctx = LteContext::new(r.bg95, &runic_pulse::tasks::app::LTE_STATUS);
    spawner.spawn(lte_manager_task(spawner, lte_ctx).expect("failed to spawn lte-manager-task"));

    // Send AppStart event to app task to trigger transition from Stop to BattCheck state
    runic_pulse::tasks::app::APP_SIGNAL.signal(runic_pulse::tasks::app::AppEvent::Evt_Ext_AppStart);
    defmt::info!("All tasks spawned!");
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    cortex_m::interrupt::disable();

    defmt::error!("Panic occured!");
    defmt::error!("{}", defmt::Display2Format(info));
    panic_persist::report_panic_info(info);

    cortex_m::peripheral::SCB::sys_reset();
}
