use crate::resource::Leds;
use embassy_nrf::gpio::{Level, Output, OutputDrive};
use embassy_time::{Duration, Timer};

pub struct LedContext {
    led: Leds, // we'll use a more appropriate GPIO type here
}

impl LedContext {
    pub fn new(led: Leds) -> Self {
        Self { led }
    }
}

#[embassy_executor::task]
pub async fn led_task(ctx: LedContext) {
    defmt::info!("Led task started");
    let mut led = Output::new(ctx.led.led1, Level::High, OutputDrive::Standard);

    loop {
        Timer::after(Duration::from_millis(1000)).await;
        led.toggle();
        //defmt::trace!("Led task");
    }
}
