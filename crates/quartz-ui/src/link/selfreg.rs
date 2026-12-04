use super::{Link, LoadDataError, RequestCoreError};
use quartz_pipe::CallCoreError;
use quartz_schema as wire;

pub(super) fn decode_snapshot(
    body: quartz_protocol::JsonValue,
) -> Result<super::LinkEvent, serde_json::Error> {
    serde_json::from_value(body).map(super::LinkEvent::Selfreg)
}

pub(super) fn is_version_conflict(error: &RequestCoreError) -> bool {
    matches!(
        error,
        RequestCoreError::Call {
            source: CallCoreError::Protocol {
                kind: quartz_protocol::ErrorKind::VersionConflict { .. }
                    | quartz_protocol::ErrorKind::SelfregStale { .. }
            }
        }
    )
}
macro_rules! requests {
    ($($method:ident: $request:ident),+ $(,)?) => {impl Link {$ (
        pub(crate) async fn $method(&self, request:wire::selfreg::$request) -> Result<<wire::selfreg::$request as quartz_protocol::client_request::CoreRequest>::Response, LoadDataError> {
            self.selfreg_request(request).await
        }
    )+}};
}
impl Link {
    async fn selfreg_request<R: quartz_protocol::client_request::CoreRequest>(
        &self,
        request: R,
    ) -> Result<R::Response, LoadDataError> {
        let result = self.request(request).await;
        if result.as_ref().is_err_and(is_version_conflict) {
            let _ = self.unsubscribe(vec![wire::topic::Topic::Selfreg]).await;
            let _ = self.subscribe(vec![wire::topic::Topic::Selfreg]).await;
        }
        result.map_err(LoadDataError::from)
    }
    #[cfg(test)]
    pub(crate) fn scripted_selfreg_for_test(
        responses: Vec<(
            quartz_protocol::Op,
            quartz_protocol::JsonValue,
            quartz_protocol::JsonValue,
        )>,
    ) -> (Self, tokio::task::JoinHandle<()>) {
        let (commands, mut receiver) = tokio::sync::mpsc::channel(4);
        let task = tokio::spawn(async move {
            for (expected_op, expected_body, response) in responses {
                let Some(super::Command::Request {
                    op, body, reply, ..
                }) = receiver.recv().await
                else {
                    panic!("scripted self-regulation request")
                };
                assert_eq!(op, expected_op);
                assert_eq!(body, expected_body);
                reply.send(Ok(response)).expect("scripted response");
            }
        });
        (Self { commands }, task)
    }

    pub(crate) async fn subscribe_selfreg(&self) -> Result<(), LoadDataError> {
        self.subscribe(vec![wire::topic::Topic::Selfreg])
            .await
            .map_err(LoadDataError::from)
    }
    pub(crate) async fn unsubscribe_selfreg(&self) -> Result<(), LoadDataError> {
        self.unsubscribe(vec![wire::topic::Topic::Selfreg])
            .await
            .map_err(LoadDataError::from)
    }
}
requests! {
    selfreg_page:SelfregPageRequest,
    focus_chains:FocusChainsRequest,
    focus_evidence:FocusEvidenceRequest,
    focus_history:FocusHistoryRequest,
    focus_save_chain:FocusSaveChainRequest,
    focus_start:FocusStartRequest,
    focus_reserve:FocusReserveRequest,
    focus_immediate:FocusImmediateRequest,
    focus_complete:FocusCompleteRequest,
    focus_abandon:FocusAbandonRequest,
    focus_report:FocusReportRequest,
    focus_judge_fail:FocusJudgeFailRequest,
    focus_preview_allow:FocusPreviewAllowRequest,
    focus_judge_allow:FocusJudgeAllowRequest,
    policy_library:PolicyLibraryRequest,
    policy_history:PolicyHistoryRequest,
    policy_create:PolicyCreateRequest,
    policy_update:PolicyUpdateRequest,
    policy_group_create:PolicyGroupCreateRequest,
    policy_group_relight_member:PolicyGroupRelightMemberRequest,
    policy_strengthen:PolicyStrengthenRequest,
    policy_freeze:PolicyFreezeRequest,
    policy_unfreeze:PolicyUnfreezeRequest,
    policy_light:PolicyLightRequest,
    policy_preview_extinguish:PolicyPreviewExtinguishRequest,
    policy_extinguish:PolicyExtinguishRequest,
    policy_evaluate:PolicyEvaluateRequest,
    policy_settle:PolicySettleRequest,
    signal_sources_list:SignalSourcesListRequest,
    signal_sources_create:SignalSourcesCreateRequest,
    signal_sources_update:SignalSourcesUpdateRequest,
    signal_sources_rotate:SignalSourcesRotateRequest,
    signal_sources_delete:SignalSourcesDeleteRequest,
}
pub(super) fn decode_control(
    body: quartz_protocol::ControlBody,
) -> Result<super::LinkEvent, serde_json::Error> {
    if matches!(
        body.op,
        quartz_protocol::ControlOp::UiShow | quartz_protocol::ControlOp::UiActivate
    ) && let Some(review) = body.selfreg_review()?
    {
        return Ok(super::LinkEvent::OpenReview(review));
    }
    Ok(super::LinkEvent::Control(body.op))
}

#[cfg(test)]
requests! { focus_archive:FocusArchiveRequest }

#[cfg(test)]
mod tests {
    use super::super::{Command, TopicChange};
    use super::*;
    use tokio::sync::mpsc;
    #[tokio::test]
    async fn adjudicate_evidence_load_uses_one_read_request() {
        let (commands, mut receiver) = mpsc::channel(4);
        let link = Link { commands };
        let send = tokio::spawn(async move {
            link.focus_evidence(wire::selfreg::FocusEvidenceRequest {
                target: wire::selfreg::FocusEvidenceTarget::PendingList {},
            })
            .await
        });
        let Some(Command::Request {
            op, body, reply, ..
        }) = receiver.recv().await
        else {
            panic!("evidence request");
        };
        assert_eq!(op, quartz_protocol::Op::FocusEvidence);
        assert_eq!(body, serde_json::json!({"target":{"kind":"pending_list"}}));
        reply
            .send(Ok(serde_json::json!({"loaded":null})))
            .expect("response");
        assert!(
            send.await
                .expect("task")
                .expect("evidence")
                .loaded
                .is_none()
        );
        assert!(receiver.try_recv().is_err());
    }

    #[tokio::test]
    async fn page_request_sends_one_operation_and_decodes_all_sections() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../quartz-protocol/tests/fixtures/selfreg-page.json"
        ))
        .expect("page fixture");
        let request: wire::selfreg::SelfregPageRequest = serde_json::from_value(
            fixture
                .get("request")
                .expect("request")
                .get("body")
                .expect("body")
                .clone(),
        )
        .expect("request");
        let (commands, mut receiver) = mpsc::channel(4);
        let link = Link { commands };
        let send = tokio::spawn(async move { link.selfreg_page(request).await });
        let Some(Command::Request {
            op, body, reply, ..
        }) = receiver.recv().await
        else {
            panic!("page request")
        };
        assert_eq!(op, quartz_protocol::Op::SelfregPage);
        assert_eq!(
            &body,
            fixture
                .get("request")
                .expect("request")
                .get("body")
                .expect("body")
        );
        reply
            .send(Ok(fixture.get("response").expect("response").clone()))
            .expect("reply");
        let actual = send.await.expect("task").expect("page");
        assert_eq!(
            &serde_json::to_value(actual).expect("response"),
            fixture.get("response").expect("response")
        );
        assert!(receiver.try_recv().is_err(), "one request for the page");
    }
    #[tokio::test]
    async fn request_preserves_uuid_and_expected_version_without_a_pipe() {
        let (commands, mut receiver) = mpsc::channel(4);
        let link = Link { commands };
        let request = wire::selfreg::FocusArchiveRequest {
            request_uuid: "00000000-0000-4000-8000-000000000001".parse().expect("id"),
            expected_version: wire::selfreg::SelfregVersion(7),
            object: "00000000-0000-4000-8000-000000000002".parse().expect("id"),
        };
        let expected = serde_json::to_value(&request).expect("json");
        let send = tokio::spawn(async move { link.focus_archive(request).await });
        let Some(Command::Request {
            op, body, reply, ..
        }) = receiver.recv().await
        else {
            panic!("request")
        };
        assert_eq!(op, quartz_protocol::Op::FocusArchive);
        assert_eq!(body, expected);
        reply.send(Ok(serde_json::json!({"request_uuid":expected.get("request_uuid").expect("request_uuid"),"event_ids":[8],"state_version":8}))).expect("reply");
        assert_eq!(
            send.await.expect("task").expect("receipt").state_version,
            wire::selfreg::SelfregVersion(8)
        );
    }
    #[tokio::test]
    async fn conflict_refreshes_subscription_and_returns_original_error() {
        for kind in [
            quartz_protocol::ErrorKind::VersionConflict {
                expected_version: wire::selfreg::SelfregVersion(1),
                current_version: wire::selfreg::SelfregVersion(2),
            },
            quartz_protocol::ErrorKind::SelfregStale {
                current_version: wire::selfreg::SelfregVersion(2),
            },
        ] {
            let (commands, mut receiver) = mpsc::channel(4);
            let link = Link { commands };
            let send = tokio::spawn(async move {
                link.focus_chains(wire::selfreg::FocusChainsRequest {
                    archived: None,
                    after: None,
                    limit: None,
                })
                .await
            });
            let Some(Command::Request { reply, .. }) = receiver.recv().await else {
                panic!("request")
            };
            reply
                .send(Err(RequestCoreError::Call {
                    source: CallCoreError::Protocol { kind: kind.clone() },
                }))
                .expect("reply");
            for expected in [TopicChange::Unsubscribe, TopicChange::Subscribe] {
                let Some(Command::Topics {
                    change,
                    topics,
                    reply,
                }) = receiver.recv().await
                else {
                    panic!("topics")
                };
                assert_eq!(
                    std::mem::discriminant(&change),
                    std::mem::discriminant(&expected)
                );
                assert_eq!(topics, vec![wire::topic::Topic::Selfreg]);
                reply
                    .send(Ok(quartz_protocol::JsonValue::Null))
                    .expect("reply");
            }
            assert_eq!(
                send.await.expect("task").expect_err("conflict").code(),
                super::super::LoadDataErrorCode::Protocol(kind)
            );
        }
    }

    #[test]
    fn open_review_control_retains_targets_and_wakes_a_hidden_ui() {
        let review = wire::selfreg::SelfregOpenReview::Pending {
            preselect_allow: false,
            object: "00000000-0000-4000-8000-000000000001".parse().expect("id"),
            generation: wire::selfreg::ChainGeneration(2),
            event_uuid: "00000000-0000-4000-8000-000000000002".parse().expect("id"),
            version: wire::selfreg::SelfregVersion(4),
        };
        let event = decode_control(
            quartz_protocol::ControlBody::with_selfreg_review(
                quartz_protocol::ControlOp::UiShow,
                review.clone(),
            )
            .expect("review control"),
        )
        .expect("event");
        assert_eq!(event.window_action(), super::super::WindowAction::Activate);
        let mut gate = crate::prewarm::PrewarmGate::Hidden;
        assert_eq!(gate.receive(&event), crate::prewarm::PrewarmAction::Open);
        assert!(matches!(event,super::super::LinkEvent::OpenReview(target) if target==review));
        let mut invalid = quartz_protocol::ControlBody::with_selfreg_review(
            quartz_protocol::ControlOp::UiShow,
            review,
        )
        .expect("review control");
        *invalid.fields.values_mut().next().expect("review payload") =
            serde_json::json!({"kind":"pending","object":"invalid"});
        assert!(decode_control(invalid).is_err());
    }
    #[test]
    fn subscription_snapshot_is_typed_and_does_not_activate_the_window() {
        let body = serde_json::json!({
            "instance_id": "run1",
            "version": 3,
            "enabled": true,
            "focus": [],
            "policies": [],
            "pending_count": 2,
            "logical_day": {
                "date": "2026-11-29",
                "start_utc_ms": 0,
                "end_utc_ms": 86400000
            }
        });
        let event = decode_snapshot(body).expect("snapshot");
        assert_eq!(event.window_action(), super::super::WindowAction::Observe);
        let super::super::LinkEvent::Selfreg(snapshot) = event else {
            panic!("snapshot event")
        };
        assert_eq!(snapshot.pending_count, 2);
        assert_eq!(snapshot.version, wire::selfreg::SelfregVersion(3));
        assert!(decode_snapshot(quartz_protocol::JsonValue::Null).is_err());
    }
}
