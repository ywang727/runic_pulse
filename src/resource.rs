#![allow(dead_code)]
use assign_resources::assign_resources;
use embassy_nrf::Peri;
use embassy_nrf::peripherals;

#[cfg(feature = "board-work")]
assign_resources! {
    leds: Leds {
        led1: P0_04,
    }
    buttons: Buttons {
        button1: P0_11,
    }

    sensors_int: Sensors {
        i2cid: TWISPI0,
        scl: P0_08,
        sda: P0_06,
        veml_int: P0_07,
        accel_int1: P0_12,
        accel_int2: P1_08,
    }

    bg95:BG95 {
        tx: P0_25,
        rx: P0_23,
        pwrctrl:P1_09,
        pwrkey: P0_13,
        rstn: P0_16,
        uarte: UARTE0,
        timer: TIMER0,
        ppi_ch0: PPI_CH0,
        ppi_ch1: PPI_CH1,
    }

    volt_adc:AdcVolt {
        channel: P0_03,
        saadc: SAADC,
    }
}

#[cfg(feature = "board-nrf52840dk")]
assign_resources! {
    //LEDs are active low
    leds: Leds {
        led1: P0_13,
        led2: P0_14,
        led3: P0_15,
        led4: P0_17,
    }
    // buttons active low, must be configured as input with an internal pull-up resistor
    buttons: Buttons {
        button1: P0_11,
        button2: P0_12,
        button3: P0_24,

    }


    sensors: Sensors {
        // 3 个sensors外设资源
        i2cid:TWISPI0,
        scl: P0_08,
        sda: P0_06,
        veml_int:P0_07,
        accel_int1:P0_12,
        accel_int2:P1_08,
    }

    uart0: Uart {
        tx: P0_25,
        rx: P0_23,
    }

    volt_adc:AdcVolt {
        channel: P0_03,
        saadc: SAADC,
    }
}
