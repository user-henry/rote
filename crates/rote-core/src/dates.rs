//! 日期换算。内核不依赖时区库：调用方（Windows 层）用系统本地时间算出 "YYYY-MM-DD"
//! 再传进来；这里只提供从 Unix 毫秒到 UTC 日期的换算，供测试与 CLU 使用。

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Howard Hinnant 的 civil_from_days 算法。
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as i64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn utc_date_from_ms(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_known_epochs() {
        assert_eq!(utc_date_from_ms(0), "1970-01-01");
        assert_eq!(utc_date_from_ms(1_700_000_000_000), "2023-11-14");
    }

    #[test]
    fn round_trips_some_days() {
        for days in [0i64, 1, 59, 365, 11_000, 20_000] {
            let (y, m, d) = civil_from_days(days);
            assert!(y >= 1970 && (1..=12).contains(&m) && (1..=31).contains(&d));
        }
    }
}
