/// AT Client — the public API for issuing commands to the BG95M3.
use embassy_nrf::uarte::UarteTx;
//use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, mutex::Mutex};
use embassy_time::{Duration, with_timeout};

use super::{
    dispatcher::PendingSlot,
    types::{AtError, Outcome, ResponseBuf},
};

pub struct AtClient {
    tx: UarteTx<'static>,
    pending: &'static PendingSlot,
}

impl AtClient {
    pub fn new(tx: UarteTx<'static>, pending: &'static PendingSlot) -> Self {
        Self { tx, pending }
    }

    pub async fn send(&mut self, cmd: &str, timeout: Duration) -> Outcome {
        defmt::info!("AT >> {:?}", cmd);

        self.pending.arm();
        if cmd.len() + 1 > 272 {
            defmt::error!("AT cmd too long ({} bytes), max allowed is 271", cmd.len());
            self.pending.disarm();
            return Outcome::Error;
        }

        let mut frame: heapless::Vec<u8, 272> = heapless::Vec::new();

        frame.extend_from_slice(cmd.as_bytes()).unwrap();
        frame.extend_from_slice(b"\r").unwrap();

        if let Err(e) = self.tx.write(&frame).await {
            defmt::error!("AT TX error: {:?}", e);
            self.pending.disarm();
            return Outcome::Error;
        }

        let outcome = match with_timeout(timeout, self.pending.signal.wait()).await {
            Ok(o) => o,
            Err(_) => {
                defmt::warn!("AT timeout: {:?}", cmd);
                Outcome::Timeout
            }
        };

        self.pending.disarm();
        defmt::debug!("AT outcome: {:?}", outcome);
        outcome
    }

    pub async fn send_ok(&mut self, cmd: &str, timeout: Duration) -> Result<ResponseBuf, AtError> {
        Result::<ResponseBuf, AtError>::from(self.send(cmd, timeout).await)
    }

    pub async fn send_parse<T, F>(
        &mut self,
        cmd: &str,
        timeout: Duration,
        parser: F,
    ) -> Result<T, AtError>
    where
        F: FnOnce(&ResponseBuf) -> Option<T>,
    {
        let buf = self.send_ok(cmd, timeout).await?;
        parser(&buf).ok_or(AtError::ParseError)
    }

    pub async fn send_expect_ok(&mut self, cmd: &str, timeout: Duration) {
        if let Err(e) = self.send_ok(cmd, timeout).await {
            defmt::panic!("init command {:?} failed: {:?}", cmd, e);
        }
    }

    pub async fn send_retry(&mut self, cmd: &str, timeout: Duration, retries: u8) -> Outcome {
        let mut attempts = 0;
        loop {
            let res = self.send(cmd, timeout).await;
            match &res {
                Outcome::Ok(_) => return res,
                _ => {
                    attempts += 1;
                    if attempts > retries {
                        return res;
                    }
                    defmt::warn!(
                        "AT cmd {:?} failed (attempt {}/{}), retrying...",
                        cmd,
                        attempts,
                        retries
                    );
                }
            }
        }
    }

    pub async fn send_ok_retry(
        &mut self,
        cmd: &str,
        timeout: Duration,
        retries: u8,
    ) -> Result<ResponseBuf, AtError> {
        Result::<ResponseBuf, AtError>::from(self.send_retry(cmd, timeout, retries).await)
    }

    pub async fn send_parse_retry<T, F>(
        &mut self,
        cmd: &str,
        timeout: Duration,
        parser: F,
        retries: u8,
    ) -> Result<T, AtError>
    where
        F: Fn(&ResponseBuf) -> Option<T>,
    {
        let mut attempts = 0;
        loop {
            let res = self.send_ok(cmd, timeout).await;
            match res {
                Ok(buf) => {
                    if let Some(val) = parser(&buf) {
                        return Ok(val);
                    }
                    attempts += 1;
                    if attempts > retries {
                        return Err(AtError::ParseError);
                    }
                    defmt::warn!(
                        "AT cmd {:?} parse failed (attempt {}/{}), retrying...",
                        cmd,
                        attempts,
                        retries
                    );
                }
                Err(e) => {
                    attempts += 1;
                    if attempts > retries {
                        return Err(e);
                    }
                    defmt::warn!(
                        "AT cmd {:?} failed: {:?} (attempt {}/{}), retrying...",
                        cmd,
                        e,
                        attempts,
                        retries
                    );
                }
            }
        }
    }

    pub async fn send_with_payload(
        &mut self,
        cmd: &str,
        payload: &[u8],
        timeout: Duration,
    ) -> Outcome {
        defmt::info!("AT >> {:?} + payload ({} bytes)", cmd, payload.len());

        self.pending.arm();
        if cmd.len() + 1 > 272 {
            defmt::error!("AT cmd too long ({} bytes), max allowed is 271", cmd.len());
            self.pending.disarm();
            return Outcome::Error;
        }

        let mut frame: heapless::Vec<u8, 272> = heapless::Vec::new();
        frame.extend_from_slice(cmd.as_bytes()).unwrap();
        frame.extend_from_slice(b"\r").unwrap();

        if let Err(e) = self.tx.write(&frame).await {
            defmt::error!("AT TX error: {:?}", e);
            self.pending.disarm();
            return Outcome::Error;
        }

        // Wait a small duration for the prompt
        embassy_time::Timer::after(Duration::from_millis(50)).await;

        // Write the payload
        if let Err(e) = self.tx.write(payload).await {
            defmt::error!("AT TX payload error: {:?}", e);
            self.pending.disarm();
            return Outcome::Error;
        }

        // Write Ctrl+Z (0x1A)
        if let Err(e) = self.tx.write(&[0x1A]).await {
            defmt::error!("AT TX ctrl-z error: {:?}", e);
            self.pending.disarm();
            return Outcome::Error;
        }

        let outcome = match with_timeout(timeout, self.pending.signal.wait()).await {
            Ok(o) => o,
            Err(_) => {
                defmt::warn!("AT timeout waiting for response to {:?}", cmd);
                Outcome::Timeout
            }
        };

        self.pending.disarm();
        defmt::debug!("AT outcome: {:?}", outcome);
        outcome
    }

    pub async fn send_ok_with_payload(
        &mut self,
        cmd: &str,
        payload: &[u8],
        timeout: Duration,
    ) -> Result<ResponseBuf, AtError> {
        Result::<ResponseBuf, AtError>::from(self.send_with_payload(cmd, payload, timeout).await)
    }
}
