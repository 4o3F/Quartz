use super::*;

pub(super) fn utc_day_context(date_str: &str) -> DayTimeContext {
    let date: wire::topic::LocalDate = date_str.parse().expect("date");
    let start = date
        .at(0, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .expect("day start")
        .timestamp()
        .as_millisecond();
    let end = date
        .tomorrow()
        .expect("tomorrow")
        .at(0, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .expect("day end")
        .timestamp()
        .as_millisecond();
    DayTimeContext {
        date,
        bounds: UtcRange { start, end },
        zone: jiff::tz::TimeZone::UTC,
    }
}

pub(super) fn zone_day_context(date_str: &str, tz_name: &str) -> DayTimeContext {
    let date: wire::topic::LocalDate = date_str.parse().expect("date");
    let zone = jiff::tz::TimeZone::get(tz_name).expect("IANA time zone");
    let start = date
        .at(0, 0, 0, 0)
        .to_zoned_datetime(zone.clone())
        .expect("start")
        .timestamp()
        .as_millisecond();
    let end = date
        .tomorrow()
        .expect("tomorrow")
        .at(0, 0, 0, 0)
        .to_zoned_datetime(zone.clone())
        .expect("end")
        .timestamp()
        .as_millisecond();
    DayTimeContext {
        date,
        bounds: UtcRange { start, end },
        zone,
    }
}
