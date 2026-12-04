use super::*;
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::signal::{Evidence, Signal, SignalKind, SignalSource, UtcMillis};
use quartz_protocol::settings::SelfregSettings;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
struct MemoryRegistry {
    writes: usize,
    values: BTreeMap<(String, String), String>,
}
impl Registry for MemoryRegistry {
    fn read(&mut self, path: &str, name: &str) -> Result<Option<String>> {
        Ok(self.values.get(&(path.into(), name.into())).cloned())
    }
    fn write(&mut self, path: &str, name: &str, value: &str) -> Result<()> {
        self.writes += 1;
        self.values.insert((path.into(), name.into()), value.into());
        Ok(())
    }
}
#[derive(Default)]
struct MemoryNotifier {
    xml: Vec<String>,
    suppressed: bool,
    fail: bool,
}
impl Notifier for MemoryNotifier {
    fn show(&mut self, xml: &str) -> Result<Delivery> {
        if self.fail {
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                0x80004005u32 as i32,
            )));
        }
        self.xml.push(xml.into());
        Ok(if self.suppressed {
            Delivery::Suppressed
        } else {
            Delivery::Sent
        })
    }
}
fn publication() -> SelfregPublication {
    let object: ObjectId = "20000000-0000-0000-0000-000000000001"
        .parse()
        .expect("chain");
    let definition: ctdp::ChainDefinition = serde_json::from_value(serde_json::json!({
        "version": 1, "id": object, "name": "private chain name",
        "marker": "private marker", "task": {"kind":"open"}, "observability":"on_computer"
    }))
    .expect("definition");
    let mut context = common::Context {
        at: UtcMillis::new(0),
        logical_day: common::LogicalDay {
            date: "1970-01-01".parse().expect("logical date"),
            start: UtcMillis::new(0),
            end: UtcMillis::new(86400000),
        },
    };
    let uuid = |n| {
        format!("10000000-0000-0000-0000-{n:012x}")
            .parse::<RequestId>()
            .expect("uuid")
    };
    let mut snapshot = quartz_core::core::app::selfreg::Snapshot::default();
    for (at, command) in [
        (
            0,
            ctdp::Command::User(ctdp::UserCommand {
                request_uuid: uuid(1),
                action: ctdp::UserAction::CreateChain(definition),
            }),
        ),
        (
            1000,
            ctdp::Command::User(ctdp::UserCommand {
                request_uuid: uuid(2),
                action: ctdp::UserAction::Start {
                    object: object.clone(),
                    goal: Some("private title and goal".into()),
                    unit_type: None,
                },
            }),
        ),
        (
            16000,
            ctdp::Command::Signal(Signal {
                source: SignalSource::User,
                kind: SignalKind::ReportSuspected,
                object: Some(object),
                at: UtcMillis::new(16000),
                request_uuid: uuid(3),
                evidence: Evidence::None,
            }),
        ),
    ] {
        context.at = UtcMillis::new(at);
        for event in ctdp::decide(&snapshot.ctdp, &command, &context).expect("decide") {
            snapshot.ctdp = ctdp::apply(&snapshot.ctdp, &event).expect("apply");
            snapshot.last_event_id += 1;
        }
    }
    SelfregPublication {
        reset_notices: Vec::new(),
        toast_observations: Default::default(),
        review: None,
        settings: SelfregSettings {
            enabled: SelfregEnabled::Enabled,
            ..Default::default()
        },
        version: snapshot.last_event_id,
        snapshot: Some(Arc::new(snapshot)),
        pending_count: 1,
        intent: SelfregIntent::Notify,
    }
}

#[test]
fn disabled_performs_no_registration_or_delivery_and_enabled_notifications_are_deduplicated() {
    let mut port = Toasts::new(MemoryRegistry::default(), MemoryNotifier::default());
    let mut publication = publication();
    publication.settings.enabled = SelfregEnabled::Disabled;
    port.publish(
        &publication,
        Language::English,
        Path::new("C:/Quartz/quartz.exe"),
    )
    .expect("disabled");
    assert_eq!(port.registry.writes, 0);
    assert!(port.notifier.xml.is_empty());
    publication.settings.enabled = SelfregEnabled::Enabled;
    for _ in 0..2 {
        port.publish(
            &publication,
            Language::English,
            Path::new("C:/Quartz/quartz.exe"),
        )
        .expect("enabled");
    }
    assert_eq!(port.registry.writes, 4);
    assert_eq!(port.notifier.xml.len(), 1);
    let xml = &port.notifier.xml[0];
    assert!(xml.contains("private chain name"));
    assert!(!xml.contains("private title and goal") && !xml.contains("private marker"));
    assert!(xml.contains("15 sec"));
    assert_eq!(publication.pending_count, 1);
}

#[test]
fn suppressed_or_failed_delivery_keeps_pending_records_and_failed_delivery_can_retry() {
    let mut port = Toasts::new(
        MemoryRegistry::default(),
        MemoryNotifier {
            suppressed: true,
            ..Default::default()
        },
    );
    let publication = publication();
    port.publish(
        &publication,
        Language::English,
        Path::new("C:/Quartz/quartz.exe"),
    )
    .expect("suppressed");
    assert_eq!(publication.pending_count, 1);
    assert!(
        !port
            .notifications
            .plan(&publication)
            .iter()
            .any(|effect| matches!(
                effect,
                quartz_core::core::app::coordinator::notifications::Notification::Violation { .. }
            ))
    );
    port.notifications
        .completed(quartz_core::core::app::coordinator::notifications::Notification::Clear);
    port.notifier.fail = true;
    assert!(
        port.publish(
            &publication,
            Language::English,
            Path::new("C:/Quartz/quartz.exe")
        )
        .is_err()
    );
    assert!(
        port.notifications
            .plan(&publication)
            .iter()
            .any(|effect| matches!(
                effect,
                quartz_core::core::app::coordinator::notifications::Notification::Violation { .. }
            ))
    );
    port.notifier.fail = false;
    port.publish(
        &publication,
        Language::English,
        Path::new("C:/Quartz/quartz.exe"),
    )
    .expect("retry");
    assert!(
        !port
            .notifications
            .plan(&publication)
            .iter()
            .any(|effect| matches!(
                effect,
                quartz_core::core::app::coordinator::notifications::Notification::Violation { .. }
            ))
    );
    assert_eq!(publication.pending_count, 1);
}

#[test]
fn silent_reset_notices_are_deduplicated_and_disabled_delivery_has_no_effects() {
    let mut port = Toasts::new(MemoryRegistry::default(), MemoryNotifier::default());
    let mut publication = publication();
    publication.intent = SelfregIntent::Snapshot;
    publication
        .reset_notices
        .push(quartz_core::core::app::selfreg::toast::ResetNotice {
            object: "20000000-0000-0000-0000-000000000001"
                .parse()
                .expect("chain"),
            name: "深度工作".into(),
            generation: 4,
        });
    publication.settings.enabled = SelfregEnabled::Disabled;
    port.publish(
        &publication,
        Language::SimplifiedChinese,
        Path::new("C:/Quartz/quartz.exe"),
    )
    .expect("disabled");
    assert!(port.notifier.xml.is_empty());
    assert_eq!(port.registry.writes, 0);
    publication.settings.enabled = SelfregEnabled::Enabled;
    port.notifier.fail = true;
    assert!(
        port.publish(
            &publication,
            Language::SimplifiedChinese,
            Path::new("C:/Quartz/quartz.exe")
        )
        .is_err()
    );
    assert!(
        port.notifications
            .plan(&publication)
            .iter()
            .any(|effect| matches!(
                effect,
                quartz_core::core::app::coordinator::notifications::Notification::Reset(_)
            ))
    );
    port.notifier.fail = false;
    for _ in 0..2 {
        port.publish(
            &publication,
            Language::SimplifiedChinese,
            Path::new("C:/Quartz/quartz.exe"),
        )
        .expect("deliver");
    }
    assert_eq!(port.notifier.xml.len(), 1);
    assert!(port.notifier.xml[0].contains("下次从 #1 开始，第 4 代。"));
    assert!(port.notifier.xml[0].contains("<audio silent=\"true\"/>"));
    publication.reset_notices[0].generation = 5;
    port.publish(
        &publication,
        Language::English,
        Path::new("C:/Quartz/quartz.exe"),
    )
    .expect("next generation");
    assert_eq!(port.notifier.xml.len(), 2);
}
