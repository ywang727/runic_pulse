#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_time::{Duration, Timer};
use {defmt_rtt as _, panic_persist as _};

use runic_pulse::built_info;
use runic_pulse::resource::*;
use runic_pulse::split_resources;

#[cfg(feature = "board-work")]
use embassy_nrf::gpio::{Level, Output, OutputDrive};
#[cfg(feature = "board-work")]
use embassy_nrf::uarte::{self, Uarte};
#[cfg(feature = "board-work")]
use runic_pulse::tasks::gps::{GpsAck, GpsCmd, gps_cmd_send, gps_task};
#[cfg(feature = "board-work")]
use runic_pulse::tasks::lte_manager::LteEvent;
#[cfg(feature = "board-work")]
use runic_pulse::tasks::lte_manager::manager::{Irqs, lte_event_recv};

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
        defmt::info!("HIL Test GPS: Initializing BG95 power pins...");
        let mut pwrkey = Output::new(r.bg95.pwrkey, Level::Low, OutputDrive::Standard);
        let _rstn = Output::new(r.bg95.rstn, Level::Low, OutputDrive::Standard);
        let mut pwrctrl = Output::new(r.bg95.pwrctrl, Level::Low, OutputDrive::Standard);

        // Turn on BG95 power supply control
        pwrctrl.set_high();
        Timer::after(Duration::from_millis(2000)).await;

        // Pulse pwrkey to boot BG95
        defmt::info!("HIL Test GPS: Pulsing pwrkey pin to boot BG95...");
        pwrkey.set_high();
        Timer::after(Duration::from_millis(600)).await;
        pwrkey.set_low();

        defmt::info!("HIL Test GPS: Waiting for BG95 to boot (5 seconds)...");
        Timer::after(Duration::from_secs(5)).await;

        defmt::info!("HIL Test GPS: Initializing UARTE & AT parser...");
        let mut config = uarte::Config::default();
        config.parity = uarte::Parity::EXCLUDED;
        config.baudrate = uarte::Baudrate::BAUD115200;

        let uarte = Uarte::new(r.bg95.uarte, r.bg95.rx, r.bg95.tx, Irqs, config);

        // Configure internal pull-up on RX pin (P0_23) after Uarte has initialized it

        embassy_nrf::pac::P0.pin_cnf(23).write(|w| {
            w.set_dir(embassy_nrf::pac::gpio::vals::Dir::INPUT);
            w.set_input(embassy_nrf::pac::gpio::vals::Input::CONNECT);
            w.set_pull(embassy_nrf::pac::gpio::vals::Pull::PULLUP);
            w.set_drive(embassy_nrf::pac::gpio::vals::Drive::S0S1);
            w.set_sense(embassy_nrf::pac::gpio::vals::Sense::DISABLED);
        });

        let (tx, rx) = uarte.split_with_idle(r.bg95.timer, r.bg95.ppi_ch0, r.bg95.ppi_ch1);

        // Initialize the AT client & dispatcher tasks
        let at_handle = runic_pulse::tasks::at::init(&spawner, tx, rx, None).await;

        // Spawn gps_task
        spawner.spawn(gps_task(at_handle).unwrap());
        defmt::info!("HIL Test GPS: gps_task spawned!");

        Timer::after(Duration::from_millis(100)).await;

        // Start GPS query with a 45 second timeout (giving it enough time for outdoor fix/simulation)
        defmt::info!("HIL Test GPS: Sending GetGps command...");
        gps_cmd_send(GpsCmd::GetGps {
            timeout: Duration::from_secs(60),
        });

        // Wait for result event
        loop {
            let event = lte_event_recv().await;
            match event {
                LteEvent::GpsResult(ack) => {
                    match ack {
                        GpsAck::Success(fix) => {
                            defmt::info!("HIL Test GPS: SUCCESS! GPS Fix obtained: {:?}", fix);
                        }
                        GpsAck::Timeout => {
                            defmt::warn!(
                                "HIL Test GPS: TIMEOUT! Could not obtain GPS fix within timeout limit."
                            );
                        }
                        GpsAck::ConfigFailed => {
                            defmt::error!("HIL Test GPS: FAILED! GPS configuration failed.");
                        }
                    }
                    break;
                }
                other => {
                    defmt::info!("HIL Test GPS: Received other event: {:?}", other);
                }
            }
        }
    }

    defmt::info!("HIL Test GPS: TEST COMPLETED!");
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
