#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_time::{Duration, Timer};
use {defmt_rtt as _, panic_persist as _};

use runic_pulse::built_info;
use runic_pulse::resource::*;
use runic_pulse::split_resources;
use runic_pulse::tasks::sensors::{SensorContext, sensors_oneshot_read, sensors_task};

#[embassy_executor::main]
async fn main(spawner: Spawner) -> ! {
    built_info::print_info();

    let p = embassy_nrf::init(Default::default());
    let r = split_resources!(p);

    if let Some(msg) = panic_persist::get_panic_message_utf8() {
        defmt::info!("Last panic message: {}", msg);
    } else {
        defmt::info!("No panic message found");
    }

    // Handle sensor resources based on the active board feature
    #[cfg(feature = "board-work")]
    let sensor_res = r.sensors_int;

    #[cfg(feature = "board-nrf52840dk")]
    let sensor_res = r.sensors;

    // Spawn the sensors_task
    let sensor_state = SensorContext::new(sensor_res);
    spawner.spawn(sensors_task(sensor_state).expect("failed to spawn sensors_task"));

    defmt::info!("HIL Test Sensors: Spawned sensors_task");
    Timer::after(Duration::from_millis(100)).await;

    // Perform 3 consecutive OneShot reads to test stability, functionality, and timeout handling
    for i in 1..=3 {
        defmt::info!("HIL Test Sensors: Sending OneShot request #{}...", i);
        match sensors_oneshot_read().await {
            Ok(data) => {
                defmt::info!(
                    "HIL Test Sensors: OneShot request #{} succeeded! Data: {:?}",
                    i,
                    data
                );
                if data.temp.is_none() {
                    defmt::info!("HIL Test Sensors: BME280 timeout protection verification PASSED (temp is None as expected)");
                } else {
                    defmt::warn!("HIL Test Sensors: BME280 temp is unexpectedly Some: {:?}", data.temp);
                }
            }
            Err(e) => {
                defmt::error!(
                    "HIL Test Sensors: OneShot request #{} FAILED! Error: {:?}",
                    i,
                    e
                );
            }
        }
        Timer::after(Duration::from_millis(500)).await;
    }

    defmt::info!("HIL Test Sensors: ALL TESTS COMPLETED!");
    runic_pulse::utils::semihosting_exit();
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    cortex_m::interrupt::disable();

    defmt::error!("Panic occurred during HIL Test!");
    defmt::error!("{}", defmt::Display2Format(info));
    panic_persist::report_panic_info(info);

    cortex_m::peripheral::SCB::sys_reset();
}
