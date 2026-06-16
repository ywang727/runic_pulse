use bbqueue::Producer;
use embassy_nrf::uarte::UarteRxWithIdle;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};

use super::config::{CONF_DMA_BUF, CONF_RING_BUF_SIZE};

#[embassy_executor::task]
pub async fn uart_rx_task(
    mut rx: UarteRxWithIdle<'static>,
    mut producer: Producer<'static, CONF_RING_BUF_SIZE>,
    rx_ready: &'static Signal<CriticalSectionRawMutex, ()>,
) {
    let mut dma_buf = [0u8; CONF_DMA_BUF];

    loop {
        match rx.read_until_idle(&mut dma_buf).await {
            Ok(0) => { /* idle with no bytes, loop */ }
            Ok(n) => {
                let data = &dma_buf[..n];
                match producer.grant_exact(n) {
                    Ok(mut grant) => {
                        grant.buf().copy_from_slice(data);
                        grant.commit(n);
                        // Wake line_parser_task (stored if it hasn't called wait() yet).
                        rx_ready.signal(());
                        defmt::debug!("uart_rx: wrote {} bytes", n);
                    }
                    Err(_) => {
                        defmt::warn!("uart_rx: ring buffer full, dropping {} bytes", n);
                    }
                }
            }
            Err(_e) => {
                //defmt::error!("uart_rx: UARTE error: {:?}", e);
                embassy_time::Timer::after(embassy_time::Duration::from_millis(100)).await;
            }
        }
    }
}
