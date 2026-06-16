/// DMA buffer size for UARTE transfers.
pub const CONF_DMA_BUF: usize = 64;

/// A ring buffer of 2 KiB to feed the line parser — comfortably holds multiple
/// incoming responses and URCs even under heavy modem traffic.
pub const CONF_RING_BUF_SIZE: usize = 2048;

/// Line channel depth: 8   
pub const CONF_LINE_CHAN_DEPTH: usize = 8;

/// Maximum length of a single AT response line from BG95M3.
pub const CONF_MAX_LINE_LEN: usize = 256;

/// Maximum number of lines in a single command response.
pub const CONF_MAX_RESP_LINES: usize = 16;

/// Capacity: 4 queued URCs, 2 subscribers, 1 publisher (the dispatcher).
pub const CONF_URC_CAP: usize = 4;
pub const CONF_URC_SUBS: usize = 2;
pub const CONF_URC_PUBS: usize = 1;
