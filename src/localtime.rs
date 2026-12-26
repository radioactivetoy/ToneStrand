//! The computer's local time for a Unix time, for showing dates ("Changed", backup times). Files keep UTC in
//! their names; this is only for what the person reads. Falls back to UTC where the system can't say.

/// How many seconds local time is ahead of UTC at this Unix time (0 when unknown).
pub fn offset_secs(secs: u64) -> i64 {
    #[cfg(unix)]
    {
        let t = secs as libc::time_t;
        // SAFETY: `tm` is plain data that `localtime_r` fills in; `t` outlives the call.
        unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            if libc::localtime_r(&t, &mut tm).is_null() {
                return 0;
            }
            tm.tm_gmtoff as i64
        }
    }
    #[cfg(windows)]
    {
        windows_offset(secs).unwrap_or(0)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = secs;
        0
    }
}

/// Unix seconds as (year, month, day, hour, minute) in local time.
pub fn civil(secs: u64) -> (i64, u32, u32, u32, u32) {
    let local = (secs as i64).saturating_add(offset_secs(secs)).max(0) as u64;
    crate::files::civil(local)
}

#[cfg(windows)]
fn windows_offset(secs: u64) -> Option<i64> {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToSystemTime(file: *const FileTime, system: *mut SystemTime) -> i32;
        fn SystemTimeToTzSpecificLocalTime(zone: *const std::ffi::c_void, utc: *const SystemTime, local: *mut SystemTime) -> i32;
    }
    // 100 ns steps since 1601-01-01.
    let ticks = (secs.checked_add(11_644_473_600)?).checked_mul(10_000_000)?;
    let file = FileTime { low: ticks as u32, high: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SystemTime::default(), SystemTime::default());
    // SAFETY: plain-data structs of the layout Windows documents, valid for the calls; a null zone means the current one.
    let ok =
        unsafe { FileTimeToSystemTime(&file, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0 };
    if !ok {
        return None;
    }
    let seconds = |t: &SystemTime| {
        days_from_civil(i64::from(t.year), i64::from(t.month), i64::from(t.day)) * 86_400
            + i64::from(t.hour) * 3600
            + i64::from(t.minute) * 60
            + i64::from(t.second)
    };
    Some(seconds(&local) - seconds(&utc))
}

/// Days from 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
#[cfg(any(windows, test))]
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offset_is_a_sane_whole_number_of_quarter_hours() {
        for secs in [0, 1_700_000_000, 1_766_700_000, 1_780_000_000] {
            let o = offset_secs(secs);
            assert!((-14 * 3600..=14 * 3600).contains(&o), "{o}");
            assert_eq!(o % 900, 0, "{o}");
        }
    }

    #[test]
    fn local_civil_is_utc_civil_shifted_by_the_offset() {
        let secs = 1_766_700_000;
        let o = offset_secs(secs);
        assert_eq!(civil(secs), crate::files::civil((secs as i64 + o) as u64));
    }

    #[test]
    fn days_from_civil_matches_the_known_dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 2, 29), 11_016);
        assert_eq!(days_from_civil(2026, 12, 26), 20_813);
    }
}
