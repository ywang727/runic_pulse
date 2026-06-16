use crate::tasks::at::{RegStatus, Urc, UrcEntry};

pub static BG95_BASIC_URCS: &[UrcEntry] = &[
    ("APP RDY", parse_app_rdy),
    ("PSM POWER DOWN", parse_psm_power_down),
    ("+CEREG:", parse_cereg),
];

fn parse_app_rdy(rest: &str) -> Option<Urc> {
    defmt::trace!("Received URC APP RDY: {}", rest);
    Some(Urc::AppRdy)
}

fn parse_psm_power_down(rest: &str) -> Option<Urc> {
    defmt::trace!("Received URC PSM POWER DOWN: {}", rest);
    Some(Urc::PsmPowerDown)
}

fn parse_cereg(rest: &str) -> Option<Urc> {
    defmt::trace!("Received URC +CEREG: {}", rest);
    let count = rest.split(',').count();
    if count >= 5 {
        let mut parts = rest.split(',');
        let _n = parts.next()?;
        let stat_str = parts.next()?;
        let stat: u8 = stat_str.trim().parse().ok()?;
        Some(Urc::EpsNetworkReg(RegStatus::from_u8(stat)))
    } else {
        None
    }
}

//  +QIURC: "recv",<id>  or  "closed",<id>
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

#[embassy_executor::task]
pub async fn urc_listener_task(handle: crate::tasks::at::AtParserHandle) {
    use crate::tasks::lte_manager::LteEvent;
    use crate::tasks::lte_manager::manager::lte_event_push;

    let mut sub = handle.subscriber();
    loop {
        let urc = match sub.next_message().await {
            embassy_sync::pubsub::WaitResult::Message(m) => m,
            embassy_sync::pubsub::WaitResult::Lagged(_) => continue,
        };
        match urc.clone() {
            Urc::AppRdy => {
                lte_event_push(LteEvent::AppRdyReceived).await;
            }
            Urc::EpsNetworkReg(status) => {
                if status == RegStatus::Home || status == RegStatus::Roaming {
                    lte_event_push(LteEvent::ConnectedOk).await;
                } else {
                    lte_event_push(LteEvent::UrcReceived(urc)).await;
                }
            }
            Urc::NetworkReg(status) => {
                if status == RegStatus::Home || status == RegStatus::Roaming {
                    lte_event_push(LteEvent::ConnectedOk).await;
                } else {
                    lte_event_push(LteEvent::UrcReceived(urc)).await;
                }
            }
            Urc::CoapMessage { client_id, msg_id: _, rsp_code: _, payload } => {
                if client_id == 0 {
                    crate::tasks::lte_manager::comm::coap::COAP_RECV_SIGNAL.signal(payload);
                }
            }
            Urc::MqttMessage { client_idx, msg_id: _, topic: _, payload } => {
                if client_idx == 0 {
                    crate::tasks::lte_manager::comm::mqtt::MQTT_RECV_SIGNAL.signal(payload);
                }
            }
            other => {
                lte_event_push(LteEvent::UrcReceived(other)).await;
            }
        }
    }
}
