use crate::resource::Buttons;
use embassy_nrf::gpio::{Input, Pull};

pub struct ButtonContext {
    button: Buttons, // we'll use a more appropriate GPIO type here
}

impl ButtonContext {
    pub fn new(button: Buttons) -> Self {
        Self { button }
    }
}

#[embassy_executor::task]
pub async fn button_task(ctx: ButtonContext) {
    defmt::info!("button task started");
    let mut button = Input::new(ctx.button.button1, Pull::Up);

    loop {
        button.wait_for_falling_edge().await;
        defmt::info!("button pressed");

        defmt::info!("button task running");
    }
}
