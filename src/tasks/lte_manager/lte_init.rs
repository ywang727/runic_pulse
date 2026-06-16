use crate::tasks::at::{AtError, AtParserHandle};
use embassy_time::Duration;

#[derive(Clone, Debug, defmt::Format)]
pub struct ModemInfo {
    pub firmware_version: heapless::String<20>,
    pub qappver: heapless::String<20>,
    pub imei: heapless::String<20>,
    //pub cpin: heapless::String<16>,
    pub imsi: heapless::String<20>,
    pub iccid: heapless::String<20>,
}

pub async fn modem_init(at: &AtParserHandle) -> Result<(), AtError> {
    for &cmd in super::lte_config::MODEM_INIT_CMDS {
        at.send_ok_retry(cmd, Duration::from_millis(300), 3).await?;
    }
    Ok(())
}

pub async fn query_modem_info(at: &AtParserHandle) -> Result<ModemInfo, AtError> {
    // 1. AT+CGMR
    let resp_cgmr = at
        .send_ok_retry("AT+CGMR", Duration::from_millis(300), 3)
        .await?;
    let mut firmware_version = heapless::String::new();
    if let Some(line) = resp_cgmr.iter().find(|l| !l.is_empty()) {
        let _ = firmware_version.push_str(line.trim());
    }

    let resp_qappver = at
        .send_ok_retry("AT+QAPPVER", Duration::from_millis(300), 3)
        .await?;
    let mut qappver = heapless::String::new();
    for line in &resp_qappver {
        if let Some(val) = line.strip_prefix("+QAPPVER:") {
            let _ = qappver.push_str(val.trim());
            break;
        }
    }

    let resp_cgsn = at
        .send_ok_retry("AT+CGSN", Duration::from_millis(300), 3)
        .await?;
    let mut imei = heapless::String::new();
    if let Some(line) = resp_cgsn.iter().find(|l| !l.is_empty()) {
        let _ = imei.push_str(line.trim());
    }

    // 3. AT+CPIN?
    // let resp_cpin = at.send_ok_retry("AT+CPIN?", Duration::from_millis(300), 3).await?;
    // let mut cpin = heapless::String::new();
    // for line in &resp_cpin {
    //     if let Some(val) = line.strip_prefix("+CPIN:") {
    //         let _ = cpin.push_str(val.trim());
    //         break;
    //     }
    // }

    // 4. AT+CIMI
    let resp_cimi = at
        .send_ok_retry("AT+CIMI", Duration::from_millis(300), 3)
        .await?;
    let mut imsi = heapless::String::new();
    if let Some(line) = resp_cimi.iter().find(|l| !l.is_empty()) {
        let _ = imsi.push_str(line.trim());
    }

    // 5. AT+QCCID
    let resp_qccid = at
        .send_ok_retry("AT+QCCID", Duration::from_millis(300), 3)
        .await?;
    let mut iccid = heapless::String::new();
    for line in &resp_qccid {
        if let Some(val) = line.strip_prefix("+QCCID:") {
            let _ = iccid.push_str(val.trim());
            break;
        }
    }

    Ok(ModemInfo {
        firmware_version,
        qappver,
        imei,
        //cpin,
        imsi,
        iccid,
    })
}
