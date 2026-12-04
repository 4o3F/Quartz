use crate::persistence::data::purge_expired_titles_in_zone;
use crate::persistence::test_support::CaptureFixture as Fixture;
use jiff::tz::TimeZone;
use quartz_data::store::PurgeTitlesSummary;
use quartz_protocol::settings::TitleRetention;

#[test]
fn title_retention_forever_is_a_noop_and_configured_days_purges_expired_titles() {
    use quartz_data::store::{
        ReadOnlyStore,
        capture::test_support::{at, foreground},
    };
    use quartz_domain::capture::{CaptureEvent, limits::UTC_DAY_MS};
    use quartz_protocol::facts::{FactFields, FactTitleStatus};

    let day_ms = u64::try_from(UTC_DAY_MS).expect("day ms");
    let mut fixture = Fixture::new(at(0));
    fixture.ready(at(0));
    fixture.persist(at(10_000), foreground(1, "old window title"));
    fixture.persist(at(60_000), CaptureEvent::Shutdown);

    let now = at(100 * day_ms).utc;
    let forever = purge_expired_titles_in_zone(
        &mut fixture.store,
        TitleRetention::Forever,
        now,
        TimeZone::UTC,
    )
    .expect("forever purge");
    assert_eq!(forever, PurgeTitlesSummary::default());

    let db_path = fixture._directory.path().join("quartz.db");
    let mut reader = ReadOnlyStore::open(&db_path).expect("reader");
    assert_eq!(reader.row_counts().expect("counts").titles, 2);

    let purged = purge_expired_titles_in_zone(
        &mut fixture.store,
        TitleRetention::Days30,
        now,
        TimeZone::UTC,
    )
    .expect("30d purge");
    assert_eq!(purged.intervals_purged, 2);
    assert_eq!(purged.titles_deleted, 2);

    let facts = reader.dump_range(0, 120_000).expect("dump purged");
    let foregrounds: Vec<_> = facts
        .iter()
        .filter_map(|fact| match fact.record().expect("record").fields {
            FactFields::Foreground { interval } => Some(interval),
            _ => None,
        })
        .collect();
    assert_eq!(foregrounds.len(), 2);
    for interval in foregrounds {
        assert_eq!(interval.title_status, FactTitleStatus::Purged);
        assert_eq!(interval.title, None);
    }
    assert_eq!(reader.row_counts().expect("counts after purge").titles, 0);
}
