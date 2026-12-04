use quartz_domain::{categories, facts};
use quartz_protocol::query;

#[test]
fn persisted_ids_pass_between_domain_and_protocol_without_conversion() {
    let application = facts::ApplicationId(i64::MAX);
    let clock = facts::ClockSegmentId(i64::MIN);
    let category = categories::CategoryId(7);
    let uuid = categories::CategoryUuid("stored-category".into());

    let wire_application: query::ApplicationId = application;
    let wire_clock: query::ClockSegmentId = clock;
    let wire_category: query::CategoryId = category;
    let wire_uuid: query::CategoryUuid = uuid.clone();

    assert_eq!(wire_application, application);
    assert_eq!(wire_clock, clock);
    assert_eq!(wire_category, category);
    assert_eq!(wire_uuid, uuid);
}
