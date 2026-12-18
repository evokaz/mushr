use std::time::{SystemTime, UNIX_EPOCH};

pub(super) fn format_timestamp(time: SystemTime) -> String {
    local_timestamp(time).unwrap_or_else(|| {
        let seconds = time
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            % 86_400;
        format!(
            "{} {:02}:{:02}:{:02} UTC",
            super::utc_date_stamp_at(time),
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    })
}

#[cfg(unix)]
fn local_timestamp(time: SystemTime) -> Option<String> {
    let seconds: libc::time_t = time
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs()
        .try_into()
        .ok()?;
    // Use a locale object so logging never changes the process-wide locale.
    unsafe {
        let mut tm = std::mem::zeroed::<libc::tm>();
        if libc::localtime_r(&seconds, &mut tm).is_null() {
            return None;
        }
        let numeric = || {
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                tm.tm_year + 1900,
                tm.tm_mon + 1,
                tm.tm_mday,
                tm.tm_hour,
                tm.tm_min,
                tm.tm_sec
            )
        };
        let locale = libc::newlocale(
            libc::LC_TIME_MASK | libc::LC_CTYPE_MASK,
            c"".as_ptr(),
            std::ptr::null_mut(),
        );
        if locale.is_null() {
            return Some(numeric());
        }
        let mut buffer = [0u8; 512];
        let length = libc::strftime_l(
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            c"%x %X".as_ptr(),
            &tm,
            locale,
        );
        libc::freelocale(locale);
        Some(match std::str::from_utf8(&buffer[..length]) {
            Ok(value) if !value.is_empty() => value.to_owned(),
            _ => numeric(),
        })
    }
}

#[cfg(windows)]
fn local_timestamp(time: SystemTime) -> Option<String> {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Globalization::{GetDateFormatEx, GetTimeFormatEx},
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    };
    // FILETIME counts 100 ns intervals since 1601.
    let elapsed = time.duration_since(UNIX_EPOCH).ok()?;
    let ticks =
        116_444_736_000_000_000u64.checked_add((elapsed.as_nanos() / 100).try_into().ok()?)?;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&file_time, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0
        {
            return None;
        }
        let mut date = [0u16; 256];
        let mut clock = [0u16; 256];
        let date_len = GetDateFormatEx(
            std::ptr::null(),
            0,
            &local,
            std::ptr::null(),
            date.as_mut_ptr(),
            date.len() as i32,
            std::ptr::null(),
        );
        let time_len = GetTimeFormatEx(
            std::ptr::null(),
            0,
            &local,
            std::ptr::null(),
            clock.as_mut_ptr(),
            clock.len() as i32,
        );
        if date_len <= 0 || time_len <= 0 {
            return None;
        }
        let date = String::from_utf16(&date[..date_len as usize - 1]).ok()?;
        let clock = String::from_utf16(&clock[..time_len as usize - 1]).ok()?;
        Some(format!("{date} {clock}"))
    }
}

#[cfg(not(any(unix, windows)))]
fn local_timestamp(_: SystemTime) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_is_readable() {
        let stamp = format_timestamp(UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000));
        assert!(!stamp.is_empty());
        assert!(stamp.contains(' '));
        assert!(!stamp.contains("1700000000"));
    }
}
