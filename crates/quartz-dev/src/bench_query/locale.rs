//! User week start for benchmark queries.
use quartz_protocol::state::Weekday;
use windows::{Win32::Globalization, core::PCWSTR};

pub(super) fn read_first_weekday() -> Result<Weekday, ()> {
    // The setting is one digit followed by a terminating null.
    let mut buffer = [0_u16; 2];
    // SAFETY: A null locale name selects the current user; the output is a writable UTF-16 buffer.
    if unsafe {
        Globalization::GetLocaleInfoEx(
            PCWSTR::null(),
            Globalization::LOCALE_IFIRSTDAYOFWEEK,
            Some(&mut buffer),
        )
    } != 2
    {
        return Err(());
    }
    match char::from_u32(u32::from(buffer[0])) {
        Some('0') => Ok(Weekday::Monday),
        Some('1') => Ok(Weekday::Tuesday),
        Some('2') => Ok(Weekday::Wednesday),
        Some('3') => Ok(Weekday::Thursday),
        Some('4') => Ok(Weekday::Friday),
        Some('5') => Ok(Weekday::Saturday),
        Some('6') => Ok(Weekday::Sunday),
        _ => Err(()),
    }
}
