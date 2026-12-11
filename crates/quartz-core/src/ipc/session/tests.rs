use super::*;
use quartz_schema::{
    status::{UiFirstFrameRequest, UiHiddenRequest},
    topic::Topic,
};
impl Action {
    fn reply(self) -> Response {
        let Self::Reply(response) = self else {
            panic!("expected reply action")
        };
        response
    }
}
fn request(id: u64, op: Op, body: serde_json::Value) -> Envelope {
    Envelope::Request(quartz_protocol::Request {
        id: RequestId(id),
        op,
        body,
    })
}
fn ready(role: ReadyRole) -> ConnectionSession {
    let allowed = match role {
        ReadyRole::Ui { .. } | ReadyRole::Cli | ReadyRole::External => AllowedRoles::Quartz,
        ReadyRole::Browser => AllowedRoles::Host,
        ReadyRole::Mcp => AllowedRoles::Mcp,
    };
    let mcp_privacy = matches!(role, ReadyRole::Mcp).then(McpPrivacy::default);
    let mcp_allow_write = matches!(role, ReadyRole::Mcp).then_some(false);
    ConnectionSession {
        state: State::Ready(role),
        allowed,
        mcp_privacy,
        mcp_allow_write,
    }
}
#[test]
fn settings_typed_fields_preserve_authorization_before_validation() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("settings-admission".into()));
    let status = publisher.subscribe();
    for selfreg in [
        serde_json::json!({}),
        serde_json::json!({"enabled":true}),
        serde_json::Value::Null,
        serde_json::json!(false),
        serde_json::json!("invalid"),
    ] {
        for role in [
            ReadyRole::Cli,
            ReadyRole::Browser,
            ReadyRole::External,
            ReadyRole::Mcp,
        ] {
            let body = serde_json::json!({"selfreg":selfreg,"autostart":null});
            assert_eq!(
                ready(role)
                    .receive(request(1, Op::SettingsSet, body), &status.borrow().status)
                    .reply()
                    .outcome,
                ResponseOutcome::Err {
                    error: ProtocolError::new(ErrorKind::Forbidden)
                }
            );
        }
    }
    for body in [
        serde_json::json!({"selfreg":null}),
        serde_json::json!({"selfreg":false}),
        serde_json::json!({"autostart":null}),
    ] {
        assert_eq!(
            ready(ReadyRole::Ui {
                state: UiState::Visible
            })
            .receive(request(1, Op::SettingsSet, body), &status.borrow().status)
            .reply()
            .outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::BadRequest)
            }
        );
    }
    assert!(matches!(
        ready(ReadyRole::Cli).receive(
            request(1, Op::SettingsSet, serde_json::json!({"autostart":true})),
            &status.borrow().status
        ),
        Action::Write {
            request: crate::persistence::dispatch::WriteRequest::SettingsSet(_),
            ..
        }
    ));
}

#[test]
fn settings_positional_shape_is_checked_before_authorization() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("settings-shape".into()));
    let status = publisher.subscribe();
    for role in [
        ReadyRole::Cli,
        ReadyRole::Ui {
            state: UiState::Visible,
        },
    ] {
        assert!(matches!(
            ready(role.clone()).receive(
                request(1, Op::SettingsSet, serde_json::json!([])),
                &status.borrow().status
            ),
            Action::Write { .. }
        ));
        for body in [
            serde_json::Value::Null,
            serde_json::json!(false),
            serde_json::json!([null, null, null, null, null, null, null, null, null, null]),
        ] {
            assert_eq!(
                ready(role.clone())
                    .receive(request(1, Op::SettingsSet, body), &status.borrow().status)
                    .reply()
                    .outcome,
                ResponseOutcome::Err {
                    error: ProtocolError::new(ErrorKind::BadRequest)
                }
            );
        }
    }
    let action = ready(ReadyRole::Ui {
        state: UiState::Visible,
    })
    .receive(
        request(
            1,
            Op::SettingsSet,
            serde_json::json!([{}, true, "90d", {}, {}, "en", "h24", "monday"]),
        ),
        &status.borrow().status,
    );
    let Action::Write {
        request: crate::persistence::dispatch::WriteRequest::SettingsSet(settings),
        ..
    } = action
    else {
        panic!("valid positional settings update");
    };
    assert_eq!(
        settings.first_day_of_week,
        Some(quartz_schema::settings::FirstDayOfWeekSetting::Monday)
    );
    assert_eq!(
        settings.title_retention,
        Some(quartz_schema::settings::TitleRetention::Days90)
    );
}

#[test]
fn positional_settings_body_enforces_selfreg_authorization() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("positional-settings".into()));
    let status = publisher.subscribe();
    for selfreg in [
        serde_json::json!({}),
        serde_json::json!({"enabled":true}),
        serde_json::Value::Null,
        serde_json::json!(false),
        serde_json::json!("invalid"),
    ] {
        let body = serde_json::json!([selfreg]);
        for role in [
            ReadyRole::Cli,
            ReadyRole::Browser,
            ReadyRole::External,
            ReadyRole::Mcp,
        ] {
            assert_eq!(
                ready(role)
                    .receive(
                        request(1, Op::SettingsSet, body.clone()),
                        &status.borrow().status
                    )
                    .reply()
                    .outcome,
                ResponseOutcome::Err {
                    error: ProtocolError::new(ErrorKind::Forbidden)
                }
            );
        }
    }
    assert!(matches!(
        ready(ReadyRole::Ui {
            state: UiState::Visible
        })
        .receive(
            request(1, Op::SettingsSet, serde_json::json!([{}])),
            &status.borrow().status
        ),
        Action::Write { .. }
    ));
    assert!(matches!(
        ready(ReadyRole::Cli).receive(
            request(1, Op::SettingsSet, serde_json::json!([])),
            &status.borrow().status
        ),
        Action::Write { .. }
    ));
}

#[test]
fn ui_open_typed_toast_preserves_body_contract_and_role_authorization() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("toast-admission".into()));
    let status = publisher.subscribe();
    let toast = "action=open_adjudicate&v=1&vid=10000000-0000-0000-0000-000000000001&cid=20000000-0000-0000-0000-000000000001&gen=2&ver=7";
    for role in [
        ReadyRole::Ui {
            state: UiState::Visible,
        },
        ReadyRole::Cli,
    ] {
        for body in [
            serde_json::json!({}),
            serde_json::json!({"extra":true}),
            serde_json::json!([]),
        ] {
            assert!(matches!(
                ready(role.clone()).receive(request(1, Op::UiOpen, body), &status.borrow().status),
                Action::Ui {
                    command: UiCommand::Open,
                    ..
                }
            ));
        }
        assert!(matches!(
            ready(role.clone()).receive(
                request(1, Op::UiOpen, serde_json::json!({"toast":toast})),
                &status.borrow().status
            ),
            Action::Selfreg { .. }
        ));
        for body in [
            serde_json::json!({"toast":null}),
            serde_json::json!({"toast":false}),
            serde_json::json!({"toast":"invalid"}),
            serde_json::json!({"toast":toast,"extra":true}),
        ] {
            assert_eq!(
                ready(role.clone())
                    .receive(request(1, Op::UiOpen, body), &status.borrow().status)
                    .reply()
                    .outcome,
                ResponseOutcome::Err {
                    error: ProtocolError::new(ErrorKind::BadRequest)
                }
            );
        }
    }
    for role in [ReadyRole::Browser, ReadyRole::External, ReadyRole::Mcp] {
        assert_eq!(
            ready(role)
                .receive(
                    request(1, Op::UiOpen, serde_json::json!({"toast":toast})),
                    &status.borrow().status
                )
                .reply()
                .outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::Forbidden)
            }
        );
    }
}

#[test]
fn typed_decoding_preserves_query_validation_and_empty_read_bodies() {
    assert!(matches!(
        test_support::action(Op::QueryDay, serde_json::json!({"local_date":"2025-01-02"})),
        Ok(Action::Query { .. })
    ));
    for body in [
        serde_json::json!({"local_date":"invalid"}),
        serde_json::json!({"local_date":"2025-01-02","extra":true}),
    ] {
        assert_eq!(
            test_support::action(Op::QueryDay, body)
                .expect_err("invalid query")
                .kind,
            ErrorKind::BadRequest
        );
    }
    for body in [serde_json::json!({}), serde_json::json!({"extra":true})] {
        assert!(matches!(
            test_support::action(Op::SettingsGet, body),
            Ok(Action::Read {
                request: quartz_data::query::read::ReadRequest::SettingsGet,
                ..
            })
        ));
    }
    assert_eq!(
        test_support::action(Op::SettingsGet, serde_json::Value::Null)
            .expect_err("invalid body")
            .kind,
        ErrorKind::BadRequest
    );
    let body = serde_json::json!({"logical_day":{"date":"2026-11-28","start_utc_ms":0,"end_utc_ms":86400000},"after":4,"policy_after":9});
    let super::super::selfreg::ReadRequest::Page(page) =
        test_support::selfreg_read(Op::SelfregPage, body.clone()).expect("page")
    else {
        panic!("page request")
    };
    assert_eq!(page.after, Some(quartz_schema::selfreg::SelfregEventId(4)));
    assert_eq!(
        page.policy_after,
        Some(quartz_schema::selfreg::SelfregEventId(9))
    );
    for pointer in ["", "/logical_day"] {
        let mut invalid = body.clone();
        invalid
            .pointer_mut(pointer)
            .expect("object")
            .as_object_mut()
            .expect("object")
            .insert("extra".into(), serde_json::json!(true));
        assert_eq!(
            test_support::selfreg_read(Op::SelfregPage, invalid)
                .expect_err("unknown field")
                .kind,
            ErrorKind::BadRequest
        );
    }
}

#[test]
fn dispatch_read_only_requests_use_query_actions() {
    let status =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("read-dispatch".into()));
    let status = status.subscribe();
    for (op, body) in [
        (Op::SettingsGet, serde_json::json!({})),
        (Op::CategoriesList, serde_json::json!({})),
        (Op::DataInfo, serde_json::json!({})),
        (
            Op::RulesTextValidate,
            serde_json::json!({"key":"user.test","base_version":0,"text":""}),
        ),
    ] {
        assert!(
            matches!(
                ready(ReadyRole::Ui {
                    state: UiState::Visible
                })
                .receive(
                    Envelope::Request(quartz_protocol::Request {
                        id: RequestId(2),
                        op,
                        body
                    }),
                    &status.borrow().status
                ),
                Action::Read { .. }
            ),
            "{op:?} must use read admission"
        );
    }
}
#[test]
fn typed_success_responses_preserve_wire_bytes() {
    use quartz_schema::{
        status::{AcceptedBody, UiOpenRequest},
        topic::{SubscribeResponse, Unsubscribe},
    };
    let accepted = r#"{"t":"res","id":42,"ok":true,"body":{"accepted":true}}"#;
    let subscribed = r#"{"t":"res","id":42,"ok":true,"body":{}}"#;
    for (response, expected) in [
        (
            Action::respond::<UiOpenRequest>(RequestId(42), AcceptedBody),
            accepted,
        ),
        (
            Action::respond::<UiFirstFrameRequest>(RequestId(42), AcceptedBody),
            accepted,
        ),
        (
            Action::respond::<UiHiddenRequest>(RequestId(42), AcceptedBody),
            accepted,
        ),
        (
            Action::respond::<Subscribe>(RequestId(42), SubscribeResponse {}),
            subscribed,
        ),
        (
            Action::respond::<Unsubscribe>(RequestId(42), SubscribeResponse {}),
            subscribed,
        ),
    ] {
        assert_eq!(
            serde_json::to_string(&Envelope::Response(response)).expect("response JSON"),
            expected
        );
    }
}

#[test]
fn unknown_operation_precedes_authorization_for_every_ready_role() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("unknown-op".into()));
    let receiver = publisher.subscribe();
    for role in [
        ReadyRole::Ui {
            state: UiState::Visible,
        },
        ReadyRole::Cli,
        ReadyRole::Browser,
        ReadyRole::External,
        ReadyRole::Mcp,
    ] {
        let mut session = ready(role);
        assert_eq!(
            session
                .receive_with_mcp(
                    request(42, Op::Unknown, serde_json::json!({})),
                    &receiver.borrow().status,
                    McpSettings {
                        enabled: true,
                        ..Default::default()
                    }
                )
                .reply()
                .outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::UnknownOp)
            }
        );
        assert!(!session.closing());
    }
}

#[test]
fn subscription_permissions_apply_to_every_topic_and_operation() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("topic-roles".into()));
    let receiver = publisher.subscribe();
    for role in [
        ReadyRole::Ui {
            state: UiState::Visible,
        },
        ReadyRole::Cli,
        ReadyRole::Browser,
        ReadyRole::External,
        ReadyRole::Mcp,
    ] {
        for topic in ["state", "selfreg", "control", "day:2026-12-03"] {
            for op in [Op::Subscribe, Op::Unsubscribe] {
                let action = ready(role.clone()).receive(
                    request(42, op, serde_json::json!({"topics":[topic]})),
                    &receiver.borrow().status,
                );
                if role.role() == Role::Ui {
                    assert!(
                        matches!(
                            action,
                            Action::Subscribe { .. } | Action::Unsubscribe { .. }
                        ),
                        "{op:?} {topic}"
                    );
                } else {
                    assert_eq!(
                        action.reply().outcome,
                        ResponseOutcome::Err {
                            error: ProtocolError::new(ErrorKind::Forbidden)
                        },
                        "{role:?} {op:?} {topic}"
                    );
                }
            }
        }
    }
}

#[test]
fn role_authorization_and_dispatch_routing() {
    let status = crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("roles".into()));
    let status = status.subscribe();
    let snapshot = &status.borrow().status;
    let ui_only = [
        (
            Op::RuleSetsEdit,
            serde_json::json!({"key":"user.a","base_version":0,"text":""}),
        ),
        (
            Op::RuleSetsSetEnabled,
            serde_json::json!({"key":"user.a","base_version":1,"enabled":false}),
        ),
        (
            Op::RuleSetsDelete,
            serde_json::json!({"key":"user.a","base_version":1}),
        ),
        (Op::CategoriesList, serde_json::json!({})),
        (
            Op::CategoriesArchive,
            serde_json::json!({"uuid":"00000000-0000-4000-8000-000000000123","archived":true}),
        ),
        (Op::AnnotationsCreate, serde_json::json!({"entities":[]})),
        (Op::AnnotationsUpdate, serde_json::json!({"entities":[]})),
        (Op::AnnotationsDelete, serde_json::json!({"uuids":[]})),
        (Op::TrackingPause, serde_json::json!({"until_utc_ms":100})),
        (Op::TrackingResume, serde_json::json!({})),
        (
            Op::TrackingKeepAlive,
            serde_json::json!({"until_utc_ms":100}),
        ),
        (Op::PrivacyModeSet, serde_json::json!({"enabled":false})),
        (
            Op::RulesPreview,
            serde_json::json!({"mutation":{"op":"rule_sets.edit","body":{"key":"user.a","base_version":0,"text":""}},"start_date":"2025-01-02","end_date":"2025-01-03"}),
        ),
        (Op::DataInfo, serde_json::json!({})),
        (Op::DataBackup, serde_json::json!({})),
        (Op::DataCompact, serde_json::json!({})),
        (
            Op::DataDeleteRange,
            serde_json::json!({"start_date":"2025-01-02","end_date":"2025-01-03"}),
        ),
        (Op::BrowserHostsStatus, serde_json::json!({})),
    ];
    for (op, body) in ui_only {
        assert_eq!(
            ready(ReadyRole::Cli)
                .receive(request(1, op, body.clone()), snapshot)
                .reply()
                .outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::Forbidden)
            },
            "{op:?} forbidden for CLI"
        );
        assert!(
            !matches!(
                ready(ReadyRole::Ui {
                    state: UiState::Visible
                })
                .receive(request(1, op, body), snapshot),
                Action::Reply(_)
            ),
            "{op:?} dispatches for UI"
        );
    }
    let shared = [
        (Op::RuleSetsTree, serde_json::json!({"kind":"privacy"})),
        (
            Op::RuleSetsGet,
            serde_json::json!({"key":"builtin.privacy","view":"effective"}),
        ),
        (
            Op::RulesTextExport,
            serde_json::json!({"key":"builtin.privacy"}),
        ),
        (
            Op::RulesTextValidate,
            serde_json::json!({"key":"user.a","base_version":0,"text":""}),
        ),
        (Op::SettingsGet, serde_json::json!({})),
        (
            Op::QueryAnnotations,
            serde_json::json!({"start_utc_ms":0,"end_utc_ms":1000}),
        ),
        (
            Op::QueryRange,
            serde_json::json!({"start_date":"2025-01-02","end_date":"2025-01-09","bucket":"week","dimensions":["category"]}),
        ),
        (
            Op::QueryUnclassified,
            serde_json::json!({"start_date":"2025-01-02","end_date":"2025-01-03","group_by":"app"}),
        ),
        (
            Op::QuerySegmentDetail,
            serde_json::json!({"start_utc_ms":0,"end_utc_ms":1000}),
        ),
        (
            Op::QueryEntityDetail,
            serde_json::json!({"entity":{"kind":"app","id":1},"local_date":"2026-11-21"}),
        ),
    ];
    for role in [
        ReadyRole::Ui {
            state: UiState::Visible,
        },
        ReadyRole::Cli,
    ] {
        for (op, body) in &shared {
            assert!(
                !matches!(
                    ready(role.clone()).receive(request(2, *op, body.clone()), snapshot),
                    Action::Reply(_)
                ),
                "{op:?} dispatches for {role:?}"
            );
        }
    }
    assert_eq!(
        ready(ReadyRole::Ui {
            state: UiState::Visible
        })
        .receive(
            request(
                3,
                Op::RuleSetsTree,
                serde_json::json!({"kind":"privacy","extra":true})
            ),
            snapshot
        )
        .reply()
        .outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::BadRequest)
        }
    );
}
#[test]
fn duplicate_hello_rejects_request_and_preserves_negotiated_role() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("duplicate-hello".into()));
    let receiver = publisher.subscribe();
    let mut session = ConnectionSession {
        state: State::Ready(ReadyRole::Cli),
        allowed: AllowedRoles::Quartz,
        mcp_privacy: None,
        mcp_allow_write: None,
    };
    let action = session.receive(request(2, Op::Hello, serde_json::json!({"proto":{"min":1,"max":1},"role":"ui","ui":{"state":"visible"},"client_version":"test"})), &receiver.borrow().status);
    assert_eq!(
        action.reply().outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::BadRequest)
        }
    );
    assert!(matches!(
        session.peer(ProcessId::new(1)),
        Some(ConnectionPeer::Cli)
    ));
    assert!(!session.closing());
}
#[test]
fn pure_session_requires_hello_and_authorizes_without_io() {
    let publisher = crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("session".into()));
    let receiver = publisher.subscribe();
    let status = receiver.borrow();
    let mut pending = ConnectionSession::new(AllowedRoles::Quartz);
    assert_eq!(
        pending
            .receive(
                request(7, Op::CoreStatus, serde_json::json!({})),
                &status.status
            )
            .reply()
            .outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::HandshakeRequired)
        }
    );
    assert!(pending.closing());
    let mut session = ConnectionSession::new(AllowedRoles::Quartz);
    let hello = serde_json::json!({"proto":{"min":1,"max":1},"role":"cli","client_version":"test"});
    let response = session.receive(request(1, Op::Hello, hello), &status.status);
    assert!(!session.closing());
    let ResponseOutcome::Ok { body } = response.reply().outcome else {
        panic!("hello response")
    };
    let hello: HelloResponse = serde_json::from_value(body).expect("hello body");
    assert_eq!(hello.proto, PROTOCOL_VERSION);
    assert_eq!(hello.instance_id, status.status.instance_id);
    assert_eq!(hello.core_version, status.status.core_version);
    assert!(matches!(
        session.receive(
            request(2, Op::UiOpen, serde_json::json!({})),
            &status.status
        ),
        Action::Ui {
            id: RequestId(2),
            command: UiCommand::Open
        }
    ));
    assert_eq!(
        session
            .receive(
                request(3, Op::UiFirstFrame, serde_json::json!({})),
                &status.status
            )
            .reply()
            .outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::Forbidden)
        }
    );
    assert_eq!(
        session
            .receive(
                request(4, Op::CoreStatus, serde_json::json!(null)),
                &status.status
            )
            .reply()
            .outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::BadRequest)
        }
    );
    assert!(!session.closing());
}
#[test]
fn host_executable_authenticates_only_browser_role() {
    let publisher = crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("host-test".into()));
    let receiver = publisher.subscribe();
    let status = &receiver.borrow().status;
    let mut cli_session = ConnectionSession::new(AllowedRoles::Host);
    let cli_hello =
        serde_json::json!({"proto":{"min":1,"max":1},"client_version":"test","role":"cli"});
    let decision = cli_session.receive(request(1, Op::Hello, cli_hello), status);
    assert_eq!(
        decision.reply().outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::Forbidden)
        }
    );
    assert!(cli_session.closing());

    let mut quartz_session = ConnectionSession::new(AllowedRoles::Quartz);
    let browser_hello = serde_json::json!({
        "proto": {"min": 1, "max": 1},
        "client_version": "test",
        "role": "browser",
        "browser": {
            "browser": "chrome",
            "profile_instance_id": "a286737e-3855-43cb-98ee-c366344372d0"
        }
    });
    assert_eq!(
        quartz_session
            .receive(request(1, Op::Hello, browser_hello.clone()), status)
            .reply()
            .outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::Forbidden)
        }
    );
    assert!(quartz_session.closing());

    let mut host_session = ConnectionSession::new(AllowedRoles::Host);
    assert_eq!(host_session.max_frame_len(), BROWSER_MAX_FRAME_LEN);
    assert!(matches!(
        host_session.receive(request(1, Op::Hello, browser_hello), status),
        Action::BrowserHello {
            id: RequestId(1),
            ..
        }
    ));
    assert!(!host_session.closing());
    assert_eq!(host_session.role(), Some(Role::Browser));
    assert_eq!(
        host_session
            .receive(request(2, Op::CoreStatus, serde_json::json!({})), status)
            .reply()
            .outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::Forbidden)
        }
    );
    assert!(matches!(
        host_session.receive(
            request(
                3,
                Op::BrowserState,
                serde_json::json!({"focused": false, "window": null, "tab": null})
            ),
            status
        ),
        Action::BrowserState {
            id: RequestId(3),
            ..
        }
    ));
}

#[test]
fn hotkey_settings_updates_are_ui_only() {
    let publisher = super::super::StatusPublisher::new(quartz_schema::InstanceId(
        "hotkey-settings-role".into(),
    ));
    let request = || {
        Envelope::Request(quartz_protocol::Request {
            id: RequestId(2),
            op: Op::SettingsSet,
            body: serde_json::json!({"selfreg":{"hotkeys":{"start":null}}}),
        })
    };
    assert!(matches!(
        ready(ReadyRole::Ui {
            state: UiState::Visible
        })
        .receive(request(), &publisher.subscribe().borrow().status),
        Action::Write { .. }
    ));
    let action = ready(ReadyRole::Cli).receive(request(), &publisher.subscribe().borrow().status);
    assert!(matches!(
        action,
        Action::Reply(Response {
            outcome: ResponseOutcome::Err {
                error: ProtocolError {
                    kind: ErrorKind::Forbidden,
                    ..
                }
            },
            ..
        })
    ));
}
#[test]
fn executable_roles_cannot_be_promoted() {
    for role in [Role::Ui, Role::Cli, Role::External] {
        assert!(AllowedRoles::Quartz.permits(role));
        assert!(!AllowedRoles::Host.permits(role));
        assert!(!AllowedRoles::Mcp.permits(role));
    }
    assert!(!AllowedRoles::Quartz.permits(Role::Browser));
    assert!(AllowedRoles::Host.permits(Role::Browser));
    assert!(!AllowedRoles::Mcp.permits(Role::Browser));
    assert!(AllowedRoles::Mcp.permits(Role::Mcp));
    assert!(!AllowedRoles::Quartz.permits(Role::Mcp));
    assert!(!AllowedRoles::Host.permits(Role::Mcp));
}

#[test]
fn mcp_executable_cannot_claim_other_roles() {
    let publisher = crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("mcp-roles".into()));
    let receiver = publisher.subscribe();
    for role in [
        HelloRole::Ui {
            ui: quartz_schema::UiHello {
                state: UiState::Visible,
            },
        },
        HelloRole::Cli,
        HelloRole::External,
        HelloRole::Browser {
            browser: BrowserHello {
                browser: quartz_schema::browser::BrowserKind::Chrome,
                profile_instance_id: "a286737e-3855-43cb-98ee-c366344372d0"
                    .parse()
                    .expect("uuid"),
            },
        },
    ] {
        assert!(!AllowedRoles::Mcp.permits(role.role()));
        let hello = Hello {
            proto: ProtoRange::new(PROTOCOL_VERSION, PROTOCOL_VERSION).expect("protocol range"),
            client_version: quartz_schema::ClientVersion("test".into()),
            role,
        };
        let mut session = ConnectionSession::new(AllowedRoles::Mcp);
        let response = session
            .receive(
                request(1, Op::Hello, serde_json::to_value(hello).expect("hello")),
                &receiver.borrow().status,
            )
            .reply();
        assert_eq!(response.id, Some(RequestId(1)));
        assert_eq!(
            response.outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::Forbidden)
            }
        );
        assert!(session.closing());
        assert_eq!(session.role(), None);
        assert!(session.peer(ProcessId::new(1)).is_none());
    }
}

#[test]
fn quartz_and_host_cannot_claim_mcp_role() {
    let publisher = crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("mcp-claim".into()));
    let receiver = publisher.subscribe();
    for allowed in [AllowedRoles::Quartz, AllowedRoles::Host] {
        assert!(!allowed.permits(Role::Mcp));
        let mut session = ConnectionSession::new(allowed);
        let response = session
            .receive(
                request(
                    1,
                    Op::Hello,
                    serde_json::json!({
                        "proto":{"min":1,"max":1}, "client_version":"test", "role":"mcp"
                    }),
                ),
                &receiver.borrow().status,
            )
            .reply();
        assert_eq!(response.id, Some(RequestId(1)));
        assert_eq!(
            response.outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::Forbidden)
            }
        );
        assert!(session.closing());
        assert_eq!(session.role(), None);
        assert!(session.peer(ProcessId::new(1)).is_none());
    }
}

#[test]
fn disabled_mcp_hello_is_forbidden() {
    use strum::VariantArray;

    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("mcp-disabled".into()));
    let receiver = publisher.subscribe();
    let mut session = ConnectionSession::new(AllowedRoles::Mcp);
    let response = session
        .receive(
            request(
                1,
                Op::Hello,
                serde_json::json!({
                    "proto":{"min":1,"max":1}, "client_version":"test", "role":"mcp"
                }),
            ),
            &receiver.borrow().status,
        )
        .reply();
    assert_eq!(response.id, Some(RequestId(1)));
    assert_eq!(
        response.outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::Forbidden)
        }
    );
    assert!(session.closing());
    assert_eq!(session.role(), None);
    assert!(session.peer(ProcessId::new(1)).is_none());
    for &op in Op::VARIANTS {
        assert!(
            matches!(
                session
                    .receive(
                        request(2, op, serde_json::json!({})),
                        &receiver.borrow().status
                    )
                    .reply()
                    .outcome,
                ResponseOutcome::Err { .. }
            ),
            "operation after rejected MCP hello: {op:?}"
        );
    }
    assert!(ready(ReadyRole::Mcp).peer(ProcessId::new(1)).is_none());
}

#[test]
fn subscribe_validation_is_atomic_and_role_checked_without_io() {
    let publisher = crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("subscribe".into()));
    let receiver = publisher.subscribe();
    let status = &receiver.borrow().status;
    let mut session = ConnectionSession::new(AllowedRoles::Quartz);
    session.receive(request(1, Op::Hello, serde_json::json!({"proto":{"min":1,"max":1},"role":"ui","client_version":"test","ui":{"state":"starting"}})), status);
    for body in [
        serde_json::json!({"topics":["weather"]}),
        serde_json::json!({"topics":["day:2026-02-30"]}),
        serde_json::json!({"topics":null}),
    ] {
        let decision = session.receive(request(2, Op::Subscribe, body), status);
        assert!(matches!(
            decision.reply().outcome,
            ResponseOutcome::Err {
                error: ProtocolError {
                    kind: ErrorKind::BadRequest,
                    ..
                }
            }
        ));
    }
    let rejected = session.receive(
        request(
            3,
            Op::Subscribe,
            serde_json::json!({"topics":["state","day:2026-11-20"]}),
        ),
        status,
    );
    assert!(matches!(
        rejected,
        Action::Subscribe {
            id: RequestId(3),
            ..
        }
    ));
    let accepted = session.receive(
        request(
            4,
            Op::Subscribe,
            serde_json::json!({"topics":["state","control"]}),
        ),
        status,
    );
    let Action::Subscribe { id, subscription } = accepted else {
        panic!("expected subscription action")
    };
    assert_eq!(id, RequestId(4));
    assert_eq!(subscription.topics, vec![Topic::State, Topic::Control]);
}

#[test]
fn selfreg_report_rejects_fact_id_overflow_as_bad_request() {
    for kind in ["foreground", "availability"] {
        for field in ["first", "last"] {
            for invalid in [
                serde_json::json!("malformed"),
                serde_json::json!(9_223_372_036_854_775_808_u64),
                serde_json::json!(u64::MAX),
            ] {
                let mut body = serde_json::json!({
                    "request_uuid": "00000000-0000-4000-8000-000000000001",
                    "expected_version": 4,
                    "target": {"kind": "task", "object": "00000000-0000-4000-8000-000000000002", "generation": 2, "session_uuid": "00000000-0000-4000-8000-000000000003"},
                    "evidence": {"kind": "facts", "fact_kind": kind, "first": 1, "last": 2}
                });
                *body
                    .pointer_mut(&format!("/evidence/{field}"))
                    .expect("evidence field") = invalid;
                let error = crate::ipc::test_support::focus(quartz_protocol::Op::FocusReport, body)
                    .expect_err("invalid evidence ID");
                assert_eq!(error.kind, quartz_protocol::ErrorKind::BadRequest);
            }
        }
    }
}

#[test]
fn only_ui_can_update_mcp_settings() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("mcp-settings".into()));
    let status = publisher.subscribe();
    let body = serde_json::json!({"mcp":{"enabled":true,"privacy":"detailed"}});
    let action = ready(ReadyRole::Ui {
        state: UiState::Visible,
    })
    .receive(
        request(1, Op::SettingsSet, body.clone()),
        &status.borrow().status,
    );
    let Action::Write {
        request: crate::persistence::dispatch::WriteRequest::SettingsSet(update),
        ..
    } = action
    else {
        panic!("UI settings write");
    };
    assert_eq!(
        update.mcp,
        Some(quartz_schema::settings::McpUpdate {
            enabled: Some(true),
            privacy: Some(McpPrivacy::Detailed),
            allow_write: None,
        })
    );
    for role in [
        ReadyRole::Cli,
        ReadyRole::Browser,
        ReadyRole::External,
        ReadyRole::Mcp,
    ] {
        assert_eq!(
            ready(role)
                .receive(
                    request(1, Op::SettingsSet, body.clone()),
                    &status.borrow().status
                )
                .reply()
                .outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::Forbidden)
            }
        );
    }
}

#[test]
fn mcp_setting_presence_checked_before_value_errors() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("mcp-presence".into()));
    let status = publisher.subscribe();
    for body in [
        serde_json::json!({"mcp":null}),
        serde_json::json!({"mcp":false}),
        serde_json::json!({"mcp":{"enabled":null}}),
        serde_json::json!({"mcp":{"privacy":"invalid"}}),
        serde_json::json!({"mcp":{"extra":true}}),
        serde_json::json!({"autostart":null,"mcp":{}}),
        serde_json::json!({"unknown":false,"mcp":{}}),
        serde_json::json!([{}, null, null, null, null, null, null, null, {}]),
        serde_json::json!([{}, true, "forever", {}, {}, "auto", "auto", "auto", null]),
        serde_json::json!([{},true,"forever",{},{},"auto","auto","auto",{"privacy":null}]),
    ] {
        assert_eq!(
            ready(ReadyRole::Cli)
                .receive(
                    request(1, Op::SettingsSet, body.clone()),
                    &status.borrow().status
                )
                .reply()
                .outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::Forbidden)
            },
            "{body}"
        );
        assert_eq!(
            ready(ReadyRole::Ui {
                state: UiState::Visible
            })
            .receive(
                request(1, Op::SettingsSet, body.clone()),
                &status.borrow().status
            )
            .reply()
            .outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::BadRequest)
            },
            "{body}"
        );
    }
    let positional =
        serde_json::json!([{},true,"forever",{},{},"auto","auto","auto",{"enabled":true}]);
    assert!(matches!(
        ready(ReadyRole::Ui {
            state: UiState::Visible
        })
        .receive(
            request(1, Op::SettingsSet, positional),
            &status.borrow().status
        ),
        Action::Write { .. }
    ));
}

#[test]
fn enabled_mcp_hello_reports_privacy() {
    let publisher = crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("mcp-hello".into()));
    let status = publisher.subscribe();
    for privacy in [McpPrivacy::Aggregate, McpPrivacy::Detailed] {
        let mut session = ConnectionSession::new(AllowedRoles::Mcp);
        let response = session
            .receive_with_mcp(
                request(
                    1,
                    Op::Hello,
                    serde_json::json!({
                        "proto":{"min":1,"max":1}, "client_version":"test", "role":"mcp"
                    }),
                ),
                &status.borrow().status,
                McpSettings {
                    enabled: true,
                    privacy,
                    allow_write: false,
                },
            )
            .reply();
        let ResponseOutcome::Ok { body } = response.outcome else {
            panic!("MCP hello")
        };
        let hello: HelloResponse = serde_json::from_value(body).expect("hello body");
        assert_eq!(hello.mcp_privacy, Some(privacy));
        assert_eq!(hello.mcp_allow_write, Some(false));
        assert_eq!(session.role(), Some(Role::Mcp));
        assert!(!session.closing());
        assert!(matches!(
            session
                .receive_with_mcp(
                    request(2, Op::CoreStatus, serde_json::json!({})),
                    &status.borrow().status,
                    McpSettings {
                        enabled: true,
                        privacy,
                        allow_write: false,
                    }
                )
                .reply()
                .outcome,
            ResponseOutcome::Ok { .. }
        ));
        assert_eq!(
            session
                .receive_with_mcp(
                    request(3, Op::SettingsSet, serde_json::json!({})),
                    &status.borrow().status,
                    McpSettings {
                        enabled: true,
                        privacy,
                        allow_write: false,
                    }
                )
                .reply()
                .outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::Forbidden)
            }
        );
        assert!(!session.closing());
    }
}

#[test]
fn non_mcp_hello_response_has_no_mcp_privacy() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("other-hello".into()));
    let status = publisher.subscribe();
    for role in [
        HelloRole::Cli,
        HelloRole::External,
        HelloRole::Ui {
            ui: quartz_schema::UiHello {
                state: UiState::Visible,
            },
        },
        HelloRole::Browser {
            browser: BrowserHello {
                browser: quartz_schema::browser::BrowserKind::Chrome,
                profile_instance_id: "a286737e-3855-43cb-98ee-c366344372d0"
                    .parse()
                    .expect("uuid"),
            },
        },
    ] {
        let allowed = if role.role() == Role::Browser {
            AllowedRoles::Host
        } else {
            AllowedRoles::Quartz
        };
        let mut session = ConnectionSession::new(allowed);
        let action = session.receive_with_mcp(
            request(
                1,
                Op::Hello,
                serde_json::to_value(Hello {
                    proto: ProtoRange::new(PROTOCOL_VERSION, PROTOCOL_VERSION).expect("range"),
                    client_version: quartz_schema::ClientVersion("test".into()),
                    role,
                })
                .expect("hello"),
            ),
            &status.borrow().status,
            McpSettings {
                enabled: true,
                privacy: McpPrivacy::Detailed,
                allow_write: false,
            },
        );
        let body = match action {
            Action::BrowserHello { response, .. } => {
                serde_json::to_value(response).expect("browser response")
            }
            other => {
                let ResponseOutcome::Ok { body } = other.reply().outcome else {
                    panic!("hello response")
                };
                body
            }
        };
        assert_eq!(
            body,
            serde_json::json!({
                "proto": PROTOCOL_VERSION, "core_version": status.borrow().status.core_version,
                "instance_id": status.borrow().status.instance_id,
            })
        );
        assert_eq!(
            serde_json::from_value::<HelloResponse>(body)
                .expect("response")
                .mcp_privacy,
            None
        );
    }
}

#[test]
fn mcp_audit_has_no_private_markers() {
    use std::io::{Read, Seek};
    let publisher = crate::ipc::StatusPublisher::new(quartz_schema::InstanceId(
        "private-instance-marker".into(),
    ));
    let status = publisher.subscribe();
    let mut log = tempfile::tempfile().expect("audit log");
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(log.try_clone().expect("writer")))
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let mut session = ConnectionSession::new(AllowedRoles::Mcp);
        let settings = McpSettings {
            enabled: true,
            privacy: McpPrivacy::Detailed,
            allow_write: false,
        };
        session.receive_with_mcp(request(1, Op::Hello, serde_json::json!({
            "proto":{"min":1,"max":1}, "client_version":"private-client-marker", "role":"mcp"
        })), &status.borrow().status, settings);
        for (id, op) in [(2, Op::CoreStatus), (3, Op::SettingsSet)] {
            session.receive_with_mcp(request(id, op, serde_json::json!({
                "title":"private-title-marker", "domain":"private-domain-marker", "text":"private-body-marker"
            })), &status.borrow().status, settings);
        }
        session.receive_with_mcp(
            request(4, Op::CoreStatus, serde_json::json!({})),
            &status.borrow().status,
            McpSettings::default(),
        );
    });
    log.rewind().expect("rewind");
    let mut text = String::new();
    log.read_to_string(&mut text).expect("audit contents");
    assert_eq!(text.lines().count(), 4, "{text}");
    for line in text.lines() {
        assert!(line.contains("INFO quartz_mcp_audit:"), "{line}");
        assert!(line.contains("op="), "{line}");
        assert!(line.contains("privacy="), "{line}");
        assert!(line.contains("result="), "{line}");
        assert_eq!(line.split_whitespace().count(), 5, "{line}");
    }
    for expected in [
        "hello",
        "core.status",
        "settings.set",
        "detailed",
        "aggregate",
        "admitted",
        "forbidden",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert!(!text.contains("private-"), "{text}");
}

#[test]
fn mcp_session_closes_after_privacy_change() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("mcp-privacy-change".into()));
    let status = publisher.subscribe();
    let detailed = McpSettings {
        enabled: true,
        privacy: McpPrivacy::Detailed,
        allow_write: false,
    };
    let mut session = ConnectionSession::new(AllowedRoles::Mcp);
    session.receive_with_mcp(
        request(
            1,
            Op::Hello,
            serde_json::json!({
                "proto":{"min":1,"max":1}, "client_version":"test", "role":"mcp"
            }),
        ),
        &status.borrow().status,
        detailed,
    );
    let unchanged = session.receive_with_mcp(
        request(2, Op::CoreStatus, serde_json::json!({})),
        &status.borrow().status,
        detailed,
    );
    assert!(!matches!(
        unchanged.reply().outcome,
        ResponseOutcome::Err { .. }
    ));
    let downgraded = session.receive_with_mcp(
        request(3, Op::CoreStatus, serde_json::json!({})),
        &status.borrow().status,
        McpSettings {
            enabled: true,
            privacy: McpPrivacy::Aggregate,
            allow_write: false,
        },
    );
    assert_eq!(
        downgraded.reply().outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::Forbidden)
        }
    );
    assert!(session.closing());
}

#[test]
fn mcp_write_ops_require_allow_write_and_session_closes_on_change() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("mcp-write-gate".into()));
    let status = publisher.subscribe();
    let read_only = McpSettings {
        enabled: true,
        privacy: McpPrivacy::Aggregate,
        allow_write: false,
    };
    let writable = McpSettings {
        enabled: true,
        privacy: McpPrivacy::Aggregate,
        allow_write: true,
    };
    let mut session = ConnectionSession::new(AllowedRoles::Mcp);
    session.receive_with_mcp(
        request(
            1,
            Op::Hello,
            serde_json::json!({
                "proto":{"min":1,"max":1}, "client_version":"test", "role":"mcp"
            }),
        ),
        &status.borrow().status,
        read_only,
    );
    // Write ops are forbidden when allow_write is false.
    for (id, op, body) in [
        (
            2,
            Op::RulesTextImport,
            serde_json::json!({"key":"user.mcp_test","base_version":0,"text":""}),
        ),
        (3, Op::PolicyCreate, serde_json::json!({})),
    ] {
        assert_eq!(
            session
                .receive_with_mcp(request(id, op, body), &status.borrow().status, read_only)
                .reply()
                .outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::Forbidden)
            }
        );
        assert!(!session.closing());
    }
    // Enabling allow_write invalidates existing session so client reconnects.
    assert_eq!(
        session
            .receive_with_mcp(
                request(4, Op::CoreStatus, serde_json::json!({})),
                &status.borrow().status,
                writable
            )
            .reply()
            .outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::Forbidden)
        }
    );
    assert!(session.closing());

    // Fresh session with allow_write = true admits RulesTextImport as CreateMcp.
    let mut session = ConnectionSession::new(AllowedRoles::Mcp);
    let ResponseOutcome::Ok { body } = session
        .receive_with_mcp(
            request(
                1,
                Op::Hello,
                serde_json::json!({
                    "proto":{"min":1,"max":1}, "client_version":"test", "role":"mcp"
                }),
            ),
            &status.borrow().status,
            writable,
        )
        .reply()
        .outcome
    else {
        panic!("hello");
    };
    let hello: HelloResponse = serde_json::from_value(body).expect("hello");
    assert_eq!(hello.mcp_allow_write, Some(true));
    assert!(matches!(
        session.receive_with_mcp(
            request(
                2,
                Op::RulesTextImport,
                serde_json::json!({"key":"user.mcp_test","base_version":0,"text":""})
            ),
            &status.borrow().status,
            writable
        ),
        Action::Write { .. }
    ));
}
