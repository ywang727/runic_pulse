mod client;
mod config;
mod dispatcher;
mod parser;
#[cfg(feature = "test-utils")]
pub mod test_utils;
mod types;
mod uart_rx;
mod urc;

pub use types::{AtError, Line, Outcome, RegStatus, ResponseBuf, TcpIpUrcKind, Urc};
pub use urc::{ParseFn, UrcEntry, deregister_urc, init_urc_table, register_urc};

use bbqueue::BBBuffer;
use client::AtClient;
use config::{
    CONF_LINE_CHAN_DEPTH, CONF_RING_BUF_SIZE, CONF_URC_CAP, CONF_URC_PUBS, CONF_URC_SUBS,
};
use dispatcher::dispatcher_task;
use dispatcher::{PendingSlot, UrcChannel};
use embassy_executor::Spawner;
use embassy_nrf::uarte::{UarteRxWithIdle, UarteTx};
use embassy_sync::signal::Signal;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, mutex::Mutex};
use embassy_time::Duration;
use parser::line_parser_task;
use static_cell::StaticCell;
use types::AtError as E;
use uart_rx::uart_rx_task;

static RING_BUF: BBBuffer<CONF_RING_BUF_SIZE> = BBBuffer::new();
static LINE_CHANNEL: Channel<CriticalSectionRawMutex, Line, CONF_LINE_CHAN_DEPTH> = Channel::new();
static PENDING: PendingSlot = PendingSlot::new();
static URC_CHANNEL: UrcChannel = UrcChannel::new();
static RX_READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static AT_CLIENT_CELL: StaticCell<Mutex<CriticalSectionRawMutex, AtClient>> = StaticCell::new();

pub type UrcSubscriber = embassy_sync::pubsub::Subscriber<
    'static,
    CriticalSectionRawMutex,
    Urc,
    CONF_URC_CAP,
    CONF_URC_SUBS,
    CONF_URC_PUBS,
>;

#[derive(Copy, Clone)]
pub struct AtParserHandle {
    client: &'static Mutex<CriticalSectionRawMutex, AtClient>,
}

impl core::fmt::Debug for AtParserHandle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("AtParserHandle")
    }
}

impl defmt::Format for AtParserHandle {
    fn format(&self, fmt: defmt::Formatter) {
        defmt::write!(fmt, "AtParserHandle")
    }
}

impl AtParserHandle {
    pub fn subscriber(&self) -> UrcSubscriber {
        URC_CHANNEL.subscriber().unwrap()
    }

    pub async fn send(&self, cmd: &str, timeout: Duration) -> Outcome {
        self.client.lock().await.send(cmd, timeout).await
    }

    pub async fn send_ok(&self, cmd: &str, timeout: Duration) -> Result<ResponseBuf, E> {
        self.client.lock().await.send_ok(cmd, timeout).await
    }

    pub async fn send_parse<T, F>(&self, cmd: &str, timeout: Duration, parser: F) -> Result<T, E>
    where
        F: FnOnce(&ResponseBuf) -> Option<T>,
    {
        self.client
            .lock()
            .await
            .send_parse(cmd, timeout, parser)
            .await
    }

    pub async fn send_expect_ok(&self, cmd: &str, timeout: Duration) {
        self.client.lock().await.send_expect_ok(cmd, timeout).await
    }

    pub async fn send_retry(&self, cmd: &str, timeout: Duration, retries: u8) -> Outcome {
        self.client.lock().await.send_retry(cmd, timeout, retries).await
    }

    pub async fn send_ok_retry(
        &self,
        cmd: &str,
        timeout: Duration,
        retries: u8,
    ) -> Result<ResponseBuf, E> {
        self.client.lock().await.send_ok_retry(cmd, timeout, retries).await
    }

    pub async fn send_parse_retry<T, F>(
        &self,
        cmd: &str,
        timeout: Duration,
        parser: F,
        retries: u8,
    ) -> Result<T, E>
    where
        F: Fn(&ResponseBuf) -> Option<T>,
    {
        self.client
            .lock()
            .await
            .send_parse_retry(cmd, timeout, parser, retries)
            .await
    }

    pub async fn send_poll<T, F>(
        &self,
        cmd: &str,
        timeout_per_cmd: Duration,
        poll_interval: Duration,
        total_timeout: Duration,
        parser: F,
    ) -> Result<T, AtError>
    where
        F: Fn(&ResponseBuf) -> Option<T>,
    {
        use embassy_time::{Instant, Timer};
        let start = Instant::now();
        loop {
            match self.send_parse(cmd, timeout_per_cmd, &parser).await {
                Ok(val) => return Ok(val),
                Err(_e) => {
                    if Instant::now() - start >= total_timeout {
                        defmt::error!("AT poll {:?} timed out after {:?}", cmd, total_timeout);
                        return Err(AtError::Timeout);
                    }
                    Timer::after(poll_interval).await;
                }
            }
        }
    }

    pub async fn send_with_payload(
        &self,
        cmd: &str,
        payload: &[u8],
        timeout: Duration,
    ) -> Outcome {
        self.client.lock().await.send_with_payload(cmd, payload, timeout).await
    }

    pub async fn send_ok_with_payload(
        &self,
        cmd: &str,
        payload: &[u8],
        timeout: Duration,
    ) -> Result<ResponseBuf, AtError> {
        self.client.lock().await.send_ok_with_payload(cmd, payload, timeout).await
    }
}

pub async fn init(
    spawner: &Spawner,
    tx: UarteTx<'static>,
    rx: UarteRxWithIdle<'static>,
    custom_urcs: Option<&[UrcEntry]>,
) -> AtParserHandle {
    if let Some(urcs) = custom_urcs {
        init_urc_table(urcs);
    }

    let (producer, consumer) = RING_BUF.try_split().unwrap();

    let client_mx: &'static Mutex<CriticalSectionRawMutex, AtClient> =
        AT_CLIENT_CELL.init(Mutex::new(AtClient::new(tx, &PENDING)));

    spawner.spawn(uart_rx_task(rx, producer, &RX_READY).unwrap());
    spawner.spawn(line_parser_task(consumer, LINE_CHANNEL.sender(), &RX_READY).unwrap());
    spawner.spawn(dispatcher_task(LINE_CHANNEL.receiver(), &PENDING, &URC_CHANNEL).unwrap());

    AtParserHandle { client: client_mx }
}
