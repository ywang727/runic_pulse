fn is_leap_year(year: u32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// Convert day/month/year/hour/min/sec to Unix epoch timestamp.
/// `year_relative` is relative to 2000 (e.g. 26 for 2026).
pub fn date_to_epoch(
    day: u32,
    month: u32,
    year_relative: u32,
    hour: u32,
    min: u32,
    sec: u32,
) -> u64 {
    let year = year_relative + 2000;
    let days_in_month = [0, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut total_days: u64 = 0;

    for y in 1970..year {
        total_days += if is_leap_year(y) { 366 } else { 365 };
    }

    for m in 1..month {
        if m < 13 {
            total_days += days_in_month[m as usize] as u64;
        }
        if m == 2 && is_leap_year(year) {
            total_days += 1;
        }
    }

    total_days += (day.saturating_sub(1)) as u64;
    total_days * 86400 + (hour as u64) * 3600 + (min as u64) * 60 + (sec as u64)
}

// QGPSLOC: 154850.190,4339.3618N,07936.0923W,1.4,164.0,3,0.00,0.0,0.0,280526,07
pub fn parse_gps_time(s: &str) -> Option<u64> {
    let mut parts = s.split(',');
    let utc_str = parts.next()?;
    let _lat_str = parts.next()?;
    let _lon_str = parts.next()?;
    let _hdop = parts.next()?;
    let _alt_str = parts.next()?;
    let _fix = parts.next()?;
    let _cog = parts.next()?;
    let _spkm_str = parts.next()?;
    let _spkn_str = parts.next()?;
    let date_str = parts.next()?;

    if utc_str.len() < 6 || date_str.len() < 6 {
        return None;
    }

    let hh = utc_str[0..2].parse::<u32>().ok()?;
    let mm = utc_str[2..4].parse::<u32>().ok()?;
    let ss = utc_str[4..6].parse::<u32>().ok()?;

    let dd = date_str[0..2].parse::<u32>().ok()?;
    let month = date_str[2..4].parse::<u32>().ok()?;
    let yy = date_str[4..6].parse::<u32>().ok()?;

    Some(date_to_epoch(dd, month, yy, hh, mm, ss))
}

pub fn parse_cclk_time(line: &str) -> Option<u64> {
    let line = line.trim();
    if !line.starts_with("+CCLK:") {
        return None;
    }
    let rest = line["+CCLK:".len()..].trim();
    let rest = rest.trim_matches('"'); // remove surrounding quotes

    // Split by comma: "yy/MM/dd,hh:mm:ss+zz"
    let mut parts = rest.split(',');
    let date_part = parts.next()?; // "yy/MM/dd"
    let time_part = parts.next()?; // "hh:mm:ss+zz" or "hh:mm:ss"

    // Parse date: "yy/MM/dd"
    let mut date_fields = date_part.split('/');
    let yy = date_fields.next()?.parse::<u32>().ok()?;
    let month = date_fields.next()?.parse::<u32>().ok()?;
    let dd = date_fields.next()?.parse::<u32>().ok()?;

    // Parse time: "hh:mm:ss+zz" or similar
    if time_part.len() < 8 {
        return None;
    }
    let hh = time_part[0..2].parse::<u32>().ok()?;
    let mm = time_part[3..5].parse::<u32>().ok()?;
    let ss = time_part[6..8].parse::<u32>().ok()?;

    Some(date_to_epoch(dd, month, yy, hh, mm, ss))
}

#[derive(Clone, Copy, Debug, defmt::Format, Default, PartialEq)]
pub struct GpsData {
    pub lat: f32,
    pub lon: f32,
    pub alt: f32,
    pub speed: f32,
}

fn parse_lat_lon(s: &str, _is_lon: bool) -> Option<f32> {
    if s.is_empty() {
        return None;
    }
    let last_char = s.chars().last()?;
    let sign = match last_char {
        'N' | 'E' => 1.0,
        'S' | 'W' => -1.0,
        _ => return None,
    };
    let val_str = &s[..s.len() - 1];
    let val = val_str.parse::<f32>().ok()?;

    let deg = (val / 100.0) as i32;
    let min = val - (deg as f32 * 100.0);
    Some(sign * (deg as f32 + min / 60.0))
}

pub fn parse_gps_loc(s: &str) -> Option<GpsData> {
    let mut parts = s.split(',');
    let _utc = parts.next()?;
    let lat_str = parts.next()?;
    let lon_str = parts.next()?;
    let _hdop = parts.next()?;
    let alt_str = parts.next()?;
    let _fix = parts.next()?;
    let _cog = parts.next()?;
    let spkm_str = parts.next()?;

    let lat = parse_lat_lon(lat_str, false)?;
    let lon = parse_lat_lon(lon_str, true)?;
    let alt = alt_str.parse::<f32>().ok()?;
    let speed = spkm_str.parse::<f32>().ok()?;

    Some(GpsData {
        lat,
        lon,
        alt,
        speed,
    })
}

#[cfg(target_arch = "arm")]
pub fn semihosting_exit() -> ! {
    loop {
        unsafe {
            core::arch::asm!(
                "mov r0, #0x18",
                "mov r1, r2",
                "bkpt #0xab",
                in("r2") 0x20026,
                options(noreturn)
            );
        }
    }
}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    #[test]
    fn test_is_leap_year() {
        assert!(is_leap_year(2000));
        assert!(is_leap_year(2004));
        assert!(is_leap_year(2024));
        assert!(!is_leap_year(1900));
        assert!(!is_leap_year(2023));
        assert!(!is_leap_year(2100));
    }

    #[test]
    fn test_date_to_epoch() {
        // 2000-01-01 00:00:00 UTC
        assert_eq!(date_to_epoch(1, 1, 0, 0, 0, 0), 946684800);
        // 2026-05-28 15:48:50 UTC
        assert_eq!(date_to_epoch(28, 5, 26, 15, 48, 50), 1779983330);
    }

    #[test]
    fn test_parse_gps_time_valid() {
        let gps_str = "154850.190,4339.3618N,07936.0923W,1.4,164.0,3,0.00,0.0,0.0,280526,07";
        let parsed = parse_gps_time(gps_str);
        assert_eq!(parsed, Some(1779983330));
    }

    #[test]
    fn test_parse_gps_time_invalid() {
        // Missing fields
        assert_eq!(parse_gps_time("154850.190,4339.3618N,07936.0923W"), None);
        // Invalid date/time format
        assert_eq!(
            parse_gps_time("1548.190,4339.3618N,07936.0923W,1.4,164.0,3,0.00,0.0,0.0,2805,07"),
            None
        );
    }

    #[test]
    fn test_parse_cclk_time_valid() {
        let cclk_str = "+CCLK: \"26/05/28,15:48:50+00\"";
        let parsed = parse_cclk_time(cclk_str);
        assert_eq!(parsed, Some(1779983330));
    }

    #[test]
    fn test_parse_cclk_time_invalid() {
        // Wrong prefix
        assert_eq!(parse_cclk_time("+COPS: 0"), None);
        // Bad date separator
        assert_eq!(parse_cclk_time("+CCLK: \"26-05-28,15:48:50\""), None);
    }

    #[test]
    fn test_parse_lat_lon() {
        let lat = parse_lat_lon("4339.3618N", false);
        assert!(lat.is_some());
        let val = lat.unwrap();
        assert!((val - 43.65603).abs() < 0.0001);

        let lon = parse_lat_lon("07936.0923W", true);
        assert!(lon.is_some());
        let val_lon = lon.unwrap();
        assert!((val_lon - (-79.601538)).abs() < 0.0001);
    }

    #[test]
    fn test_parse_gps_loc() {
        let gps_str = "154850.190,4339.3618N,07936.0923W,1.4,164.0,3,0.00,0.0,0.0,280526,07";
        let parsed = parse_gps_loc(gps_str);
        assert!(parsed.is_some());
        let data = parsed.unwrap();
        assert!((data.lat - 43.65603).abs() < 0.0001);
        assert!((data.lon - (-79.601538)).abs() < 0.0001);
        assert_eq!(data.alt, 164.0);
        assert_eq!(data.speed, 0.00);
    }
}
