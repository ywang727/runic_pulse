use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Duration, Instant, Timer};

pub const APP_SLEEP_TIMER_ID: usize = 1;
pub const LTE_PSM_WAIT_TIMER_ID: usize = 2;
//pub const GPS_FIX_TIMER_ID: usize = 3;

pub trait TimeoutHandler: Send + Sync + 'static {
    fn on_timeout(&self);
}

#[derive(Clone, Copy)]
pub enum TimerCmd {
    Start {
        id: usize,
        duration: Duration,
        callback: &'static dyn TimeoutHandler,
    },
    Cancel {
        id: usize,
    },
}

impl core::fmt::Debug for TimerCmd {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            TimerCmd::Start { id, duration, .. } => f
                .debug_struct("Start")
                .field("id", id)
                .field("duration", duration)
                .finish(),
            TimerCmd::Cancel { id } => f.debug_struct("Cancel").field("id", id).finish(),
        }
    }
}

static TIMER_CHANNEL: Channel<ThreadModeRawMutex, TimerCmd, 8> = Channel::new();

struct TimerEntry {
    id: usize,
    deadline: Instant,
    callback: &'static dyn TimeoutHandler,
}

#[embassy_executor::task]
pub async fn timer_service_task() {
    let mut timers: heapless::Vec<TimerEntry, 8> = heapless::Vec::new();

    loop {
        if timers.is_empty() {
            let cmd = TIMER_CHANNEL.receive().await;
            handle_cmd(cmd, &mut timers);
        } else {
            timers.sort_unstable_by_key(|t| t.deadline);

            let now = Instant::now();
            let earliest = &timers[0];

            if earliest.deadline <= now {
                let entry = timers.remove(0);
                entry.callback.on_timeout();
            } else {
                let remaining = earliest.deadline - now;
                match select(Timer::after(remaining), TIMER_CHANNEL.receive()).await {
                    Either::First(_) => {
                        let entry = timers.remove(0);
                        entry.callback.on_timeout();
                    }
                    Either::Second(cmd) => {
                        handle_cmd(cmd, &mut timers);
                    }
                }
            }
        }
    }
}

fn handle_cmd(cmd: TimerCmd, timers: &mut heapless::Vec<TimerEntry, 8>) {
    match cmd {
        TimerCmd::Start {
            id,
            duration,
            callback,
        } => {
            if let Some(pos) = timers.iter().position(|t| t.id == id) {
                timers.remove(pos);
            }
            let entry = TimerEntry {
                id,
                deadline: Instant::now() + duration,
                callback,
            };
            if timers.push(entry).is_err() {
                defmt::error!("max concurrent timers limit reached!");
            }
        }
        TimerCmd::Cancel { id } => {
            if let Some(pos) = timers.iter().position(|t| t.id == id) {
                timers.remove(pos);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Public Interface
// --------------------------------------------------------------------------

pub fn start_timer(id: usize, duration: Duration, callback: &'static dyn TimeoutHandler) {
    let _ = TIMER_CHANNEL.try_send(TimerCmd::Start {
        id,
        duration,
        callback,
    });
}

pub fn cancel_timer(id: usize) {
    let _ = TIMER_CHANNEL.try_send(TimerCmd::Cancel { id });
}
