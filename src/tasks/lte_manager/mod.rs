use crate::tasks::{at::Urc, datahub::DataackAck, gps::GpsAck};

pub mod comm;
pub mod lte_config;
pub mod lte_init;
pub mod manager;
pub mod urc;

#[derive(Clone, Copy, Debug, defmt::Format, PartialEq, Eq)]
pub enum TransProto {
    Coap,
    Mqtt,
}

#[derive(Clone, Debug, defmt::Format, PartialEq, Eq)]
pub struct LteConfig {
    pub proto: TransProto,
    pub host: heapless::String<64>,
    pub port: u16,
}

#[derive(Clone, Debug, defmt::Format)]
pub enum LteManagerCmd {
    Start(LteConfig), //either from power off state or PSM state
    PowerOff,         // put the modem into pwroff state
    Psm,              // put the modem into PSM state
}

#[derive(Clone, Debug, defmt::Format)]
pub enum LteEvent {
    Start(LteConfig), //either from power off state or PSM state
    PowerOff,         // put the modem into pwroff state
    Psm,              // put the modem into PSM state
    Timeout,
    AppRdyReceived,
    GpsResult(GpsAck),
    LteModeOk,
    ModemInitError,
    EnterLteModeError,
    ConfigOk,
    ConnectedOk,
    DataAckResult(DataackAck),
    PowerOffCmd,
    PSMCmd,

    ErrorOccurred,
    UrcReceived(Urc),
}

#[derive(Clone, Copy, Debug, defmt::Format)]
pub enum LteStatus {
    // all good
    Ok,

    //failed to pwr on
    PowerOnFailed,

    //failed to register
    RegisterFailed,

    //Modem Init at cmd error
    ModemInitFailed,

    //failed to connect
    ConnectFailed,

    //failed to send data
    SendFailed,

    //failed to receive data
    ReceiveFailed,

    //unknown error
    UnknownError,
}
