//! Crash timestamps and bounded, asynchronous SeriesEMUXS session diagnostics.

#[path = "Logging/SessionLog.rs"]
mod SessionLog;
pub use SessionLog::{BeginSession, GpuTimesRequested, IsActive};

/// `YYYYMMDD-HHMMSS` (UTC) for `secs` seconds since the Unix epoch.
pub fn StampUtc(secs: u64) -> String
{
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}-{:02}{:02}{:02}", rest / 3600, (rest % 3600) / 60, rest % 60)
}

/// `YYYYMMDD-HHMMSS` (UTC) for now.
pub fn StampNow() -> String
{
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    StampUtc(now)
}

#[cfg(test)]
mod Tests
{
    use super::*;

    #[test]
    fn StampFormatsKnownEpoch()
    {
        assert_eq!(StampUtc(0), "19700101-000000");
        assert_eq!(StampUtc(1_735_689_600), "20250101-000000");
    }
}
