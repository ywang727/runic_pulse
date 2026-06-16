use crate::tasks::at::{AtError, AtParserHandle};
use core::fmt::Write;
use embassy_time::Duration;
use heapless::String;

// ===========================================================================
// Centralized LTE Configuration Parameters
// ===========================================================================

/// Modem initialization command sequence
pub const MODEM_INIT_CMDS: &[&str] = &[
    "ATE0",
    "AT+QURCCFG=\"urcport\",\"uart1\"",
    "AT+CEREG=4",
    "AT+COPS=3,2",
    "AT+CMEE=2",
    "AT+QGPSCFG=\"priority\",0",
    "AT+QCFG=\"psm/urc\",1",
    "AT+CPSMS=0",
    "AT+QNWCFG=\"activetimer\",0,10000",
];

/// iotopmode: 1 (eMTC only), 2 (NB-IoT only), 0 (both)
pub const IOTOPMODE: &str = "1";

/// nwscanseq: 020301 (eMTC -> NB-IoT -> GSM)
pub const NWSCANSEQ: &str = "020301";

/// nwscanmode: 3 (LTE only), 0 (automatic)
pub const NWSCANMODE: &str = "3";

/// band: <gsmbandval>,<catmbandval>,<nbibandval> (e.g., "0,80000,80000")
pub const BAND: &str = "0,80000,80000";

/// Default target IP for UDP communication
pub const DEFAULT_SERVICE_IP: &str = "134.102.218.18";

/// Default target port for UDP communication
pub const DEFAULT_SERVICE_PORT: u16 = 5683;

// ===========================================================================
// Configuration and Query Methods
// ===========================================================================

/// 1. 查询 PDP 上下文配置与动态参数 (AT+CGDCONT?, AT+CGCONTRDP)
pub async fn query_pdp_contexts(at: &AtParserHandle) -> Result<(), AtError> {
    let resp_cgdcont = at
        .send_ok_retry("AT+CGDCONT?", Duration::from_millis(500), 3)
        .await?;
    for line in &resp_cgdcont {
        if line.starts_with("+CGDCONT:") {
            defmt::info!("PDP Context: {}", line);
        }
    }

    let resp_cgcontrdp = at
        .send_ok_retry("AT+CGCONTRDP", Duration::from_millis(1000), 3)
        .await?;
    for line in &resp_cgcontrdp {
        if line.starts_with("+CGCONTRDP:") {
            defmt::info!("PDP Active Params: {}", line);
        }
    }
    Ok(())
}

/// 2. 读取并检测配置，如果不等于期待的值，则运行相应的设置命令
/// (AT+QCFG="iotopmode", AT+QCFG="nwscanseq", AT+QCFG="nwscanmode", AT+QCFG="band")
pub async fn check_and_set_qcfg(
    at: &AtParserHandle,
    param: &str,
    expected_val: &str,
) -> Result<(), AtError> {
    let mut query_cmd = String::<64>::new();
    let _ = write!(query_cmd, "AT+QCFG=\"{}\"", param);

    let resp = at
        .send_ok_retry(&query_cmd, Duration::from_millis(500), 3)
        .await?;

    let mut current_val = None;
    let mut prefix = String::<64>::new();
    let _ = write!(prefix, "+QCFG: \"{}\",", param);

    for line in &resp {
        if line.starts_with(prefix.as_str()) {
            current_val = Some(line[prefix.len()..].trim());
            break;
        }
    }

    if current_val != Some(expected_val) {
        let mut set_cmd = String::<128>::new();
        let _ = write!(set_cmd, "AT+QCFG=\"{}\",{}", param, expected_val);
        defmt::info!(
            "QCFG: current {} is {:?}, setting to {}",
            param,
            current_val,
            expected_val
        );
        at.send_ok_retry(&set_cmd, Duration::from_millis(1000), 3)
            .await?;
    } else {
        defmt::info!("QCFG: {} is already {}", param, expected_val);
    }

    Ok(())
}

pub async fn configure_lte_settings(at: &AtParserHandle) -> Result<(), AtError> {
    check_and_set_qcfg(at, "iotopmode", IOTOPMODE).await?;
    check_and_set_qcfg(at, "nwscanseq", NWSCANSEQ).await?;
    check_and_set_qcfg(at, "nwscanmode", NWSCANMODE).await?;
    check_and_set_qcfg(at, "band", BAND).await?;
    Ok(())
}

/// 3. PDP 激活与状态查询 (AT+QIACT=1, AT+QIACT?) 及网络质量与信息 (AT+QCSQ, AT+QNWINFO)
pub async fn activate_pdp_context(at: &AtParserHandle) -> Result<(), AtError> {
    let activated = at
        .send_parse_retry(
            "AT+QIACT?",
            Duration::from_millis(500),
            |resp| {
                let mut act = false;
                for line in resp {
                    if line.starts_with("+QIACT:") {
                        let rest = &line["+QIACT:".len()..];
                        let mut parts = rest.split(',');
                        if let Some(cid_str) = parts.next() {
                            if cid_str.trim() == "1" {
                                if let Some(state_str) = parts.next() {
                                    if state_str.trim() == "1" {
                                        act = true;
                                    }
                                }
                            }
                        }
                    }
                }
                Some(act)
            },
            3,
        )
        .await?;

    if !activated {
        defmt::info!("PDP Context 1 is deactivated. Activating...");
        at.send_ok_retry("AT+QIACT=1", Duration::from_secs(10), 3)
            .await?;
    } else {
        defmt::info!("PDP Context 1 is already activated.");
    }
    Ok(())
}

pub async fn query_signal_and_network_info(at: &AtParserHandle) -> Result<(), AtError> {
    let resp_qcsq = at
        .send_ok_retry("AT+QCSQ", Duration::from_millis(500), 3)
        .await?;
    for line in &resp_qcsq {
        if line.starts_with("+QCSQ:") {
            defmt::info!("Signal Quality: {}", line);
        }
    }

    let resp_qnwinfo = at
        .send_ok_retry("AT+QNWINFO", Duration::from_millis(500), 3)
        .await?;
    for line in &resp_qnwinfo {
        if line.starts_with("+QNWINFO:") {
            defmt::info!("Network Info: {}", line);
        }
    }
    Ok(())
}

/// 4. 开启网络 socket 连接 (AT+QIOPEN)
pub async fn open_udp_socket(
    at: &AtParserHandle,
    service_ip: &str,
    port: u16,
) -> Result<(), AtError> {
    let mut cmd = String::<128>::new();
    let _ = write!(cmd, "AT+QIOPEN=1,1,\"UDP\",\"{}\",{}", service_ip, port);
    defmt::info!("Opening UDP socket: {}", cmd.as_str());
    at.send_ok_retry(&cmd, Duration::from_secs(5), 3).await?;
    Ok(())
}
