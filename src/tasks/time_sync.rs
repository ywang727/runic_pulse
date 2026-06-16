use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_time::Instant;

static SYSTEM_TIME_OFFSET: Mutex<ThreadModeRawMutex, u64> = Mutex::new(0);
static IS_TIME_SYNCED: Mutex<ThreadModeRawMutex, bool> = Mutex::new(false);

/// Set system time offset using absolute Unix timestamp (seconds since epoch)
pub fn set_system_time(unix_secs: u64) {
    let now_secs = Instant::now().as_secs();
    if let Ok(mut offset) = SYSTEM_TIME_OFFSET.try_lock() {
        *offset = unix_secs.saturating_sub(now_secs);
        defmt::info!(
            "System time synchronized. Offset: {}s, Current system time: {}s",
            *offset,
            unix_secs
        );
        if let Ok(mut synced) = IS_TIME_SYNCED.try_lock() {
            *synced = true;
        }
    }
}

/// Check if system time has been synchronized
pub fn is_time_synced() -> bool {
    if let Ok(synced) = IS_TIME_SYNCED.try_lock() {
        *synced
    } else {
        false
    }
}

/// Clear the time synchronization flag (e.g. at the start of a new session)
pub fn clear_time_sync_flag() {
    if let Ok(mut synced) = IS_TIME_SYNCED.try_lock() {
        *synced = false;
        defmt::info!("Time sync status cleared for new session.");
    }
}

/// Get current system time (Unix timestamp in seconds)
pub fn get_system_time() -> u64 {
    let now_secs = Instant::now().as_secs();
    if let Ok(offset) = SYSTEM_TIME_OFFSET.try_lock() {
        *offset + now_secs
    } else {
        now_secs
    }
}

pub use crate::utils::{date_to_epoch, parse_cclk_time, parse_gps_time};
