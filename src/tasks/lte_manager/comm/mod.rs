pub mod coap;
pub mod mqtt;
pub const DEFAULT_SERVICE_IP: &str = "142.112.95.203";

/// Default target port for CoAP communication
pub const DEFAULT_SERVICE_PORT: u16 = 5683;

/// Default target host for MQTT communication
pub const DEFAULT_MQTT_HOST: &str = "broker.emqx.io";

/// Default target port for MQTT communication
pub const DEFAULT_MQTT_PORT: u16 = 1883;

use crate::tasks::at::AtError;

pub(crate) trait CommProto {
    async fn init(&self) -> Result<(), AtError>;
    async fn connect(&self) -> Result<(), AtError>;
    async fn send(&self, payload: &[u8]) -> Result<(), AtError>;
    async fn recv(&self, payload: &mut [u8]) -> Result<usize, AtError>;
    async fn disconnect(&self) -> Result<(), AtError>;
    fn process(&self, data: &str);
}

pub(crate) enum Protocol {
    Coap(coap::Coap),
    Mqtt(mqtt::Mqtt),
}

impl Protocol {
    pub async fn init(&self) -> Result<(), AtError> {
        match self {
            Self::Coap(c) => c.init().await,
            Self::Mqtt(m) => m.init().await,
        }
    }

    pub async fn connect(&self) -> Result<(), AtError> {
        match self {
            Self::Coap(c) => c.connect().await,
            Self::Mqtt(m) => m.connect().await,
        }
    }

    pub async fn send(&self, payload: &[u8]) -> Result<(), AtError> {
        match self {
            Self::Coap(c) => c.send(payload).await,
            Self::Mqtt(m) => m.send(payload).await,
        }
    }

    pub async fn recv(&self, payload: &mut [u8]) -> Result<usize, AtError> {
        match self {
            Self::Coap(c) => c.recv(payload).await,
            Self::Mqtt(m) => m.recv(payload).await,
        }
    }

    pub async fn disconnect(&self) -> Result<(), AtError> {
        match self {
            Self::Coap(c) => c.disconnect().await,
            Self::Mqtt(m) => m.disconnect().await,
        }
    }

    pub fn process(&self, data: &str) {
        match self {
            Self::Coap(c) => c.process(data),
            Self::Mqtt(m) => m.process(data),
        }
    }
}

use core::sync::atomic::{AtomicU8, Ordering};

pub static CURRENT_PROTO: AtomicU8 = AtomicU8::new(1); // 0 = Coap, 1 = Mqtt

pub fn set_protocol(proto: u8) {
    CURRENT_PROTO.store(proto, Ordering::Relaxed);
}

pub fn get_protocol() -> u8 {
    CURRENT_PROTO.load(Ordering::Relaxed)
}

use core::cell::RefCell;
use embassy_sync::blocking_mutex::Mutex as BlockingMutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;

#[derive(Clone, Debug)]
pub struct CommConfig {
    pub host: heapless::String<64>,
    pub port: u16,
}

static COAP_CONFIG: BlockingMutex<CriticalSectionRawMutex, RefCell<Option<CommConfig>>> =
    BlockingMutex::new(RefCell::new(None));

static MQTT_CONFIG: BlockingMutex<CriticalSectionRawMutex, RefCell<Option<CommConfig>>> =
    BlockingMutex::new(RefCell::new(None));

pub fn set_coap_config(host: &str, port: u16) {
    COAP_CONFIG.lock(|cell| {
        let mut h = heapless::String::<64>::new();
        let _ = h.push_str(host);
        *cell.borrow_mut() = Some(CommConfig { host: h, port });
    });
}

pub fn get_coap_config() -> (heapless::String<64>, u16) {
    COAP_CONFIG.lock(|cell| {
        if let Some(cfg) = cell.borrow().as_ref() {
            (cfg.host.clone(), cfg.port)
        } else {
            let mut h = heapless::String::<64>::new();
            let _ = h.push_str(DEFAULT_SERVICE_IP);
            (h, DEFAULT_SERVICE_PORT) // CoAP port (5683)
        }
    })
}

pub fn set_mqtt_config(host: &str, port: u16) {
    MQTT_CONFIG.lock(|cell| {
        let mut h = heapless::String::<64>::new();
        let _ = h.push_str(host);
        *cell.borrow_mut() = Some(CommConfig { host: h, port });
    });
}

pub fn get_mqtt_config() -> (heapless::String<64>, u16) {
    MQTT_CONFIG.lock(|cell| {
        if let Some(cfg) = cell.borrow().as_ref() {
            (cfg.host.clone(), cfg.port)
        } else {
            let mut h = heapless::String::<64>::new();
            let _ = h.push_str(DEFAULT_MQTT_HOST);
            (h, DEFAULT_MQTT_PORT)
        }
    })
}

// pub enum CommError {
//     InitError,
//     ConnError,
//     SendError,
//     RecvError,
//     DisconnectError,
//     UnknownError,
// }
