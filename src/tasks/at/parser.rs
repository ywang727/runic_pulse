/// Line parser task.
///
/// Reads raw bytes from the bbqueue consumer, splits on `\r\n`,
/// and sends complete lines to the dispatcher via a Channel.
///
use bbqueue::Consumer;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Sender, signal::Signal};

use super::config::{CONF_LINE_CHAN_DEPTH, CONF_MAX_LINE_LEN, CONF_RING_BUF_SIZE};
use super::types::Line;

pub type LineSender<'ch> = Sender<'ch, CriticalSectionRawMutex, Line, CONF_LINE_CHAN_DEPTH>;

#[embassy_executor::task]
pub async fn line_parser_task(
    mut consumer: Consumer<'static, CONF_RING_BUF_SIZE>,
    tx: LineSender<'static>,
    rx_ready: &'static Signal<CriticalSectionRawMutex, ()>,
) {
    let mut buf = LineAccumulator::new();

    loop {
        rx_ready.wait().await;

        while let Ok(grant) = consumer.read() {
            let bytes = grant.buf();
            let n = bytes.len();

            for &byte in bytes.iter() {
                match byte {
                    b'\n' => {
                        if let Some(line) = buf.flush()
                            && !line.is_empty()
                        {
                            tx.send(line).await;
                        }
                    }
                    b'\r' => { /* skip; the \n that follows triggers flush */ }
                    b => {
                        buf.push(b);
                    }
                }
            }

            grant.release(n);
        }
        // bbqueue empty → loop back to rx_ready.wait() and sleep
    }
}

struct LineAccumulator {
    inner: heapless::Vec<u8, CONF_MAX_LINE_LEN>,
    truncated: bool,
}

impl LineAccumulator {
    const fn new() -> Self {
        Self {
            inner: heapless::Vec::new(),
            truncated: false,
        }
    }

    fn push(&mut self, byte: u8) {
        if self.inner.push(byte).is_err() && !self.truncated {
            defmt::warn!(
                "line_parser: line > {} bytes, truncating",
                CONF_MAX_LINE_LEN
            );
            self.truncated = true;
        }
    }

    fn flush(&mut self) -> Option<Line> {
        if self.inner.is_empty() {
            return None;
        }
        let line = core::str::from_utf8(&self.inner)
            .map(|s| {
                let mut l = Line::new();
                let _ = l.push_str(s);
                l
            })
            .unwrap_or_else(|_| {
                defmt::warn!("line_parser: non-UTF8, skipping");
                Line::new()
            });
        self.inner.clear();
        self.truncated = false;
        Some(line)
    }
}
