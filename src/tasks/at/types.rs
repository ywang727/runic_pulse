use super::config::{CONF_MAX_LINE_LEN, CONF_MAX_RESP_LINES};

/// A single line received from the modem (without trailing \r\n).
pub type Line = heapless::String<CONF_MAX_LINE_LEN>;

/// Accumulates multi-line responses between a command and its terminator.
pub type ResponseBuf = heapless::Vec<Line, CONF_MAX_RESP_LINES>;

/// Result returned to the AT client after a command completes.
#[derive(Debug, Clone, defmt::Format)]
pub enum Outcome {
    /// Modem replied with `OK`; carries the response lines before it.
    Ok(ResponseBuf),
    /// Modem replied with `ERROR`.
    Error,
    /// Modem replied with `+CME ERROR: <code>`.
    CmeError(u32),
    /// Modem replied with `+CMS ERROR: <code>`.
    CmsError(u32),
    /// No response received within the caller-specified timeout.
    Timeout,
}

// ---------------------------------------------------------------------------
// AT error type (used by AtClient::send_parse)
// ---------------------------------------------------------------------------
#[derive(Debug, Clone, defmt::Format)]
pub enum AtError {
    /// Modem replied with `ERROR`.
    ModemError,
    /// Modem replied with `+CME ERROR: <code>`.
    CmeError(u32),
    /// Modem replied with `+CMS ERROR: <code>`.
    CmsError(u32),
    /// No response received within the timeout.
    Timeout,
    /// `OK` was received but the supplied parser returned `None`.
    ParseError,
}

impl From<Outcome> for Result<ResponseBuf, AtError> {
    fn from(o: Outcome) -> Self {
        match o {
            Outcome::Ok(buf) => Ok(buf),
            Outcome::Error => Err(AtError::ModemError),
            Outcome::CmeError(c) => Err(AtError::CmeError(c)),
            Outcome::CmsError(c) => Err(AtError::CmsError(c)),
            Outcome::Timeout => Err(AtError::Timeout),
        }
    }
}

/// Network registration status (from +CREG / +CEREG).
#[derive(Debug, Clone, PartialEq, Eq, defmt::Format)]
pub enum RegStatus {
    NotRegistered = 0,
    Home = 1,
    Searching = 2,
    Denied = 3,
    Unknown = 4,
    Roaming = 5,
}

impl RegStatus {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::NotRegistered,
            1 => Self::Home,
            2 => Self::Searching,
            3 => Self::Denied,
            4 => Self::Unknown,
            5 => Self::Roaming,
            _ => Self::Unknown,
        }
    }
}

/// All URC types emitted by BG95M3 that this driver handles.
#[derive(Debug, Clone, defmt::Format)]
pub enum Urc {
    /// +CREG: <stat> — GSM/GPRS network registration
    NetworkReg(RegStatus),

    /// +CEREG: <stat> — LTE network registration
    EpsNetworkReg(RegStatus),

    /// +QIND: "csq",<rssi>,<ber> — signal quality indication
    /// or +QIND: "FOTA",... etc. Carries raw param string for flexibility.
    Indication(Line),

    /// +QIURC: "recv",<connectID> — data available on TCP/UDP socket
    /// or "closed",<connectID> — remote closed connection
    TcpIpEvent(TcpIpUrcKind, u8),

    /// +QPSUTRC: <mode> — Power Saving Mode / TAU timer URC
    PowerSaving(u8),

    /// APP RDY — Modem boot confirmation URC
    AppRdy,

    /// PSM POWER DOWN — Power Saving Mode
    PsmPowerDown,

    /// +QCOAPOPEN: <clientID>,<result>
    CoapOpen(u8, i32),

    /// +QCOAPRECV: <clientID>,<msgid>,<rspcode>,<payload_length>
    CoapRecv(u8, u16, Line, usize),

    /// Assembled CoAP message payload
    CoapMessage {
        client_id: u8,
        msg_id: u16,
        rsp_code: Line,
        payload: Line,
    },

    /// +QMTOPEN: <client_idx>,<result>
    MqttOpen(u8, i32),

    /// +QMTCONN: <client_idx>,<result>[,<ret_code>]
    MqttConn(u8, i32, i32),

    /// Assembled MQTT message payload
    MqttMessage {
        client_idx: u8,
        msg_id: u16,
        topic: Line,
        payload: Line,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, defmt::Format)]
pub enum TcpIpUrcKind {
    DataReceived,
    ConnectionClosed,
}
