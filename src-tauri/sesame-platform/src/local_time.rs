#[cfg(target_os = "linux")]
pub fn utc_offset_seconds(unix_seconds: u64) -> Option<i32> {
    let moment = libc::time_t::try_from(unix_seconds).ok()?;
    let mut local = std::mem::MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: both pointers are valid for this call and localtime_r fills the zeroed struct.
    let local = unsafe {
        if libc::localtime_r(&moment, local.as_mut_ptr()).is_null() {
            return None;
        }
        local.assume_init()
    };
    i32::try_from(local.tm_gmtoff).ok()
}

#[cfg(windows)]
pub fn utc_offset_seconds(unix_seconds: u64) -> Option<i32> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    };

    const TICKS_PER_SECOND: u64 = 10_000_000;
    const UNIX_EPOCH_SECONDS: u64 = 11_644_473_600;
    let ticks = unix_seconds
        .checked_add(UNIX_EPOCH_SECONDS)?
        .checked_mul(TICKS_PER_SECOND)?;
    let utc = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc_parts = SYSTEMTIME::default();
    let mut local_parts = SYSTEMTIME::default();
    let mut local = FILETIME::default();
    // SAFETY: every pointer refers to a live local value and a null zone means the current one.
    let converted = unsafe {
        FileTimeToSystemTime(&utc, &mut utc_parts) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc_parts, &mut local_parts) != 0
            && SystemTimeToFileTime(&local_parts, &mut local) != 0
    };
    let local_ticks = (u64::from(local.dwHighDateTime) << 32) | u64::from(local.dwLowDateTime);
    let difference = i128::from(local_ticks) - i128::from(ticks);
    converted.then(|| i32::try_from(difference / i128::from(TICKS_PER_SECOND)).ok())?
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn utc_offset_seconds(_unix_seconds: u64) -> Option<i32> {
    None
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests {
    use super::utc_offset_seconds;

    #[test]
    fn the_local_offset_stays_inside_the_range_real_time_zones_use() {
        for moment in [0, 1_767_225_600, 1_782_864_000, 4_102_444_800] {
            let offset = utc_offset_seconds(moment).unwrap();
            assert!(
                (-12 * 3600..=14 * 3600).contains(&offset),
                "{moment} {offset}"
            );
            assert_eq!(offset % 60, 0);
        }
    }

    #[test]
    fn a_moment_no_calendar_can_hold_has_no_offset() {
        assert_eq!(utc_offset_seconds(u64::MAX), None);
    }
}
