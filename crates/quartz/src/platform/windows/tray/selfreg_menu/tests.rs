use super::*;
use quartz_core::presentation::indicator;
use quartz_core::{
    selfreg::{Snapshot, tray::TrayRequest},
    test_support::SelfregCommand,
};
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::signal::{RequestId, SignalSource, UtcMillis};
use std::sync::Arc;

fn object(n: u64) -> ObjectId {
    format!("00000000-0000-0000-0000-{n:012x}")
        .parse()
        .expect("object")
}
fn request(n: u64) -> RequestId {
    format!("10000000-0000-0000-0000-{n:012x}")
        .parse()
        .expect("request")
}
fn context(at: i64) -> common::Context {
    common::Context {
        at: UtcMillis::new(at),
        logical_day: common::LogicalDay {
            date: "1970-01-01".parse().expect("logical date"),
            start: UtcMillis::new(0),
            end: UtcMillis::new(86400000),
        },
    }
}
#[derive(Default)]
struct Fixture {
    snapshot: Snapshot,
    uuid: u64,
    events: Vec<ctdp::Event>,
}
impl Fixture {
    fn execute(&mut self, command: ctdp::Command, now: i64) {
        for event in ctdp::decide(&self.snapshot.ctdp, &command, &context(now)).expect("decide") {
            self.snapshot.ctdp = ctdp::apply(&self.snapshot.ctdp, &event).expect("apply");
            self.snapshot.last_event_id += 1;
            self.events.push(event);
        }
    }
    fn user(&mut self, action: ctdp::UserAction, now: i64) {
        self.uuid += 1;
        self.execute(
            ctdp::Command::User(ctdp::UserCommand {
                request_uuid: request(self.uuid),
                action,
            }),
            now,
        );
    }
    fn chain(&mut self, n: u64, task: ctdp::TaskSpec) {
        self.user(
            ctdp::UserAction::CreateChain(ctdp::ChainDefinition {
                version: 1,
                id: object(n),
                name: format!("Chain {n}"),
                marker: "Seat".into(),
                task,
                observability: ctdp::Observability::OnComputer,
                default_unit_type: None,
                hierarchy: None,
                monitor: Default::default(),
            }),
            0,
        );
    }
    fn publication(&self) -> SelfregPublication {
        let pending_count = self
            .snapshot
            .ctdp
            .chains()
            .keys()
            .chain(self.snapshot.ctdp.reservations().keys())
            .map(|id| self.snapshot.ctdp.pending(id).expect("pending").len())
            .sum();
        SelfregPublication {
            reset_notices: Vec::new(),
            toast_observations: Default::default(),
            review: None,
            settings: quartz_schema::settings::SelfregSettings {
                enabled: SelfregEnabled::Enabled,
                ..Default::default()
            },
            version: self.snapshot.last_event_id,
            snapshot: Some(Arc::new(self.snapshot.clone())),
            pending_count,
            intent: quartz_core::selfreg::SelfregIntent::Snapshot,
        }
    }
    fn model(&self, now: i64) -> Model {
        Model::build(Some(&self.publication()), now, Language::English)
    }
    fn tray(&mut self, action: Action, now: i64) {
        let commands = commands(&self.model(now));
        let target = commands
            .into_iter()
            .find_map(|command| match command {
                Command::Write(target) if target.action == action => Some(target),
                _ => None,
            })
            .expect("available action");
        self.uuid += 1;
        let prepared = TrayRequest {
            target,
            uuid: request(self.uuid),
        }
        .prepare(&self.snapshot, &context(now))
        .expect("prepare");
        let SelfregCommand::Ctdp(command) = prepared.command else {
            panic!("ctdp command");
        };
        let before = self.events.len();
        self.execute(command, now);
        assert!(
            self.events[before..]
                .iter()
                .all(|e| e.metadata().source == SignalSource::Tray)
        );
    }
}
fn commands(model: &Model) -> Vec<Command> {
    fn collect(entries: &[Entry], result: &mut Vec<Command>) {
        for entry in entries {
            match entry {
                Entry::Item { command, .. } => result.push(command.clone()),
                Entry::Submenu { entries, .. } => collect(entries, result),
                Entry::Label(_) => {}
            }
        }
    }
    let mut result = Vec::new();
    collect(&model.entries, &mut result);
    result
}

#[test]
fn disabled_is_empty_and_pending_review_is_the_first_row() {
    let mut fixture = Fixture::default();
    fixture.chain(1, ctdp::TaskSpec::Open);
    let mut disabled = fixture.publication();
    disabled.settings.enabled = SelfregEnabled::Disabled;
    assert!(
        Model::build(Some(&disabled), 0, Language::English)
            .entries
            .is_empty()
    );
    assert_eq!(indicator(Some(&disabled)), SelfregIndicator::None);
    fixture.tray(Action::Start, 0);
    fixture.tray(Action::Report, 1000);
    let model = fixture.model(1000);
    let Entry::Item {
        label,
        command: Command::Review(target),
        ..
    } = &model.entries[0]
    else {
        panic!("pending first");
    };
    assert!(label.starts_with("Records to review: 1"));
    assert_eq!(target.chain, object(1));
    assert_eq!(target.version, fixture.snapshot.last_event_id);
    assert_eq!(
        indicator(Some(&fixture.publication())).badge(),
        quartz_core::presentation::SelfregBadge::Review
    );
}

#[test]
fn multiple_chains_keep_only_the_hotkey_chain_inline_and_check_its_submenu() {
    let mut fixture = Fixture::default();
    for n in 1..=4 {
        fixture.chain(n, ctdp::TaskSpec::Open);
    }
    let mut publication = fixture.publication();
    publication.settings.hotkey_chain = Some(ProtocolObjectId(object(3).into()));
    let model = Model::build(Some(&publication), 0, Language::English);
    assert!(matches!(&model.entries[0], Entry::Label(label) if label.starts_with("Chain 3")));
    let Entry::Submenu { label, entries, .. } = model.entries.last().expect("more") else {
        panic!("more submenu");
    };
    assert_eq!(label, "Self-control");
    assert_eq!(entries.len(), 5);
    assert_eq!(
        entries
            .iter()
            .filter(|entry| matches!(entry, Entry::Submenu { checked: true, .. }))
            .count(),
        1
    );
    assert!(
        matches!(&entries[2], Entry::Submenu { checked: true, label, .. } if label == "Chain: Chain 3")
    );
    let Entry::Submenu {
        entries: switches, ..
    } = &entries[4]
    else {
        panic!("chain switch submenu");
    };
    assert_eq!(switches.len(), 4);
    for (index, entry) in switches.iter().enumerate() {
        assert!(
            matches!(entry, Entry::Item { command: Command::SwitchChain(id), checked, .. }
            if id.to_string() == object(index as u64 + 1).as_str() && *checked == (index == 2))
        );
    }
    assert_eq!(commands(&model).len(), 9);
    publication.settings.hotkey_chain = None;
    let unset = Model::build(Some(&publication), 0, Language::English);
    let Entry::Submenu { entries, .. } = unset.entries.last().expect("selfreg") else {
        panic!("selfreg");
    };
    assert!(
        entries
            .iter()
            .all(|entry| !matches!(entry, Entry::Submenu { checked: true, .. }))
    );
}

#[test]
fn reservation_stages_and_open_completion_map_to_tray_sourced_commands() {
    let mut fixture = Fixture::default();
    fixture.chain(1, ctdp::TaskSpec::Open);
    fixture.user(
        ctdp::UserAction::CreateReservation(ctdp::ReservationDefinition::two_stage(
            object(2),
            object(1),
        )),
        0,
    );
    fixture.tray(Action::Reserve { count: None }, 0);
    assert_eq!(
        indicator(Some(&fixture.publication())),
        SelfregIndicator::Reserved {
            deadline: Some(870000)
        }
    );
    assert!(
        matches!(&fixture.model(1000).entries[0], Entry::Label(label) if label.contains("Reservation stage 1/2"))
    );
    fixture.tray(Action::Immediate, 1000);
    assert_eq!(
        indicator(Some(&fixture.publication())),
        SelfregIndicator::Reserved { deadline: None }
    );
    fixture.tray(Action::Start, 2000);
    assert_eq!(
        indicator(Some(&fixture.publication())).badge(),
        quartz_core::presentation::SelfregBadge::Focus
    );
    fixture.tray(Action::Complete, 3000);
    assert_eq!(fixture.snapshot.ctdp.nodes(&object(1)).expect("nodes"), 1);
    assert_eq!(
        fixture
            .snapshot
            .ctdp
            .nodes(&object(2))
            .expect("reservation nodes"),
        1
    );
    assert_eq!(
        ctdp::replay(&fixture.events).expect("replay"),
        fixture.snapshot.ctdp
    );
    assert_eq!(
        indicator(Some(&fixture.publication())),
        SelfregIndicator::None
    );
}

#[test]
fn commands_have_distinct_ids_and_old_menu_targets_keep_their_expected_version() {
    let mut fixture = Fixture::default();
    fixture.chain(1, ctdp::TaskSpec::Open);
    let menu = commands(&fixture.model(0));
    assert!(Model::selected(&menu, 1).is_none());
    assert!(Model::selected(&menu, FIRST_COMMAND + menu.len()).is_none());
    assert_eq!(Model::selected(&menu, FIRST_COMMAND), Some(menu[0].clone()));
    let Command::Write(old_target) = menu[0].clone() else {
        panic!("start target");
    };
    fixture.tray(Action::Start, 0);
    let prepared = TrayRequest {
        target: old_target,
        uuid: request(99),
    }
    .prepare(&fixture.snapshot, &context(1))
    .expect("prepare without changing expected version");
    assert!(prepared.expected_version < fixture.snapshot.last_event_id);
}

#[test]
fn fixed_completion_waits_for_deadline_and_archived_chains_are_omitted() {
    let mut fixture = Fixture::default();
    fixture.chain(
        1,
        ctdp::TaskSpec::Fixed {
            duration: std::time::Duration::from_secs(60),
        },
    );
    fixture.tray(Action::Start, 0);
    let complete = |model: &Model| {
        commands(model).iter().any(|c| {
            matches!(
                c,
                Command::Write(Target {
                    action: Action::Complete,
                    ..
                })
            )
        })
    };
    assert!(!complete(&fixture.model(59999)));
    assert!(complete(&fixture.model(60000)));
    fixture.tray(Action::Complete, 60000);
    fixture.user(ctdp::UserAction::ArchiveChain(object(1)), 60000);
    assert!(
        matches!(&fixture.model(60000).entries[0], Entry::Label(label) if label == "No focus chains")
    );
}

#[test]
fn parameterized_reservation_explicitly_selects_one_unit() {
    let mut fixture = Fixture::default();
    fixture.chain(1, ctdp::TaskSpec::Open);
    let mut reservation = ctdp::ReservationDefinition::new(object(2), object(1));
    reservation.per_count = Some(std::time::Duration::from_secs(300));
    fixture.user(ctdp::UserAction::CreateReservation(reservation), 0);
    fixture.tray(
        Action::Reserve {
            count: Some(NonZeroU32::MIN),
        },
        0,
    );
    fixture.tray(Action::Start, 1);
    let ctdp::ChainPhase::Running(task) = &fixture.snapshot.ctdp.chains()[&object(1)].phase else {
        panic!("running");
    };
    assert_eq!(task.deadline, Some(UtcMillis::new(300001)));
}

#[test]
fn abandon_is_hidden_without_a_session_and_preserves_tray_source() {
    let mut fixture = Fixture::default();
    fixture.chain(1, ctdp::TaskSpec::Open);
    let has_abandon = |model: &Model| {
        commands(model).iter().any(|command| {
            matches!(
                command,
                Command::Write(Target {
                    action: Action::Abandon,
                    ..
                })
            )
        })
    };
    assert!(!has_abandon(&fixture.model(0)));
    fixture.tray(Action::Start, 0);
    assert!(has_abandon(&fixture.model(0)));
    fixture.tray(Action::Abandon, 1);
    assert!(matches!(
        fixture.events.last(),
        Some(ctdp::Event::SessionAbandoned { .. })
    ));
    assert_eq!(
        fixture
            .snapshot
            .ctdp
            .pending(&object(1))
            .expect("pending")
            .len(),
        1
    );
    assert!(has_abandon(&fixture.model(1)));
    assert_eq!(
        ctdp::replay(&fixture.events).expect("replay"),
        fixture.snapshot.ctdp
    );
}
