///
/// ## State machine
///
/// The dispatcher is single-threaded (runs in one Embassy task) and uses an
/// `AtomicBool` inside [`PendingSlot`] to know whether a command is in flight.
/// [`AtClient`] sets `collecting = true` before TX and clears it after the
/// signal fires — the dispatcher never touches that flag itself.
///
/// ```text
/// AtClient                     Dispatcher
/// ────────                     ──────────
/// pending.arm()                 …waiting for line…
///   ├─ collecting = true
///   └─ signal.reset()
/// TX "AT+CSQ\r"
///                              << "+CSQ: 25,99"  → accumulate
///                              << "OK"            → signal(Ok(buf))
/// signal.wait() ──resolves
///   └─ collecting = false
/// ```
use core::sync::atomic::{AtomicBool, Ordering};

use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, channel::Receiver, pubsub::PubSubChannel,
    signal::Signal,
};

use super::{
    config::{CONF_LINE_CHAN_DEPTH, CONF_URC_CAP, CONF_URC_PUBS, CONF_URC_SUBS},
    types::{Line, Outcome, ResponseBuf, Urc},
    urc::try_parse_urc,
};

pub type UrcChannel =
    PubSubChannel<CriticalSectionRawMutex, Urc, CONF_URC_CAP, CONF_URC_SUBS, CONF_URC_PUBS>;

pub struct PendingSlot {
    /// `true` while a command is in flight (set by AtClient, read by dispatcher).
    pub collecting: AtomicBool,

    /// Signals the AtClient when the response is complete.
    pub signal: Signal<CriticalSectionRawMutex, Outcome>,

    /// Accumulates response lines. Written by dispatcher while `collecting`
    /// is true (dispatcher task), read by AtClient after signal fires.
    /// The UnsafeCell is safe because access is serialised by the protocol above.
    pub buf: core::cell::UnsafeCell<ResponseBuf>,
}

unsafe impl Sync for PendingSlot {}

impl PendingSlot {
    pub const fn new() -> Self {
        Self {
            collecting: AtomicBool::new(false),
            signal: Signal::new(),
            buf: core::cell::UnsafeCell::new(ResponseBuf::new()),
        }
    }

    pub fn arm(&self) {
        self.signal.reset();
        unsafe { (*self.buf.get()).clear() };
        self.collecting.store(true, Ordering::Release);
    }

    pub fn disarm(&self) {
        self.collecting.store(false, Ordering::Relaxed);
    }

    #[inline]
    pub fn is_collecting(&self) -> bool {
        self.collecting.load(Ordering::Acquire)
    }

    #[allow(clippy::mut_from_ref)]
    unsafe fn buf_mut(&self) -> &mut ResponseBuf {
        unsafe { &mut *self.buf.get() }
    }
}

fn classify_terminator(line: &str) -> Option<Outcome> {
    if line == "OK" {
        return Some(Outcome::Ok(ResponseBuf::new())); // buf swapped in below
    }
    if line == "ERROR" {
        return Some(Outcome::Error);
    }
    if let Some(rest) = line.strip_prefix("+CME ERROR:") {
        return Some(Outcome::CmeError(rest.trim().parse().unwrap_or(0)));
    }
    if let Some(rest) = line.strip_prefix("+CMS ERROR:") {
        return Some(Outcome::CmsError(rest.trim().parse().unwrap_or(0)));
    }
    None
}

#[embassy_executor::task]
pub async fn dispatcher_task(
    rx: Receiver<'static, CriticalSectionRawMutex, Line, CONF_LINE_CHAN_DEPTH>,
    pending: &'static PendingSlot,
    urc_ch: &'static UrcChannel,
) {
    let urc_pub = urc_ch.publisher().unwrap();

    loop {
        let line = rx.receive().await;
        let s = line.as_str();

        defmt::info!("AT << {:?}", s);
        let mut is_urc = false;
        if let Some(urc) = try_parse_urc(s) {
            defmt::info!("URC: {:?}", urc);
            urc_pub.publish_immediate(urc);
            is_urc = true;
        }

        if is_urc && !pending.is_collecting() {
            continue;
        }

        if !pending.is_collecting() {
            //defmt::warn!("dispatcher: unexpected line (no pending cmd): {:?}", s);
            continue;
        }

        if let Some(mut outcome) = classify_terminator(s) {
            if let Outcome::Ok(_) = &mut outcome {
                let filled = core::mem::replace(unsafe { pending.buf_mut() }, ResponseBuf::new());
                outcome = Outcome::Ok(filled);
            } else {
                unsafe { pending.buf_mut().clear() };
            }
            pending.signal.signal(outcome);
        } else {
            let buf = unsafe { pending.buf_mut() };
            if buf.push(line).is_err() {
                defmt::warn!("dispatcher: response buf full, line dropped");
            }
        }
    }
}
