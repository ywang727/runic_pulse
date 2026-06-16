#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_time::{Duration, Timer};
use {defmt_rtt as _, panic_persist as _};

use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::channel::Channel as EmbassyChannel;
use runic_pulse::built_info;
use runic_pulse::resource::*;
use runic_pulse::split_resources;
use runic_pulse::tasks::volt::{
    VoltContext, volt_oneshot_read, volt_repeat_start, volt_stop, volt_task,
};

static TEST_CHANNEL: EmbassyChannel<ThreadModeRawMutex, f32, 4> = EmbassyChannel::new();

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

    // Spawn the volt_task
    let volt_state = VoltContext::new(r.volt_adc);
    spawner.spawn(volt_task(volt_state).expect("failed to spawn volt_task"));

    defmt::info!("HIL Test: Spawned volt_task");
    Timer::after(Duration::from_millis(100)).await;

    // Test 1: OneShot Mode
    defmt::info!("HIL Test: Sending OneShot request...");
    match volt_oneshot_read().await {
        Ok(val) => {
            if val > 0.0 && val < 6.0 {
                defmt::info!("HIL Test: OneShot validation PASSED (value={})", val);
            } else {
                defmt::warn!(
                    "HIL Test: OneShot validation warning: value {} is outside expected range (0.0 - 6.0V)",
                    val
                );
            }
        }
        Err(e) => {
            defmt::error!("HIL Test: OneShot validation FAILED! Error: {:?}", e);
        }
    }

    // Test 2: Repeat Mode
    defmt::info!("HIL Test: Sending Repeat request (500ms interval)...");
    match volt_repeat_start(Duration::from_millis(500), TEST_CHANNEL.sender()).await {
        Ok(()) => {
            defmt::info!("HIL Test: Repeat Sync Ack validation PASSED");
        }
        Err(e) => {
            defmt::error!(
                "HIL Test: Repeat Sync Ack validation FAILED! Error: {:?}",
                e
            );
        }
    }

    // Read 3 measurements from the channel
    for i in 0..3 {
        let ch_val = TEST_CHANNEL.receiver().receive().await;
        defmt::info!(
            "HIL Test: Repeat data #{} received via channel: {}",
            i,
            ch_val
        );
        if ch_val > 0.0 && ch_val < 6.0 {
            defmt::info!("HIL Test: Repeat data #{} validation PASSED", i);
        } else {
            defmt::warn!(
                "HIL Test: Repeat data #{} validation warning: value {} is outside expected range (0.0 - 6.0V)",
                i,
                ch_val
            );
        }
    }

    // Test 3: Stop Mode
    defmt::info!("HIL Test: Sending Stop request...");
    match volt_stop().await {
        Ok(()) => {
            defmt::info!("HIL Test: Stop Ack validation PASSED");
        }
        Err(e) => {
            defmt::error!("HIL Test: Stop Ack validation FAILED! Error: {:?}", e);
        }
    }

    // Wait 1.5s to verify that no further measurements are put in the channel
    Timer::after(Duration::from_millis(1500)).await;
    if TEST_CHANNEL.receiver().try_receive().is_err() {
        defmt::info!(
            "HIL Test: Confirmed that Repeat timer stopped, no new data in channel (PASSED)"
        );
    } else {
        defmt::error!("HIL Test: Repeat timer DID NOT stop! Found data in channel");
    }

    // Test 4: Verify we can do a OneShot measurement again after stopping
    defmt::info!("HIL Test: Sending follow-up OneShot request...");
    match volt_oneshot_read().await {
        Ok(val2) => {
            if val2 > 0.0 && val2 < 6.0 {
                defmt::info!(
                    "HIL Test: Follow-up OneShot validation PASSED (value={})",
                    val2
                );
            } else {
                defmt::warn!(
                    "HIL Test: Follow-up OneShot validation warning: value {} is outside expected range (0.0 - 6.0V)",
                    val2
                );
            }
        }
        Err(e) => {
            defmt::error!(
                "HIL Test: Follow-up OneShot validation FAILED! Error: {:?}",
                e
            );
        }
    }

    defmt::info!("HIL Test: ALL TESTS COMPLETED!");
    runic_pulse::utils::semihosting_exit();
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    cortex_m::interrupt::disable();

    defmt::error!("Panic occured during HIL Test!");
    defmt::error!("{}", defmt::Display2Format(info));
    panic_persist::report_panic_info(info);

    cortex_m::peripheral::SCB::sys_reset();
}
