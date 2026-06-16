use crate::tasks::at::{AtError, AtParserHandle, Urc};
use core::fmt::Write;
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::Duration;
use heapless::String;

use super::CommProto;

pub const DEFAULT_SERVICE_PORT: u16 = 1883;

pub struct Mqtt {
    at: AtParserHandle,
}

impl Mqtt {
    pub fn new(at: AtParserHandle) -> Self {
        Self { at }
    }
}

pub static MQTT_RECV_SIGNAL: Signal<ThreadModeRawMutex, crate::tasks::at::Line> = Signal::new();

impl CommProto for Mqtt {
    async fn init(&self) -> Result<(), AtError> {
        configure_mqtt(&self.at).await
    }

    async fn connect(&self) -> Result<(), AtError> {
        let _ = crate::tasks::at::register_urc("+QMTRECV:", parse_qmtrecv);

        let (host, port) = super::get_mqtt_config();

        // Step 1: Open MQTT TCP session
        let open_result = match open_mqtt_session(&self.at, host.as_str(), port).await {
            Ok(r) => r,
            Err(e) => {
                crate::tasks::at::deregister_urc("+QMTRECV:");
                return Err(e);
            }
        };

        match open_result {
            0 => {
                // Fresh open – nothing extra needed
            }
            2 => {
                // Socket occupied by a stale session from a prior run.
                // Disconnect the MQTT client layer so QMTCONN won't return ERROR.
                defmt::warn!("MQTT: stale session detected (+QMTOPEN:2), disconnecting first");
                let _ = disconnect_mqtt_client(&self.at).await;
            }
            _ => {
                crate::tasks::at::deregister_urc("+QMTRECV:");
                return Err(AtError::ModemError);
            }
        }

        // Step 2: Connect MQTT client layer
        match connect_mqtt_client(&self.at).await {
            Ok(0) => {
                // Step 3: Subscribe to the per-device ACK topic
                let resp = self
                    .at
                    .send_ok_retry("AT+CGSN", Duration::from_millis(300), 3)
                    .await;
                if let Ok(resp_lines) = resp {
                    let imei = resp_lines
                        .iter()
                        .find(|l| !l.is_empty())
                        .map(|l| l.trim())
                        .unwrap_or("unknown");
                    let mut ack_topic = String::<64>::new();
                    let _ = write!(ack_topic, "runic_pulse/ack/{}", imei);
                    if let Err(e) = mqtt_subscribe(&self.at, ack_topic.as_str()).await {
                        defmt::warn!("MQTT: subscribe to ACK topic failed: {:?}", e);
                    } else {
                        defmt::info!("MQTT: subscribed to ACK topic: {}", ack_topic.as_str());
                    }
                }
                Ok(())
            }
            Ok(_) => {
                crate::tasks::at::deregister_urc("+QMTRECV:");
                let _ = close_mqtt_session(&self.at).await;
                Err(AtError::ModemError)
            }
            Err(e) => {
                crate::tasks::at::deregister_urc("+QMTRECV:");
                let _ = close_mqtt_session(&self.at).await;
                Err(e)
            }
        }
    }

    async fn send(&self, payload: &[u8]) -> Result<(), AtError> {
        MQTT_RECV_SIGNAL.reset();
        // 1. Publish the telemetry
        mqtt_publish_payload(&self.at, payload).await?;
        // 2. Wait for a server-side ACK on the subscribed ACK topic
        let mut ack_buf = [0u8; 32];
        match self.recv(&mut ack_buf).await {
            Ok(len) => {
                let msg = core::str::from_utf8(&ack_buf[..len]).unwrap_or("").trim();
                defmt::info!("MQTT: received downlink payload: {:?}", msg);
                if msg == "ack" {
                    Ok(())
                } else {
                    defmt::warn!("MQTT: unexpected downlink (expected \"ack\"): {:?}", msg);
                    Err(AtError::ParseError)
                }
            }
            Err(e) => {
                defmt::error!("MQTT: timeout waiting for server ACK");
                Err(e)
            }
        }
    }

    async fn recv(&self, payload: &mut [u8]) -> Result<usize, AtError> {
        // Wait for MQTT_RECV_SIGNAL with a timeout
        let urc_result =
            embassy_time::with_timeout(Duration::from_secs(15), MQTT_RECV_SIGNAL.wait()).await;

        match urc_result {
            Ok(msg_payload) => {
                let payload_str = msg_payload.as_str();
                let bytes = payload_str.as_bytes();
                let len = bytes.len();
                if len > payload.len() {
                    defmt::error!(
                        "MQTT recv: payload buffer too small (need {}, got {})",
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
                defmt::error!("Timeout waiting for MQTT receive URC");
                Err(AtError::Timeout)
            }
        }
    }

    async fn disconnect(&self) -> Result<(), AtError> {
        crate::tasks::at::deregister_urc("+QMTRECV:");
        disconnect_mqtt_client(&self.at).await
        //close_mqtt_session(&self.at).await
    }

    fn process(&self, data: &str) {
        defmt::info!("MQTT process: {}", data);
    }
}

pub async fn configure_mqtt(at: &AtParserHandle) -> Result<(), AtError> {
    // Set MQTT version to 3.1.1 (4)
    at.send_ok_retry("AT+QMTCFG=\"version\",0,4", Duration::from_millis(500), 3)
        .await?;
    // Bind PDP context 1 to MQTT client 0
    at.send_ok_retry("AT+QMTCFG=\"pdpcid\",0,1", Duration::from_millis(500), 3)
        .await?;
    Ok(())
}

pub async fn open_mqtt_session(
    at: &AtParserHandle,
    server_ip: &str,
    port: u16,
) -> Result<i32, AtError> {
    // Register the +QMTOPEN URC handler locally
    let _ = crate::tasks::at::register_urc("+QMTOPEN:", parse_qmtopen);

    let mut sub = at.subscriber();

    let mut cmd = String::<128>::new();
    let _ = write!(cmd, "AT+QMTOPEN=0,\"{}\",{}", server_ip, port);
    defmt::info!("Opening MQTT session to {}:{}", server_ip, port);

    // Send command and wait for OK
    if let Err(e) = at.send_ok(&cmd, Duration::from_secs(5)).await {
        crate::tasks::at::deregister_urc("+QMTOPEN:");
        return Err(e);
    }

    // Wait for the MqttOpen URC
    let urc_result = embassy_time::with_timeout(Duration::from_secs(10), async {
        loop {
            let msg = match sub.next_message().await {
                embassy_sync::pubsub::WaitResult::Message(m) => m,
                embassy_sync::pubsub::WaitResult::Lagged(_) => continue,
            };
            if let crate::tasks::at::Urc::MqttOpen(client_idx, res) = msg {
                if client_idx == 0 {
                    return res;
                }
            }
        }
    })
    .await;

    // Clean up local registration
    crate::tasks::at::deregister_urc("+QMTOPEN:");

    match urc_result {
        Ok(res) => {
            defmt::info!("MQTT session open result URC received: {}", res);
            Ok(res)
        }
        Err(_) => {
            defmt::error!("Timeout waiting for +QMTOPEN URC");
            Err(AtError::Timeout)
        }
    }
}

pub async fn connect_mqtt_client(at: &AtParserHandle) -> Result<i32, AtError> {
    // Register the +QMTCONN URC handler locally
    let _ = crate::tasks::at::register_urc("+QMTCONN:", parse_qmtconn);

    let mut sub = at.subscriber();

    // Query IMEI as the client ID to avoid collisions
    let resp_cgsn = at
        .send_ok_retry("AT+CGSN", Duration::from_millis(300), 3)
        .await?;
    let client_id = resp_cgsn
        .iter()
        .find(|l| !l.is_empty())
        .map(|l| l.trim())
        .unwrap_or("bg95_client");

    let mut cmd = String::<128>::new();
    let _ = write!(cmd, "AT+QMTCONN=0,\"{}\"", client_id);
    defmt::info!("Connecting MQTT client with ID: {}", client_id);

    // Send command and wait for OK
    if let Err(e) = at.send_ok(&cmd, Duration::from_secs(5)).await {
        crate::tasks::at::deregister_urc("+QMTCONN:");
        return Err(e);
    }

    // Wait for the MqttConn URC
    let urc_result = embassy_time::with_timeout(Duration::from_secs(15), async {
        loop {
            let msg = match sub.next_message().await {
                embassy_sync::pubsub::WaitResult::Message(m) => m,
                embassy_sync::pubsub::WaitResult::Lagged(_) => continue,
            };
            if let crate::tasks::at::Urc::MqttConn(client_idx, res, _ret_code) = msg {
                if client_idx == 0 {
                    return res;
                }
            }
        }
    })
    .await;

    // Clean up local registration
    crate::tasks::at::deregister_urc("+QMTCONN:");

    match urc_result {
        Ok(res) => {
            defmt::info!("MQTT client connect result URC received: {}", res);
            Ok(res)
        }
        Err(_) => {
            defmt::error!("Timeout waiting for +QMTCONN URC");
            Err(AtError::Timeout)
        }
    }
}

pub async fn disconnect_mqtt_client(at: &AtParserHandle) -> Result<(), AtError> {
    defmt::info!("Disconnecting MQTT client");
    let _ = at
        .send_ok_retry("AT+QMTDISC=0", Duration::from_secs(3), 3)
        .await;
    Ok(())
}

pub async fn close_mqtt_session(at: &AtParserHandle) -> Result<(), AtError> {
    defmt::info!("Closing MQTT session");
    let _ = at.send_ok("AT+QMTDISC=0", Duration::from_secs(3)).await;
    let _ = at.send_ok("AT+QMTCLOSE=0", Duration::from_secs(3)).await;
    Ok(())
}

pub async fn mqtt_publish_payload(at: &AtParserHandle, payload: &[u8]) -> Result<(), AtError> {
    // AT+QMTPUB=<client_idx>,<msg_id>,<qos>,<retain>,"<topic>"
    // As shown in the manual page, msg_id can be 0 for QoS 0, and msg_len is omitted.
    let mut cmd = String::<128>::new();
    let _ = write!(cmd, "AT+QMTPUB=0,0,0,0,\"runic_pulse/telemetry\"");

    // Send payload using send_ok_with_payload API which ends with Ctrl+Z
    at.send_ok_with_payload(&cmd, payload, Duration::from_secs(10))
        .await?;
    Ok(())
}

/// Subscribe to an MQTT topic with QoS 0.
/// `AT+QMTSUB=<client_idx>,<msg_id>,"<topic>",<qos>`
pub async fn mqtt_subscribe(at: &AtParserHandle, topic: &str) -> Result<(), AtError> {
    let mut cmd = String::<128>::new();
    let _ = write!(cmd, "AT+QMTSUB=0,1,\"{}\",0", topic);
    defmt::info!("MQTT: subscribing to {}", topic);
    at.send_ok(&cmd, Duration::from_secs(5)).await?;
    Ok(())
}

fn parse_qmtopen(rest: &str) -> Option<Urc> {
    let mut parts = rest.split(',');
    let client_idx: u8 = parts.next()?.trim().parse().ok()?;
    let result: i32 = parts.next()?.trim().parse().ok()?;
    Some(Urc::MqttOpen(client_idx, result))
}

fn parse_qmtconn(rest: &str) -> Option<Urc> {
    let mut parts = rest.split(',');
    let client_idx: u8 = parts.next()?.trim().parse().ok()?;
    let result: i32 = parts.next()?.trim().parse().ok()?;
    let ret_code: i32 = parts
        .next()
        .map(|s| s.trim().parse().unwrap_or(-1))
        .unwrap_or(-1);
    Some(Urc::MqttConn(client_idx, result, ret_code))
}

fn parse_qmtrecv(rest: &str) -> Option<Urc> {
    // Format: +QMTRECV: <client_idx>,<msg_id>,"<topic>","<payload>"
    let comma1 = rest.find(',')?;
    let client_idx: u8 = rest[..comma1].trim().parse().ok()?;

    let rest2 = &rest[comma1 + 1..];
    let comma2 = rest2.find(',')?;
    let msg_id: u16 = rest2[..comma2].trim().parse().ok()?;

    let rest3 = &rest2[comma2 + 1..];
    let rest3_trimmed = rest3.trim(); // should start with topic, e.g., "topic",...

    // Topic starts with quote
    if !rest3_trimmed.starts_with('"') {
        return None;
    }
    let end_quote_topic = rest3_trimmed[1..].find('"')?;
    let topic_str = &rest3_trimmed[1..1 + end_quote_topic];

    // After topic quote, there should be a comma, then a quote for payload
    let post_topic = &rest3_trimmed[1 + end_quote_topic + 1..];
    let comma_pos = post_topic.find(',')?;
    let post_comma = post_topic[comma_pos + 1..].trim();

    if !post_comma.starts_with('"') {
        return None;
    }

    // Payload is from the first quote to the last quote
    let payload_raw = &post_comma[1..];
    let payload_str = if payload_raw.ends_with('"') {
        &payload_raw[..payload_raw.len() - 1]
    } else {
        payload_raw
    };

    let mut topic = crate::tasks::at::Line::new();
    topic.push_str(topic_str).ok()?;

    let mut payload = crate::tasks::at::Line::new();
    payload.push_str(payload_str).ok()?;

    // Wake up any task blocked in recv() with the received payload.
    // This is the primary mechanism; URC::MqttMessage is also published
    // to the pubsub channel for any future subscribers.
    MQTT_RECV_SIGNAL.signal(payload.clone());

    Some(Urc::MqttMessage {
        client_idx,
        msg_id,
        topic,
        payload,
    })
}
