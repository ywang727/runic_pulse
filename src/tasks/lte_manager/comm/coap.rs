use crate::tasks::at::{AtError, AtParserHandle};
use core::cell::RefCell;
use core::fmt::Write;
use embassy_sync::blocking_mutex::Mutex as BlockingMutex;
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex, ThreadModeRawMutex};
use embassy_sync::signal::Signal;
use embassy_time::Duration;
use heapless::String;

use super::CommProto;

pub struct Coap {
    at: AtParserHandle,
}

impl Coap {
    pub fn new(at: AtParserHandle) -> Self {
        Self { at }
    }
}

struct CoapRecvState {
    client_id: u8,
    msg_id: u16,
    rsp_code: crate::tasks::at::Line,
}

static COAP_RECV_PENDING: BlockingMutex<CriticalSectionRawMutex, RefCell<Option<CoapRecvState>>> =
    BlockingMutex::new(RefCell::new(None));

pub static COAP_RECV_SIGNAL: Signal<ThreadModeRawMutex, crate::tasks::at::Line> =
    Signal::new();

impl CommProto for Coap {
    async fn init(&self) -> Result<(), AtError> {
        configure_coap(&self.at).await
    }
    async fn connect(&self) -> Result<(), AtError> {
        let _ = crate::tasks::at::register_urc("+QCOAPRECV:", parse_qcoaprecv);
        let (host, port) = super::get_coap_config();
        match open_coap_session(
            &self.at,
            host.as_str(),
            port,
        )
        .await
        {
            Ok(0) => Ok(()),
            Ok(-10) => {
                crate::tasks::at::deregister_urc("+QCOAPRECV:");
                let _ = close_coap_session(&self.at).await;
                Err(AtError::ModemError)
            }
            Ok(_) => {
                crate::tasks::at::deregister_urc("+QCOAPRECV:");
                Err(AtError::ModemError)
            }
            Err(e) => {
                crate::tasks::at::deregister_urc("+QCOAPRECV:");
                Err(e)
            }
        }
    }
    async fn send(&self, payload: &[u8]) -> Result<(), AtError> {
        COAP_RECV_SIGNAL.reset();
        coap_send_payload(&self.at, payload).await
    }
    async fn recv(&self, payload: &mut [u8]) -> Result<usize, AtError> {
        // Wait for COAP_RECV_SIGNAL with a timeout
        let urc_result =
            embassy_time::with_timeout(Duration::from_secs(15), COAP_RECV_SIGNAL.wait()).await;

        match urc_result {
            Ok(msg_payload) => {
                let payload_str = msg_payload.as_str();
                let bytes = payload_str.as_bytes();
                let len = bytes.len();
                if len > payload.len() {
                    defmt::error!(
                        "CoAP recv: payload buffer too small (need {}, got {})",
                        len,
                        payload.len()
                    );
                    return Err(AtError::ParseError);
                }
                payload[..len].copy_from_slice(bytes);
                self.process(payload_str);
                Ok(len)
            }
            Err(_) => {
                defmt::error!("Timeout waiting for CoAP receive URC");
                Err(AtError::Timeout)
            }
        }
    }
    async fn disconnect(&self) -> Result<(), AtError> {
        crate::tasks::at::deregister_urc("+QCOAPRECV:");
        close_coap_session(&self.at).await
    }
    fn process(&self, data: &str) {
        defmt::info!("CoAP process: {}", data);
    }
}

pub async fn configure_coap(at: &AtParserHandle) -> Result<(), AtError> {
    // 绑定 PDP 上下文 1 至 CoAP 客户端 0
    at.send_ok_retry("AT+QCOAPCFG=\"pdpcid\",0,1", Duration::from_millis(500), 3)
        .await?;
    Ok(())
}

pub async fn open_coap_session(
    at: &AtParserHandle,
    server_ip: &str,
    port: u16,
) -> Result<i32, AtError> {
    // Register the +QCOAPOPEN URC handler locally
    let _ = crate::tasks::at::register_urc("+QCOAPOPEN:", parse_qcoapopen);

    let mut sub = at.subscriber();

    let mut cmd = String::<128>::new();
    let _ = write!(cmd, "AT+QCOAPOPEN=0,\"{}\",{}", server_ip, port);
    defmt::info!("Opening CoAP session to {}:{}", server_ip, port);

    // Send command and wait for OK
    if let Err(e) = at.send_ok_retry(&cmd, Duration::from_secs(5), 3).await {
        crate::tasks::at::deregister_urc("+QCOAPOPEN:");
        return Err(e);
    }

    // Wait for the CoapOpen URC
    let urc_result = embassy_time::with_timeout(Duration::from_secs(5), async {
        loop {
            let msg = match sub.next_message().await {
                embassy_sync::pubsub::WaitResult::Message(m) => m,
                embassy_sync::pubsub::WaitResult::Lagged(_) => continue,
            };
            if let crate::tasks::at::Urc::CoapOpen(client_id, res) = msg {
                if client_id == 0 {
                    return res;
                }
            }
        }
    })
    .await;

    // Clean up local registration
    crate::tasks::at::deregister_urc("+QCOAPOPEN:");

    match urc_result {
        Ok(res) => {
            defmt::info!("CoAP session open result URC received: {}", res);
            Ok(res)
        }
        Err(_) => {
            defmt::error!("Timeout waiting for +QCOAPOPEN URC");
            Err(AtError::Timeout)
        }
    }
}

fn parse_qcoapopen(rest: &str) -> Option<crate::tasks::at::Urc> {
    let mut parts = rest.split(',');
    let client_id: u8 = parts.next()?.trim().parse().ok()?;
    let result: i32 = parts.next()?.trim().parse().ok()?;
    Some(crate::tasks::at::Urc::CoapOpen(client_id, result))
}

fn parse_qcoaprecv(rest: &str) -> Option<crate::tasks::at::Urc> {
    // Format: +QCOAPRECV: <clientID>,<msgid>,<rspcode>,<payload_length>
    // e.g. 0,1,"2.05",4
    let mut parts = rest.split(',');
    let client_id: u8 = parts.next()?.trim().parse().ok()?;
    let msg_id: u16 = parts.next()?.trim().parse().ok()?;
    let rsp_code_str = parts.next()?.trim();
    let rsp_code_str = rsp_code_str.strip_prefix('"').unwrap_or(rsp_code_str);
    let rsp_code_str = rsp_code_str.strip_suffix('"').unwrap_or(rsp_code_str);
    let mut rsp_code = crate::tasks::at::Line::new();
    rsp_code.push_str(rsp_code_str).ok()?;
    let payload_len: usize = parts.next()?.trim().parse().ok()?;

    // Save pending state and register the next-line payload parser
    COAP_RECV_PENDING.lock(|cell| {
        *cell.borrow_mut() = Some(CoapRecvState {
            client_id,
            msg_id,
            rsp_code: rsp_code.clone(),
        });
    });
    let _ = crate::tasks::at::register_urc("", parse_coap_payload);

    Some(crate::tasks::at::Urc::CoapRecv(
        client_id,
        msg_id,
        rsp_code,
        payload_len,
    ))
}

fn parse_coap_payload(line: &str) -> Option<crate::tasks::at::Urc> {
    // Deregister the empty-prefix parser immediately
    crate::tasks::at::deregister_urc("");

    // Take the pending state
    let pending = COAP_RECV_PENDING.lock(|cell| cell.borrow_mut().take())?;

    let mut payload = crate::tasks::at::Line::new();
    payload.push_str(line).ok()?;

    Some(crate::tasks::at::Urc::CoapMessage {
        client_id: pending.client_id,
        msg_id: pending.msg_id,
        rsp_code: pending.rsp_code,
        payload,
    })
}

pub async fn close_coap_session(at: &AtParserHandle) -> Result<(), AtError> {
    defmt::info!("Closing CoAP session");
    // 关闭时忽略可能存在的未连接报错，尝试清理会话
    let _ = at
        .send_ok_retry("AT+QCOAPCLOSE=0", Duration::from_secs(3), 3)
        .await;
    Ok(())
}

pub async fn coap_send_payload(at: &AtParserHandle, payload: &[u8]) -> Result<(), AtError> {
    // 设置 CoAP 消息选项 (Option 11 - Uri-Path 为 "telemetry")
    at.send_ok_retry(
        "AT+QCOAPOPTION=0,0,0,11,\"sink\"",
        Duration::from_millis(500),
        3,
    )
    .await?;

    // 发送 CON POST 消息命令格式：AT+QCOAPSEND=0,0,2,1,<len>
    let mut cmd = String::<64>::new();
    let _ = write!(cmd, "AT+QCOAPSEND=0,0,2,1,{}", payload.len());

    // 使用支持追加 payload 数据并以 Ctrl+Z 结尾的特殊写入 API
    at.send_ok_with_payload(&cmd, payload, Duration::from_secs(10))
        .await?;
    Ok(())
}
