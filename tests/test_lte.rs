#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_time::{Duration, Timer, with_timeout};
use {defmt_rtt as _, panic_persist as _};

use runic_pulse::built_info;
use runic_pulse::resource::*;
use runic_pulse::split_resources;

#[cfg(feature = "board-work")]
use runic_pulse::tasks::app::LTE_STATUS;
#[cfg(feature = "board-work")]
use runic_pulse::tasks::lte_manager::manager::{LteContext, lte_cmd_send, lte_manager_task};
use runic_pulse::tasks::lte_manager::{LteConfig, LteManagerCmd, LteStatus, TransProto};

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

    #[cfg(feature = "board-work")]
    {
        defmt::info!("HIL Test LTE: Initializing LTE Manager task...");
        let lte_ctx = LteContext::new(r.bg95, &LTE_STATUS);
        spawner.spawn(lte_manager_task(spawner, lte_ctx).unwrap());

        Timer::after(Duration::from_millis(100)).await;

        defmt::info!("HIL Test LTE: Sending Start command to LTE Manager...");
        let mut host = heapless::String::new();
        let _ = host.push_str("mqtt-dashboard.com");
        lte_cmd_send(LteManagerCmd::Start(LteConfig {
            proto: TransProto::Mqtt,
            host,
            port: 1883,
        }));

        // Wait for FSM to report Ok status, with a 90-second timeout
        defmt::info!("HIL Test LTE: Monitoring connection status (timeout: 90s)...");
        match with_timeout(Duration::from_secs(90), async {
            loop {
                let status = LTE_STATUS.wait().await;
                defmt::info!("HIL Test LTE: Status: {:?}", status);
                if matches!(status, LteStatus::Ok) {
                    break;
                }
            }
        })
        .await
        {
            Ok(_) => {
                defmt::info!("HIL Test LTE: SUCCESS! Connected to network.");
                defmt::info!("HIL Test LTE: Sending test payload via configured protocol...");
                defmt::info!("HIL Test LTE: Preparing and committing test data...");
                runic_pulse::tasks::datahub::store_volt(3.7).await;
                runic_pulse::tasks::datahub::commit_payload().await;
                defmt::info!("HIL Test LTE: Waiting 15s to observe MQTT transmission...");
                Timer::after(Duration::from_secs(15)).await;
                defmt::info!("HIL Test LTE: MQTT test finished!");
            }
            Err(_) => {
                defmt::error!("HIL Test LTE: TIMEOUT! Did not connect within 90 seconds.");
            }
        }
    }

    defmt::info!("HIL Test LTE: TEST COMPLETED!");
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
