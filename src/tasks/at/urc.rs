use super::types::{RegStatus, Urc};
use core::cell::RefCell;
use core::sync::atomic::{AtomicBool, Ordering};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;

pub type ParseFn = fn(&str) -> Option<Urc>;
pub type UrcEntry = (&'static str, ParseFn);

static DEFAULT_URCS: &[UrcEntry] = &[("+CEREG:", parse_cereg), ("+CREG:", parse_creg)];

// Global mutable URC table protected by Critical Section. Max 16 URCs.
static URC_TABLE: Mutex<CriticalSectionRawMutex, RefCell<heapless::Vec<UrcEntry, 16>>> =
    Mutex::new(RefCell::new(heapless::Vec::new()));
static URC_INIT: AtomicBool = AtomicBool::new(false);

/// Initialize the URC table with a custom list of URCs.
/// If this is not called, the table will be initialized with `DEFAULT_URCS` on first use.
pub fn init_urc_table(custom_urcs: &[UrcEntry]) {
    URC_TABLE.lock(|cs| {
        let mut vec = cs.borrow_mut();
        if vec.is_empty() {
            for entry in custom_urcs {
                let _ = vec.push(*entry);
            }
            URC_INIT.store(true, Ordering::Release);
        }
    });
}

/// Ensure the URC table is populated with defaults on first use.
fn ensure_init() {
    if !URC_INIT.load(Ordering::Acquire) {
        URC_TABLE.lock(|cs| {
            let mut vec = cs.borrow_mut();
            if vec.is_empty() {
                for entry in DEFAULT_URCS {
                    let _ = vec.push(*entry);
                }
                URC_INIT.store(true, Ordering::Release);
            }
        });
    }
}

pub fn register_urc(prefix: &'static str, parser: ParseFn) -> Result<(), ()> {
    ensure_init();
    URC_TABLE.lock(|cs| {
        let mut vec = cs.borrow_mut();
        if let Some(pos) = vec.iter().position(|(p, _)| *p == prefix) {
            vec.remove(pos);
        }
        vec.push((prefix, parser)).map_err(|_| ())
    })
}

pub fn deregister_urc(prefix: &str) {
    ensure_init();
    URC_TABLE.lock(|cs| {
        let mut vec = cs.borrow_mut();
        if let Some(pos) = vec.iter().position(|(p, _)| *p == prefix) {
            vec.remove(pos);
        }
    })
}

pub fn try_parse_urc(line: &str) -> Option<Urc> {
    ensure_init();
    URC_TABLE.lock(|cs| {
        for (prefix, parser) in cs.borrow().iter() {
            if line.starts_with(prefix) {
                let rest = line[prefix.len()..].trim();
                return parser(rest);
            }
        }
        None
    })
}

// ---------------------------------------------------------------------------
// Individual parsers
// ---------------------------------------------------------------------------

fn parse_creg(rest: &str) -> Option<Urc> {
    let stat: u8 = rest.split(',').next()?.trim().parse().ok()?;
    Some(Urc::NetworkReg(RegStatus::from_u8(stat)))
}

/// +CEREG: <stat>
fn parse_cereg(rest: &str) -> Option<Urc> {
    let stat: u8 = rest.split(',').next()?.trim().parse().ok()?;
    Some(Urc::EpsNetworkReg(RegStatus::from_u8(stat)))
}

// /// +QIURC: "recv",<id>  or  "closed",<id>
// fn parse_qiurc(rest: &str) -> Option<Urc> {
//     let mut parts = rest.splitn(2, ',');
//     let kind_str = parts.next()?.trim().trim_matches('"');
//     let id: u8 = parts.next()?.trim().parse().ok()?;
//     let kind = match kind_str {
//         "recv" => TcpIpUrcKind::DataReceived,
//         "closed" => TcpIpUrcKind::ConnectionClosed,
//         _ => return None,
//     };
//     Some(Urc::TcpIpEvent(kind, id))
// }

// /// +QIND: "csq",25,99  — forward raw params as a Line for flexibility
// fn parse_qind(rest: &str) -> Option<Urc> {
//     let mut line = Line::new();
//     line.push_str(rest).ok()?;
//     Some(Urc::Indication(line))
// }
