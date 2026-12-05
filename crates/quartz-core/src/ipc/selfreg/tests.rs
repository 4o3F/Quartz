use super::*;
use crate::core::app::SelfregPort;
use crate::core::app::selfreg::adapters::signal;
use crate::ipc::{
    ConnectionSession, StatusPublisher,
    session::{Action, AllowedRoles},
};
use quartz_protocol::{
    Envelope, ErrorKind, Op, ProtocolError, RequestId, Response, ResponseOutcome, Role,
};
use tokio::sync::oneshot;

fn response_value(response: Response) -> serde_json::Value {
    let bytes =
        quartz_protocol::encode_json(&Envelope::Response(response)).expect("encode response");
    serde_json::from_slice(&bytes).expect("decode response value")
}

#[tokio::test]
async fn selfreg_page_typed_reply_preserves_every_section() {
    use crate::core::app::selfreg::calls::ReadResponse;
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../quartz-protocol/tests/fixtures/selfreg-page.json"
    ))
    .expect("page fixture");
    let body = serde_json::from_value(fixture.get("response").expect("response").clone())
        .expect("page response");
    let (reply, received) = oneshot::channel();
    reply.send(Ok(ReadResponse::Page(body))).expect("reply");
    let id = quartz_protocol::RequestId(u64::MAX);
    let actual = PendingCall::Read(received).receive(id).await;
    let expected = quartz_protocol::Response {
        id: Some(id),
        outcome: quartz_protocol::ResponseOutcome::Ok {
            body: fixture.get("response").expect("response").clone(),
        },
    };
    assert_eq!(
        response_value(actual),
        serde_json::to_value(Envelope::Response(expected)).expect("expected response value")
    );
}

#[tokio::test]
async fn selfreg_typed_replies_preserve_wire_values() {
    use crate::core::app::selfreg::calls;
    use crate::core::app::selfreg::calls::ReadResponse;
    let fixtures: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../quartz-protocol/tests/fixtures/selfreg-responses.json"
    ))
    .expect("selfreg response fixtures");
    fn received<T>(body: T) -> oneshot::Receiver<Result<T, ProtocolError>> {
        let (reply, received) = oneshot::channel();
        assert!(reply.send(Ok(body)).is_ok(), "reply receiver exists");
        received
    }
    let cases = vec![
        (
            "focus_chains",
            PendingCall::Read(received(ReadResponse::Chains(
                serde_json::from_value(fixtures.get("focus_chains").expect("focus_chains").clone())
                    .expect("typed fixture"),
            ))),
        ),
        (
            "focus_get",
            PendingCall::Read(received(ReadResponse::Get(
                serde_json::from_value(fixtures.get("focus_get").expect("focus_get").clone())
                    .expect("typed fixture"),
            ))),
        ),
        (
            "focus_get_reservation",
            PendingCall::Read(received(ReadResponse::Get(
                serde_json::from_value(
                    fixtures
                        .get("focus_get_reservation")
                        .expect("focus_get_reservation")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "policy_library",
            PendingCall::Read(received(ReadResponse::Library(
                serde_json::from_value(
                    fixtures
                        .get("policy_library")
                        .expect("policy_library")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "policy_tree",
            PendingCall::Read(received(ReadResponse::Tree(
                serde_json::from_value(fixtures.get("policy_tree").expect("policy_tree").clone())
                    .expect("typed fixture"),
            ))),
        ),
        (
            "policy_review",
            PendingCall::Read(received(ReadResponse::Review(
                serde_json::from_value(
                    fixtures
                        .get("policy_review")
                        .expect("policy_review")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "policy_preview_extinguish",
            PendingCall::Read(received(ReadResponse::Preview(
                serde_json::from_value(
                    fixtures
                        .get("policy_preview_extinguish")
                        .expect("policy_preview_extinguish")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "signal_sources_list",
            PendingCall::Read(received(ReadResponse::Sources(
                serde_json::from_value(
                    fixtures
                        .get("signal_sources_list")
                        .expect("signal_sources_list")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "focus_chains_empty",
            PendingCall::Read(received(ReadResponse::Chains(
                serde_json::from_value(
                    fixtures
                        .get("focus_chains_empty")
                        .expect("focus_chains_empty")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "policy_library_empty",
            PendingCall::Read(received(ReadResponse::Library(
                serde_json::from_value(
                    fixtures
                        .get("policy_library_empty")
                        .expect("policy_library_empty")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "signal_sources_list_empty",
            PendingCall::Read(received(ReadResponse::Sources(
                serde_json::from_value(
                    fixtures
                        .get("signal_sources_list_empty")
                        .expect("signal_sources_list_empty")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "receipt",
            PendingCall::Focus(received(calls::focus::Response::Receipt(
                serde_json::from_value(fixtures.get("receipt").expect("receipt").clone())
                    .expect("typed fixture"),
            ))),
        ),
        (
            "focus_report",
            PendingCall::Focus(received(calls::focus::Response::Report(
                serde_json::from_value(fixtures.get("focus_report").expect("focus_report").clone())
                    .expect("typed fixture"),
            ))),
        ),
        (
            "receipt",
            PendingCall::External(received(signal::Response::Receipt(
                serde_json::from_value(fixtures.get("receipt").expect("receipt").clone())
                    .expect("typed fixture"),
            ))),
        ),
        (
            "focus_report",
            PendingCall::External(received(signal::Response::Report(
                serde_json::from_value(fixtures.get("focus_report").expect("focus_report").clone())
                    .expect("typed fixture"),
            ))),
        ),
        (
            "signal_sources_secret",
            PendingCall::External(received(signal::Response::Secret(
                serde_json::from_value(
                    fixtures
                        .get("signal_sources_secret")
                        .expect("signal_sources_secret")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "signal_sources_secret_replayed",
            PendingCall::External(received(signal::Response::Secret(
                serde_json::from_value(
                    fixtures
                        .get("signal_sources_secret_replayed")
                        .expect("signal_sources_secret_replayed")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "signal_sources_update",
            PendingCall::External(received(signal::Response::Update(
                serde_json::from_value(
                    fixtures
                        .get("signal_sources_update")
                        .expect("signal_sources_update")
                        .clone(),
                )
                .expect("typed fixture"),
            ))),
        ),
        (
            "receipt",
            PendingCall::Policy(received(
                serde_json::from_value(fixtures.get("receipt").expect("receipt").clone())
                    .expect("typed fixture"),
            )),
        ),
        (
            "policy_evaluate",
            PendingCall::PolicyEvaluate(received(
                serde_json::from_value(
                    fixtures
                        .get("policy_evaluate")
                        .expect("policy_evaluate")
                        .clone(),
                )
                .expect("typed fixture"),
            )),
        ),
        (
            "policy_evaluate_empty",
            PendingCall::PolicyEvaluate(received(
                serde_json::from_value(
                    fixtures
                        .get("policy_evaluate_empty")
                        .expect("policy_evaluate_empty")
                        .clone(),
                )
                .expect("typed fixture"),
            )),
        ),
        (
            "focus_preview_allow",
            PendingCall::FocusPreview(received(
                serde_json::from_value(
                    fixtures
                        .get("focus_preview_allow")
                        .expect("focus_preview_allow")
                        .clone(),
                )
                .expect("typed fixture"),
            )),
        ),
    ];
    for (name, reply) in cases {
        let id = quartz_protocol::RequestId(42);
        let actual = reply.receive(id).await;
        let expected = quartz_protocol::Response {
            id: Some(id),
            outcome: quartz_protocol::ResponseOutcome::Ok {
                body: fixtures.get(name).expect("response fixture").clone(),
            },
        };
        assert_eq!(
            response_value(actual),
            serde_json::to_value(Envelope::Response(expected)).expect("fixture response value"),
            "{name}"
        );
    }
}
#[test]
fn selfreg_page_dispatches_to_reads_for_ui_and_cli() {
    let status = crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("page".into()));
    let status = status.subscribe();
    let body = serde_json::json!({
        "logical_day":{"date":"2026-11-28","start_utc_ms":0,"end_utc_ms":86400000},
        "after":4,"policy_after":9,
    });
    for role in [Role::Ui, Role::Cli] {
        let action = ready(role).receive(
            request(18, Op::SelfregPage, body.clone()),
            &status.borrow().status,
        );
        let Action::Selfreg { id, call } = action else {
            panic!("self-regulation action")
        };
        let IpcCall::Read(ReadRequest::Page(page)) = *call else {
            panic!("self-regulation page read")
        };
        assert_eq!(id, RequestId(18));
        assert_eq!(page.after, Some(quartz_schema::selfreg::SelfregEventId(4)));
        assert_eq!(
            page.policy_after,
            Some(quartz_schema::selfreg::SelfregEventId(9))
        );
    }
    for role in [Role::Browser, Role::External] {
        assert_eq!(
            reply(ready(role).receive(
                request(18, Op::SelfregPage, body.clone()),
                &status.borrow().status
            ))
            .outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::Forbidden)
            }
        );
    }
}

#[test]
fn toast_handoff_is_cli_or_ui_only_and_rejects_invalid_arguments() {
    let publisher =
        crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("toast-role".into()));
    let status = publisher.subscribe();
    let args = "action=open_adjudicate&v=1&vid=10000000-0000-0000-0000-000000000001&cid=20000000-0000-0000-0000-000000000001&gen=2&ver=7";
    for role in [Role::Cli, Role::Ui] {
        assert!(matches!(
            ready(role).receive(
                request(2, Op::UiOpen, serde_json::json!({"toast":args})),
                &status.borrow().status
            ),
            Action::Selfreg { call, .. } if matches!(*call, IpcCall::Toast(_))
        ));
    }
    for role in [Role::Browser, Role::External] {
        assert!(matches!(
            ready(role).receive(
                request(2, Op::UiOpen, serde_json::json!({"toast":args})),
                &status.borrow().status
            ),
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
    assert!(matches!(
        ready(Role::Cli).receive(
            request(2, Op::UiOpen, serde_json::json!({"toast":"invalid"})),
            &status.borrow().status
        ),
        Action::Reply(Response {
            outcome: ResponseOutcome::Err {
                error: ProtocolError {
                    kind: ErrorKind::BadRequest,
                    ..
                }
            },
            ..
        })
    ));
}

fn request(id: u64, op: Op, body: serde_json::Value) -> Envelope {
    Envelope::Request(quartz_protocol::Request {
        id: RequestId(id),
        op,
        body,
    })
}

fn reply(action: Action) -> Response {
    let Action::Reply(response) = action else {
        panic!("expected response")
    };
    response
}

fn ready(role: Role) -> ConnectionSession {
    let mut session = ConnectionSession::new(if role == Role::Browser {
        AllowedRoles::Host
    } else {
        AllowedRoles::Quartz
    });
    let mut body = serde_json::json!({
        "proto":{"min":1,"max":1}, "client_version":"0.1.0", "role":role,
    });
    if role == Role::Ui {
        body.as_object_mut()
            .expect("hello object")
            .insert("ui".into(), serde_json::json!({"state":"visible"}));
    }
    if role == Role::Browser {
        body.as_object_mut().expect("hello object").insert(
            "browser".into(),
            serde_json::json!({
                "browser":"chrome", "profile_instance_id":"a286737e-3855-43cb-98ee-c366344372d0"
            }),
        );
    }
    let status = StatusPublisher::new(quartz_schema::InstanceId("selfreg-routing".into()));
    let action = session.receive(
        request(1, Op::Hello, body),
        &status.subscribe().borrow().status,
    );
    assert!(
        matches!(action, Action::Reply(_) | Action::BrowserHello { .. }),
        "hello accepted: {action:?}"
    );
    assert_eq!(session.role(), Some(role));
    session
}

#[tokio::test]
async fn request_fixtures_reach_the_correct_port_and_preserve_errors() {
    use quartz_protocol::OpFamily;
    let fixtures: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../quartz-protocol/tests/fixtures/selfreg-requests.json"
    ))
    .expect("selfreg request fixtures");
    let port = SelfregPort::test_builder(|_| Err(ProtocolError::new(ErrorKind::SelfregDisabled)))
        .focus(|_| Err(ProtocolError::new(ErrorKind::RequestConflict)))
        .focus_preview(|_| Err(ProtocolError::new(ErrorKind::SelfregPreviewStale)))
        .policy(|_| Err(ProtocolError::new(ErrorKind::RequestDeleted)))
        .policy_evaluate(|_| {
            Err(ProtocolError::new(ErrorKind::SelfregStale {
                current_version: quartz_schema::selfreg::SelfregVersion(17),
            }))
        })
        .external(|_| Err(ProtocolError::new(ErrorKind::SignalRejected)))
        .build();
    let status = StatusPublisher::new(quartz_schema::InstanceId("selfreg-dispatch".into()));
    for (op, name) in [
        (Op::FocusChains, "focus_chains"),
        (Op::FocusGet, "focus_get"),
        (Op::FocusHistory, "focus_history"),
        (Op::FocusCreate, "focus_create"),
        (Op::FocusSaveChain, "focus_save_chain"),
        (Op::FocusUpdate, "focus_update"),
        (Op::FocusArchive, "focus_archive"),
        (Op::FocusStart, "focus_start"),
        (Op::FocusReserve, "focus_reserve"),
        (Op::FocusImmediate, "focus_immediate"),
        (Op::FocusComplete, "focus_complete"),
        (Op::FocusAbandon, "focus_abandon"),
        (Op::FocusReport, "focus_report"),
        (Op::FocusJudgeFail, "focus_judge_fail"),
        (Op::FocusPreviewAllow, "focus_preview_allow"),
        (Op::FocusJudgeAllow, "focus_judge_allow"),
        (Op::PolicyLibrary, "policy_library"),
        (Op::PolicyTree, "policy_tree"),
        (Op::PolicyHistory, "policy_history"),
        (Op::PolicyReview, "policy_review"),
        (Op::PolicyCreate, "policy_create"),
        (Op::PolicyUpdate, "policy_update"),
        (Op::PolicyArchive, "policy_archive"),
        (Op::PolicyLight, "policy_light"),
        (Op::PolicyGroupCreate, "policy_group_create"),
        (Op::PolicyGroupRelightMember, "policy_group_relight_member"),
        (Op::PolicyStrengthen, "policy_strengthen"),
        (Op::PolicyFreeze, "policy_freeze"),
        (Op::PolicyUnfreeze, "policy_unfreeze"),
        (Op::PolicyPreviewExtinguish, "policy_preview_extinguish"),
        (Op::PolicyExtinguish, "policy_extinguish"),
        (Op::PolicyEvaluate, "policy_evaluate"),
        (Op::PolicySettle, "policy_settle"),
        (Op::SignalSourcesList, "signal_sources_list"),
        (Op::SignalSourcesCreate, "signal_sources_create"),
        (Op::SignalSourcesUpdate, "signal_sources_update"),
        (Op::SignalSourcesRotate, "signal_sources_rotate"),
        (Op::SignalSourcesDelete, "signal_sources_delete"),
        (Op::SignalStart, "signal_start"),
        (Op::SignalReserve, "signal_reserve"),
        (Op::SignalImmediate, "signal_immediate"),
        (Op::SignalReport, "signal_report"),
        (Op::SignalPolicyEvidence, "signal_policy_evidence"),
        (Op::SignalHeartbeat, "signal_heartbeat"),
    ] {
        let role = if op.family() == OpFamily::Signal {
            Role::External
        } else {
            Role::Ui
        };
        let body = fixtures.get(name).expect("request fixture").clone();
        let mut session = ready(role);
        let Action::Selfreg { id, call } = session.receive(
            request(42, op, body.clone()),
            &status.subscribe().borrow().status,
        ) else {
            panic!("{name} must use selfreg admission")
        };
        assert_eq!(id, RequestId(42));
        let expected = match op {
            Op::FocusPreviewAllow => ErrorKind::SelfregPreviewStale,
            Op::PolicyEvaluate => ErrorKind::SelfregStale {
                current_version: quartz_schema::selfreg::SelfregVersion(17),
            },
            Op::FocusChains
            | Op::FocusGet
            | Op::FocusHistory
            | Op::PolicyLibrary
            | Op::PolicyTree
            | Op::PolicyHistory
            | Op::PolicyReview
            | Op::PolicyPreviewExtinguish
            | Op::SignalSourcesList => ErrorKind::SelfregDisabled,
            _ => match op.family() {
                OpFamily::Focus => ErrorKind::RequestConflict,
                OpFamily::Policy => ErrorKind::RequestDeleted,
                OpFamily::Signal | OpFamily::SignalSources => ErrorKind::SignalRejected,
                _ => panic!("unexpected operation for {name}"),
            },
        };
        let response = call
            .submit(&port)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"))
            .receive(id)
            .await;
        assert_eq!(response.id, Some(id), "{name}");
        assert_eq!(
            response.outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(expected)
            },
            "{name}"
        );
        assert_eq!(
            crate::ipc::test_support::selfreg(op, body)
                .expect("decoded request")
                .submit(&SelfregPort::unavailable())
                .err(),
            Some(ProtocolError::new(ErrorKind::Busy)),
            "{name}"
        );
    }
}

#[tokio::test]
async fn every_reply_family_preserves_errors_and_maps_cancelled_replies_to_internal() {
    fn reply<T>(error: Option<ProtocolError>) -> oneshot::Receiver<Result<T, ProtocolError>> {
        let (sender, receiver) = oneshot::channel();
        if let Some(error) = error {
            assert!(sender.send(Err(error)).is_ok());
        }
        receiver
    }
    for error in [
        None,
        Some(ProtocolError {
            kind: ErrorKind::VersionConflict {
                expected_version: quartz_schema::selfreg::SelfregVersion(4),
                current_version: quartz_schema::selfreg::SelfregVersion(9),
            },
            msg: Some("diagnostic retained".into()),
        }),
    ] {
        let expected = error
            .clone()
            .unwrap_or_else(|| ProtocolError::new(ErrorKind::Internal));
        for pending in [
            PendingCall::Read(reply(error.clone())),
            PendingCall::Focus(reply(error.clone())),
            PendingCall::Policy(reply(error.clone())),
            PendingCall::External(reply(error.clone())),
            PendingCall::FocusPreview(reply(error.clone())),
            PendingCall::PolicyEvaluate(reply(error.clone())),
            PendingCall::Toast(reply(error.clone())),
        ] {
            let response = pending.receive(RequestId(u64::MAX)).await;
            assert_eq!(response.id, Some(RequestId(u64::MAX)));
            assert_eq!(
                response.outcome,
                ResponseOutcome::Err {
                    error: expected.clone()
                }
            );
        }
    }
}

#[tokio::test]
async fn toast_reply_preserves_accepted_wire_value_and_unavailable_port_is_busy() {
    let (sender, receiver) = oneshot::channel();
    sender
        .send(Ok(quartz_schema::status::AcceptedBody))
        .expect("toast reply");
    let response = PendingCall::Toast(receiver).receive(RequestId(42)).await;
    assert_eq!(
        response_value(response),
        serde_json::json!({"t":"res","id":42,"ok":true,"body":{"accepted":true}})
    );
    let call = crate::ipc::test_support::selfreg(Op::UiOpen, serde_json::json!({"toast":
        "action=open_adjudicate&v=1&vid=10000000-0000-0000-0000-000000000001&cid=20000000-0000-0000-0000-000000000001&gen=2&ver=7"
    })).expect("toast activation");
    assert_eq!(
        call.submit(&SelfregPort::unavailable()).err(),
        Some(ProtocolError::new(ErrorKind::Busy))
    );
}

#[test]
fn malformed_calls_keep_bad_request_and_signal_rejected_distinct_after_authorization() {
    let status = StatusPublisher::new(quartz_schema::InstanceId("invalid-selfreg".into()));
    for (op, kind) in [
        (Op::FocusCreate, ErrorKind::BadRequest),
        (Op::FocusPreviewAllow, ErrorKind::BadRequest),
        (Op::PolicyCreate, ErrorKind::BadRequest),
        (Op::PolicyEvaluate, ErrorKind::BadRequest),
        (Op::SignalSourcesCreate, ErrorKind::BadRequest),
        (Op::SignalStart, ErrorKind::SignalRejected),
    ] {
        let action = ready(if op == Op::SignalStart {
            Role::External
        } else {
            Role::Ui
        })
        .receive(
            request(42, op, serde_json::json!({})),
            &status.subscribe().borrow().status,
        );
        assert_eq!(
            reply(action).outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(kind)
            }
        );
        let forbidden = ready(Role::Browser).receive(
            request(42, op, serde_json::json!({})),
            &status.subscribe().borrow().status,
        );
        assert_eq!(
            reply(forbidden).outcome,
            ResponseOutcome::Err {
                error: ProtocolError::new(ErrorKind::Forbidden)
            }
        );
    }
}

#[tokio::test]
async fn history_and_evidence_replies_preserve_wire_bytes_and_snapshot_stays_internal() {
    use crate::core::app::selfreg::calls::ReadResponse;
    let history: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../quartz-protocol/tests/fixtures/selfreg-history.json"
    ))
    .expect("history fixture");
    let evidence: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../quartz-protocol/tests/fixtures/focus-evidence.json"
    ))
    .expect("evidence fixture");
    let history_case = (
        ReadResponse::History(serde_json::from_value(history.clone()).expect("history response")),
        &history,
    );
    let evidence_cases = evidence
        .get("responses")
        .expect("evidence responses")
        .as_array()
        .expect("response array")
        .iter()
        .map(|expected| {
            (
                ReadResponse::Evidence(
                    serde_json::from_value(expected.clone()).expect("evidence response"),
                ),
                expected,
            )
        });
    for (body, expected) in std::iter::once(history_case).chain(evidence_cases) {
        let (sender, receiver) = oneshot::channel();
        sender.send(Ok(body)).expect("read reply");
        let actual = PendingCall::Read(receiver).receive(RequestId(42)).await;
        let expected = Response {
            id: Some(RequestId(42)),
            outcome: ResponseOutcome::Ok {
                body: expected.clone(),
            },
        };
        assert_eq!(
            response_value(actual),
            serde_json::to_value(Envelope::Response(expected)).expect("fixture response value")
        );
    }
    let snapshots: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../quartz-protocol/tests/fixtures/selfreg-read.json"
    ))
    .expect("snapshot fixtures");
    let snapshot = serde_json::from_value(
        snapshots
            .as_array()
            .expect("snapshots")
            .first()
            .expect("snapshot")
            .clone(),
    )
    .expect("typed snapshot");
    let (sender, receiver) = oneshot::channel();
    sender
        .send(Ok(ReadResponse::Snapshot(std::sync::Arc::new(snapshot))))
        .expect("snapshot reply");
    let response = PendingCall::Read(receiver).receive(RequestId(42)).await;
    assert_eq!(
        response.outcome,
        ResponseOutcome::Err {
            error: ProtocolError::new(ErrorKind::Internal)
        }
    );
}
