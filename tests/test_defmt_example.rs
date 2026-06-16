#![no_std]
#![no_main]

use runic_pulse::utils::{date_to_epoch, parse_gps_time};
use {defmt_rtt as _, panic_persist as _};

#[defmt_test::tests]
mod tests {
    #[test]
    fn test_parse_gps_time_valid() {
        let gps_str = "154850.190,4339.3618N,07936.0923W,1.4,164.0,3,0.00,0.0,0.0,280526,07";
        let parsed = super::parse_gps_time(gps_str);
        defmt::assert_eq!(parsed, Some(1779983330));
    }

    #[test]
    fn test_date_to_epoch() {
        // 2026-05-28 15:48:50 UTC
        defmt::assert_eq!(super::date_to_epoch(28, 5, 26, 15, 48, 50), 1779983330);
    }

    #[test]
    fn test_parse_gps_time_invalid() {
        let invalid_str = "154850.190,4339.3618N";
        defmt::assert_eq!(super::parse_gps_time(invalid_str), None);
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    cortex_m::interrupt::disable();

    defmt::error!("Panic occurred during defmt-test!");
    defmt::error!("{}", defmt::Display2Format(info));
    panic_persist::report_panic_info(info);

    cortex_m::peripheral::SCB::sys_reset();
}
