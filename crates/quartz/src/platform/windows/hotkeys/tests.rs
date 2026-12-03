use super::*;
use quartz_domain::selfreg::common;
use quartz_domain::selfreg::{ctdp, signal::UtcMillis};
use quartz_protocol::settings::{HotkeyBindings, SelfregEnabled};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Register(i32, HotkeyBinding),
    Unregister(i32),
}
struct Port {
    calls: Rc<RefCell<Vec<Call>>>,
    conflict: Option<u8>,
}
impl RegistrationPort for Port {
    fn register(&mut self, id: i32, binding: HotkeyBinding) -> Result<(), u32> {
        self.calls.borrow_mut().push(Call::Register(id, binding));
        if self.conflict == Some(binding.key) {
            Err(1409)
        } else {
            Ok(())
        }
    }
    fn unregister(&mut self, id: i32) {
        self.calls.borrow_mut().push(Call::Unregister(id));
    }
}
fn object() -> ProtocolObjectId {
    "10000000-0000-0000-0000-000000000001"
        .parse()
        .expect("chain")
}
fn uuid(n: u64) -> RequestId {
    format!("20000000-0000-0000-0000-{n:012x}")
        .parse()
        .expect("request")
}
fn snapshot() -> Snapshot {
    let definition: ctdp::ChainDefinition = serde_json::from_value(serde_json::json!({
        "version": 1,
        "id": object(),
        "name": "Desk",
        "marker": "Seat",
        "task": { "kind": "open" },
        "observability": "on_computer"
    }))
    .expect("definition");
    let context = common::Context {
        at: UtcMillis::new(0),
        logical_day: common::LogicalDay {
            date: "1970-01-01".parse().expect("logical date"),
            start: UtcMillis::new(0),
            end: UtcMillis::new(86400000),
        },
    };
    let mut snapshot = Snapshot::default();
    for event in ctdp::decide(
        &snapshot.ctdp,
        &ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid(100),
            action: ctdp::UserAction::CreateChain(definition),
        }),
        &context,
    )
    .expect("create")
    {
        snapshot.ctdp = ctdp::apply(&snapshot.ctdp, &event).expect("apply");
    }
    snapshot
}
fn settings() -> SelfregSettings {
    SelfregSettings {
        enabled: SelfregEnabled::Enabled,
        hotkey_chain: Some(object()),
        ..Default::default()
    }
}
#[derive(Default)]
struct SinkPort {
    requests: RefCell<Vec<HotkeyRequest>>,
    hints: Cell<usize>,
    attempts: Cell<usize>,
    busy: Cell<bool>,
}
impl Sink for SinkPort {
    fn request(&self, request: HotkeyRequest) -> Result<(), SelfregAdmissionError> {
        self.attempts.set(self.attempts.get() + 1);
        if self.busy.get() {
            Err(SelfregAdmissionError::Busy)
        } else {
            self.requests.borrow_mut().push(request);
            Ok(())
        }
    }
    fn missing_chain(&self) -> Result<(), SelfregAdmissionError> {
        self.hints.set(self.hints.get() + 1);
        Ok(())
    }
}
fn message(action: HotkeyAction) -> Message {
    let binding = HotkeyBindings::default().binding(action).expect("default");
    Message::from_raw(
        id(action) as usize,
        isize::from(binding.modifiers) | (isize::from(binding.key) << 16),
    )
    .expect("message")
}
#[test]
fn disabled_registers_nothing_enable_disable_and_drop_release_every_registration() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let snapshot = snapshot();
    {
        let mut keys = Hotkeys::new(Port {
            calls: calls.clone(),
            conflict: None,
        });
        assert!(
            keys.sync(
                &SelfregSettings {
                    enabled: SelfregEnabled::Disabled,
                    ..Default::default()
                },
                None
            )
            .is_empty()
        );
        assert!(calls.borrow().is_empty());
        assert_eq!(keys.sync(&settings(), Some(&snapshot)).len(), 4);
        assert_eq!(calls.borrow().len(), 4);
        keys.sync(&settings(), Some(&snapshot));
        assert_eq!(calls.borrow().len(), 4);
        keys.sync(
            &SelfregSettings {
                enabled: SelfregEnabled::Disabled,
                ..Default::default()
            },
            None,
        );
        assert_eq!(
            calls
                .borrow()
                .iter()
                .filter(|c| matches!(c, Call::Unregister(_)))
                .count(),
            4
        );
        keys.sync(&settings(), Some(&snapshot));
    }
    assert_eq!(
        calls
            .borrow()
            .iter()
            .filter(|c| matches!(c, Call::Unregister(_)))
            .count(),
        8
    );
}
#[test]
fn conflict_is_recorded_other_keys_work_and_rebinding_retries_only_the_changed_key() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut keys = Hotkeys::new(Port {
        calls: calls.clone(),
        conflict: Some(b'S'),
    });
    let snapshot = snapshot();
    let mut settings = settings();
    let status = keys.sync(&settings, Some(&snapshot));
    assert_eq!(
        status
            .iter()
            .filter(|s| s.result == HotkeyRegistrationResult::Registered)
            .count(),
        3
    );
    assert!(status.iter().any(|s| s.action == HotkeyAction::Start
        && s.result == HotkeyRegistrationResult::Failed { code: 1409 }));
    let sink = SinkPort::default();
    keys.dispatch(message(HotkeyAction::Start), uuid(1), &sink)
        .expect("failed binding ignored");
    assert!(sink.requests.borrow().is_empty());
    settings.hotkeys.start = Some(HotkeyBinding {
        modifiers: 7,
        key: b'T',
    });
    keys.sync(&settings, Some(&snapshot));
    assert_eq!(calls.borrow().len(), 5);
    settings.hotkeys.start = None;
    keys.sync(&settings, Some(&snapshot));
    assert_eq!(
        calls.borrow().last(),
        Some(&Call::Unregister(id(HotkeyAction::Start)))
    );
    assert_eq!(keys.sync(&settings, Some(&snapshot)).len(), 3);
}
#[test]
fn swapping_bindings_releases_both_old_chords_before_registering() {
    struct ExclusivePort(BTreeMap<i32, HotkeyBinding>);
    impl RegistrationPort for ExclusivePort {
        fn register(&mut self, id: i32, binding: HotkeyBinding) -> Result<(), u32> {
            if self.0.values().any(|current| *current == binding) {
                return Err(1409);
            }
            self.0.insert(id, binding);
            Ok(())
        }
        fn unregister(&mut self, id: i32) {
            self.0.remove(&id);
        }
    }
    let mut keys = Hotkeys::new(ExclusivePort(BTreeMap::new()));
    let snapshot = snapshot();
    let mut settings = settings();
    keys.sync(&settings, Some(&snapshot));
    std::mem::swap(&mut settings.hotkeys.reserve, &mut settings.hotkeys.start);
    let status = keys.sync(&settings, Some(&snapshot));
    assert_eq!(status.len(), 4);
    assert!(
        status
            .iter()
            .all(|item| item.result == HotkeyRegistrationResult::Registered)
    );
}
#[test]
fn messages_dispatch_each_press_to_the_selected_chain_and_busy_returns_immediately() {
    let mut keys = Hotkeys::new(Port {
        calls: Rc::default(),
        conflict: None,
    });
    let snapshot = snapshot();
    keys.sync(&settings(), Some(&snapshot));
    let sink = SinkPort::default();
    for n in [1, 2] {
        keys.dispatch(message(HotkeyAction::Start), uuid(n), &sink)
            .expect("press");
    }
    let requests = sink.requests.borrow();
    assert_eq!(requests.len(), 2);
    assert_ne!(requests[0].uuid, requests[1].uuid);
    assert_eq!(requests[0].chain, object());
    drop(requests);
    sink.busy.set(true);
    for n in [3, 4] {
        assert!(matches!(
            keys.dispatch(message(HotkeyAction::Start), uuid(n), &sink),
            Err(SelfregAdmissionError::Busy)
        ));
    }
    assert_eq!(sink.attempts.get(), 4);
    let mut stale = message(HotkeyAction::Start);
    stale.binding.key = b'X';
    keys.dispatch(stale, uuid(5), &sink)
        .expect("stale message ignored");
    assert_eq!(sink.attempts.get(), 4);
}
#[test]
fn unset_or_archived_chain_produces_only_a_hint() {
    let mut keys = Hotkeys::new(Port {
        calls: Rc::default(),
        conflict: None,
    });
    let mut snapshot = snapshot();
    let sink = SinkPort::default();
    let mut settings = settings();
    settings.hotkey_chain = None;
    keys.sync(&settings, Some(&snapshot));
    keys.dispatch(message(HotkeyAction::Start), uuid(1), &sink)
        .expect("hint");
    settings.hotkey_chain = Some(object());
    let id = ObjectId::from(object().0);
    let context = common::Context {
        at: UtcMillis::new(1),
        logical_day: common::LogicalDay {
            date: "1970-01-01".parse().expect("logical date"),
            start: UtcMillis::new(0),
            end: UtcMillis::new(86400000),
        },
    };
    for event in ctdp::decide(
        &snapshot.ctdp,
        &ctdp::Command::User(ctdp::UserCommand {
            request_uuid: uuid(200),
            action: ctdp::UserAction::ArchiveChain(id),
        }),
        &context,
    )
    .expect("archive")
    {
        snapshot.ctdp = ctdp::apply(&snapshot.ctdp, &event).expect("apply");
    }
    keys.sync(&settings, Some(&snapshot));
    keys.dispatch(message(HotkeyAction::Report), uuid(2), &sink)
        .expect("hint");
    assert_eq!(sink.hints.get(), 2);
    assert!(sink.requests.borrow().is_empty());
}
#[test]
fn constructed_messages_validate_identity_and_registration_always_uses_no_repeat() {
    let binding = HotkeyBindings::default().start.expect("start");
    assert_eq!(native_modifiers(binding).0, 7 | MOD_NOREPEAT.0);
    assert!(Message::from_raw(0, 0).is_none());
    assert!(Message::from_raw(id(HotkeyAction::Start) as usize, 7).is_none());
    assert_eq!(message(HotkeyAction::Start).action, HotkeyAction::Start);
    assert_eq!(
        Message::from_raw(
            id(HotkeyAction::Start) as usize,
            (7 | MOD_NOREPEAT.0) as isize | ((b'S' as isize) << 16)
        ),
        Some(message(HotkeyAction::Start))
    );
}
