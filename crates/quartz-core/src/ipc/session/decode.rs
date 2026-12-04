//! Decode authenticated requests into domain commands before channel admission.
use super::{Action, body};
use crate::ipc::UiCommand;
use quartz_protocol::{ErrorKind, Op, Request, Role};
use quartz_protocol::{
    browser::BrowserStateRequest,
    browser_hosts::BrowserHostsStatusRequest,
    status::{CoreStatusRequest, CoreStatusResponse, UiFirstFrameRequest, UiHiddenRequest},
    topic::Subscribe,
};

pub(super) fn request(request: Request, role: Role, status: &CoreStatusResponse) -> Action {
    let id = request.id;
    if request.op == Op::Unknown {
        return Action::error(Some(id), ErrorKind::UnknownOp);
    }
    if role.authorize(request.op).is_err() {
        return Action::error(Some(id), ErrorKind::Forbidden);
    }
    macro_rules! decode {
        ($ty:ty) => {
            match serde_json::from_value::<$ty>(request.body) {
                Ok(request) => request,
                Err(_) => return Action::error(Some(id), ErrorKind::BadRequest),
            }
        };
    }
    use crate::core::app::ports::timed::TimedDeadline;
    use crate::core::app::selfreg::calls::{focus, policy, signal};
    use crate::ipc::TimedCommand;
    use crate::ipc::selfreg::IpcCall;
    use crate::persistence::{
        categories::CategoryRequest,
        data::DataRequest,
        dispatch::{AnnotationWrite, WriteRequest},
    };
    use quartz_data::{
        query::{QueryRequest, read::ReadRequest},
        rules::{read::ReadRequest as RuleReadRequest, write::RuleMutation},
    };
    use quartz_protocol::timed::PrivacyModeSetRequest;
    match request.op {
        Op::AppIcon => {
            match serde_json::from_value::<quartz_protocol::app_icon::AppIconRequest>(request.body)
            {
                Ok(request) if request.app_id.0 > 0 => Action::Icon { id, request },
                _ => Action::error(Some(id), ErrorKind::BadRequest),
            }
        }
        Op::TrackingPause => {
            let request = decode!(quartz_protocol::timed::TrackingPauseRequest);
            Action::Timed {
                id,
                command: TimedCommand::Pause(TimedDeadline::UtcMillis(request.until_utc_ms)),
            }
        }
        Op::TrackingResume => {
            let _ = decode!(quartz_protocol::timed::TrackingResumeRequest);
            Action::Timed {
                id,
                command: TimedCommand::Resume,
            }
        }
        Op::TrackingKeepAlive => {
            let request = decode!(quartz_protocol::timed::TrackingKeepAliveRequest);
            Action::Timed {
                id,
                command: TimedCommand::KeepTiming(TimedDeadline::UtcMillis(request.until_utc_ms)),
            }
        }
        Op::PrivacyModeSet => {
            let request = decode!(quartz_protocol::timed::PrivacyModeSetRequest);
            let command = match request {
                PrivacyModeSetRequest::Enable { until_utc_ms } => {
                    TimedCommand::EnablePrivacy(TimedDeadline::UtcMillis(until_utc_ms))
                }
                PrivacyModeSetRequest::Disable => TimedCommand::DisablePrivacy,
            };
            Action::Timed { id, command }
        }
        Op::CoreStatus => {
            if serde_json::from_value::<CoreStatusRequest>(request.body).is_err() {
                return Action::error(Some(id), ErrorKind::BadRequest);
            }
            Action::Reply(Action::respond::<CoreStatusRequest>(id, status.clone()))
        }
        Op::UiHidden => {
            if serde_json::from_value::<UiHiddenRequest>(request.body).is_err() {
                return Action::error(Some(id), ErrorKind::BadRequest);
            }
            Action::Hidden { id }
        }
        Op::UiOpen => {
            let body = decode!(body::UiOpenBody);
            match body.command() {
                Ok(Some(activation)) => Action::Selfreg {
                    id,
                    call: Box::new(IpcCall::Toast(activation)),
                },
                Ok(None) => Action::Ui {
                    id,
                    command: UiCommand::Open,
                },
                Err(error) => Action::Reply(Action::error_response(Some(id), error)),
            }
        }
        Op::UiFirstFrame => {
            let _ = decode!(UiFirstFrameRequest);
            Action::FirstFrame { id }
        }
        Op::Subscribe => {
            let Ok(subscription) = serde_json::from_value::<Subscribe>(request.body) else {
                return Action::error(Some(id), ErrorKind::BadRequest);
            };
            if subscription
                .topics
                .iter()
                .any(|topic| role.authorize_topic(topic).is_err())
            {
                return Action::error(Some(id), ErrorKind::Forbidden);
            }
            Action::Subscribe { id, subscription }
        }
        Op::Unsubscribe => {
            let Ok(subscription) =
                serde_json::from_value::<quartz_protocol::topic::Unsubscribe>(request.body)
            else {
                return Action::error(Some(id), ErrorKind::BadRequest);
            };
            if subscription
                .topics
                .iter()
                .any(|topic| role.authorize_topic(topic).is_err())
            {
                return Action::error(Some(id), ErrorKind::Forbidden);
            }
            Action::Unsubscribe { id, subscription }
        }
        Op::QueryFacts => Action::Query {
            id,
            request: QueryRequest::Facts(decode!(quartz_protocol::query::QueryFactsRequest)),
        },
        Op::QueryDay => Action::Query {
            id,
            request: QueryRequest::Day(decode!(quartz_protocol::query::QueryDayRequest)),
        },
        Op::QueryTimeline => Action::Query {
            id,
            request: QueryRequest::Timeline(decode!(quartz_protocol::query::QueryTimelineRequest)),
        },
        Op::QueryAnnotations => Action::Query {
            id,
            request: QueryRequest::Annotations(decode!(
                quartz_protocol::annotations::QueryAnnotationsRequest
            )),
        },
        Op::QueryPendingAway => Action::Query {
            id,
            request: QueryRequest::PendingAway(decode!(
                quartz_protocol::query::QueryPendingAwayRequest
            )),
        },
        Op::QuerySegmentDetail => Action::Query {
            id,
            request: QueryRequest::SegmentDetail(decode!(
                quartz_protocol::query::QuerySegmentDetailRequest
            )),
        },
        Op::QueryUnclassified => Action::Query {
            id,
            request: QueryRequest::Unclassified(decode!(
                quartz_protocol::query::QueryUnclassifiedRequest
            )),
        },
        Op::QueryRange => Action::Query {
            id,
            request: QueryRequest::Range(decode!(quartz_protocol::query::QueryRangeRequest)),
        },
        Op::QueryEntityDetail => Action::Query {
            id,
            request: QueryRequest::EntityDetail(decode!(
                quartz_protocol::query::QueryEntityDetailRequest
            )),
        },
        Op::RuleSetsTree => Action::Rules {
            id,
            request: RuleReadRequest::Tree(decode!(quartz_protocol::rules::RuleSetsTreeRequest)),
        },
        Op::RuleSetsGet => Action::Rules {
            id,
            request: RuleReadRequest::Get(decode!(quartz_protocol::rules::RuleSetsGetRequest)),
        },
        Op::RulesTextExport => Action::Rules {
            id,
            request: RuleReadRequest::Export(decode!(
                quartz_protocol::rules::RulesTextExportRequest
            )),
        },
        Op::CategoriesList => Action::Read {
            id,
            request: ReadRequest::Categories(decode!(
                quartz_protocol::categories::CategoriesListRequest
            )),
        },
        Op::RulesTextValidate => Action::Read {
            id,
            request: ReadRequest::RuleValidation(decode!(
                quartz_protocol::rules::RulesTextValidateRequest
            )),
        },
        Op::SettingsGet => {
            let _ = decode!(quartz_protocol::settings::SettingsGetRequest);
            Action::Read {
                id,
                request: ReadRequest::SettingsGet,
            }
        }
        Op::DataInfo => {
            let _ = decode!(quartz_protocol::data::DataInfoRequest);
            Action::Read {
                id,
                request: ReadRequest::DataInfo,
            }
        }
        Op::RulesPreview => {
            let request = decode!(quartz_protocol::rules::RulesPreviewRequest);
            match request.try_into() {
                Ok(request) => Action::Preview { id, request },
                Err(error) => Action::Reply(Action::error_response(Some(id), error)),
            }
        }
        Op::SettingsSet => {
            let body = decode!(body::SettingsBody);
            match body.request(role) {
                Ok(request) => Action::Write {
                    id,
                    request: WriteRequest::SettingsSet(request),
                },
                Err(error) => Action::Reply(Action::error_response(Some(id), error)),
            }
        }
        Op::RulesTextImport => Action::Write {
            id,
            request: WriteRequest::Rules(RuleMutation::Import(decode!(
                quartz_protocol::rules::RuleSetsEditRequest
            ))),
        },
        Op::RuleSetsEdit => Action::Write {
            id,
            request: WriteRequest::Rules(RuleMutation::Edit(decode!(
                quartz_protocol::rules::RuleSetsEditRequest
            ))),
        },
        Op::RuleSetsSetEnabled => Action::Write {
            id,
            request: WriteRequest::Rules(RuleMutation::SetEnabled(decode!(
                quartz_protocol::rules::RuleSetsSetEnabledRequest
            ))),
        },
        Op::RuleSetsDelete => Action::Write {
            id,
            request: WriteRequest::Rules(RuleMutation::Delete(decode!(
                quartz_protocol::rules::RuleSetsDeleteRequest
            ))),
        },
        Op::CategoriesCreate => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryRequest::Create(decode!(
                quartz_protocol::categories::CategoriesCreateRequest
            ))),
        },
        Op::CategoriesUpdate => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryRequest::Update(decode!(
                quartz_protocol::categories::CategoriesUpdateRequest
            ))),
        },
        Op::CategoriesArchive => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryRequest::Archive(decode!(
                quartz_protocol::categories::CategoriesArchiveRequest
            ))),
        },
        Op::CategoriesReorder => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryRequest::Reorder(decode!(
                quartz_protocol::categories::CategoriesReorderRequest
            ))),
        },
        Op::AnnotationsCreate => Action::Write {
            id,
            request: WriteRequest::Annotations(AnnotationWrite::Create(decode!(
                quartz_protocol::annotations::AnnotationsCreateRequest
            ))),
        },
        Op::AnnotationsUpdate => Action::Write {
            id,
            request: WriteRequest::Annotations(AnnotationWrite::Update(decode!(
                quartz_protocol::annotations::AnnotationsUpdateRequest
            ))),
        },
        Op::AnnotationsDelete => Action::Write {
            id,
            request: WriteRequest::Annotations(AnnotationWrite::Delete(decode!(
                quartz_protocol::annotations::AnnotationsDeleteRequest
            ))),
        },
        Op::DataBackup => {
            let _ = decode!(quartz_protocol::data::DataBackupRequest);
            Action::Write {
                id,
                request: WriteRequest::Data(DataRequest::Backup),
            }
        }
        Op::DataCompact => {
            let _ = decode!(quartz_protocol::data::DataCompactRequest);
            Action::Write {
                id,
                request: WriteRequest::Data(DataRequest::Compact),
            }
        }
        Op::DataDeleteSubject => Action::Write {
            id,
            request: WriteRequest::Data(DataRequest::DeleteSubject(decode!(
                quartz_protocol::data::DataDeleteSubjectRequest
            ))),
        },
        Op::DataDeleteRange => Action::Write {
            id,
            request: WriteRequest::Data(DataRequest::DeleteRange(decode!(
                quartz_protocol::data::DataDeleteRangeRequest
            ))),
        },
        Op::SelfregPage => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Page(
                decode!(quartz_protocol::selfreg::SelfregPageRequest),
            ))),
        },
        Op::FocusChains => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Chains(
                decode!(quartz_protocol::selfreg::FocusChainsRequest),
            ))),
        },
        Op::FocusEvidence => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Evidence(
                decode!(quartz_protocol::selfreg::FocusEvidenceRequest),
            ))),
        },
        Op::FocusGet => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Get(
                decode!(quartz_protocol::selfreg::FocusGetRequest),
            ))),
        },
        Op::FocusHistory => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(
                crate::ipc::selfreg::ReadRequest::FocusHistory(decode!(
                    quartz_protocol::selfreg::FocusHistoryRequest
                )),
            )),
        },
        Op::PolicyLibrary => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Library(
                decode!(quartz_protocol::selfreg::PolicyLibraryRequest),
            ))),
        },
        Op::PolicyTree => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Tree(
                decode!(quartz_protocol::selfreg::PolicyTreeRequest),
            ))),
        },
        Op::PolicyHistory => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(
                crate::ipc::selfreg::ReadRequest::PolicyHistory(decode!(
                    quartz_protocol::selfreg::PolicyHistoryRequest
                )),
            )),
        },
        Op::PolicyReview => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Review(
                decode!(quartz_protocol::selfreg::PolicyReviewRequest),
            ))),
        },
        Op::PolicyPreviewExtinguish => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Preview(
                decode!(quartz_protocol::selfreg::PolicyPreviewExtinguishRequest),
            ))),
        },
        Op::SignalSourcesList => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Sources(
                decode!(quartz_protocol::selfreg::SignalSourcesListRequest),
            ))),
        },
        Op::FocusSaveChain => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Save(decode!(
                quartz_protocol::selfreg::FocusSaveChainRequest
            )))),
        },
        Op::FocusCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Create(decode!(
                quartz_protocol::selfreg::FocusCreateRequest
            )))),
        },
        Op::FocusUpdate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Update(decode!(
                quartz_protocol::selfreg::FocusUpdateRequest
            )))),
        },
        Op::FocusArchive => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Archive(decode!(
                quartz_protocol::selfreg::FocusArchiveRequest
            )))),
        },
        Op::FocusStart => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Start(decode!(
                quartz_protocol::selfreg::FocusStartRequest
            )))),
        },
        Op::FocusReserve => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Reserve(decode!(
                quartz_protocol::selfreg::FocusReserveRequest
            )))),
        },
        Op::FocusImmediate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Immediate(decode!(
                quartz_protocol::selfreg::FocusImmediateRequest
            )))),
        },
        Op::FocusComplete => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Complete(decode!(
                quartz_protocol::selfreg::FocusCompleteRequest
            )))),
        },
        Op::FocusAbandon => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Abandon(decode!(
                quartz_protocol::selfreg::FocusAbandonRequest
            )))),
        },
        Op::FocusReport => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Report(decode!(
                quartz_protocol::selfreg::FocusReportRequest
            )))),
        },
        Op::FocusJudgeFail => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::JudgeFail(decode!(
                quartz_protocol::selfreg::FocusJudgeFailRequest
            )))),
        },
        Op::FocusJudgeAllow => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::JudgeAllow(decode!(
                quartz_protocol::selfreg::FocusJudgeAllowRequest
            )))),
        },
        Op::PolicyCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Create(decode!(
                quartz_protocol::selfreg::PolicyCreateRequest
            )))),
        },
        Op::PolicyUpdate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Update(decode!(
                quartz_protocol::selfreg::PolicyUpdateRequest
            )))),
        },
        Op::PolicyArchive => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Archive(decode!(
                quartz_protocol::selfreg::PolicyArchiveRequest
            )))),
        },
        Op::PolicyGroupCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::GroupCreate(decode!(
                quartz_protocol::selfreg::PolicyGroupCreateRequest
            )))),
        },
        Op::PolicyGroupRelightMember => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::GroupRelightMember(
                decode!(quartz_protocol::selfreg::PolicyGroupRelightMemberRequest),
            ))),
        },
        Op::PolicyStrengthen => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Strengthen(decode!(
                quartz_protocol::selfreg::PolicyStrengthenRequest
            )))),
        },
        Op::PolicyFreeze => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Freeze(decode!(
                quartz_protocol::selfreg::PolicyFreezeRequest
            )))),
        },
        Op::PolicyUnfreeze => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Unfreeze(decode!(
                quartz_protocol::selfreg::PolicyUnfreezeRequest
            )))),
        },
        Op::PolicyLight => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Light(decode!(
                quartz_protocol::selfreg::PolicyLightRequest
            )))),
        },
        Op::PolicyExtinguish => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Extinguish(decode!(
                quartz_protocol::selfreg::PolicyExtinguishRequest
            )))),
        },
        Op::PolicySettle => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Settle(decode!(
                quartz_protocol::selfreg::PolicySettleRequest
            )))),
        },
        Op::FocusPreviewAllow => Action::Selfreg {
            id,
            call: Box::new(IpcCall::FocusPreview(decode!(
                quartz_protocol::selfreg::FocusPreviewAllowRequest
            ))),
        },
        Op::PolicyEvaluate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::PolicyEvaluate(decode!(
                quartz_protocol::selfreg::PolicyEvaluateRequest
            ))),
        },
        Op::SignalSourcesCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Create(decode!(
                    quartz_protocol::selfreg::SignalSourcesCreateRequest
                )),
            ))),
        },
        Op::SignalSourcesUpdate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Update(decode!(
                    quartz_protocol::selfreg::SignalSourcesUpdateRequest
                )),
            ))),
        },
        Op::SignalSourcesRotate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Rotate(decode!(
                    quartz_protocol::selfreg::SignalSourcesRotateRequest
                )),
            ))),
        },
        Op::SignalSourcesDelete => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Delete(decode!(
                    quartz_protocol::selfreg::SignalSourcesDeleteRequest
                )),
            ))),
        },
        Op::SignalStart
        | Op::SignalReserve
        | Op::SignalImmediate
        | Op::SignalReport
        | Op::SignalPolicyEvidence
        | Op::SignalHeartbeat => {
            let envelope = match serde_json::from_value(request.body) {
                Ok(envelope) => envelope,
                Err(_) => return Action::error(Some(id), ErrorKind::SignalRejected),
            };
            Action::Selfreg {
                id,
                call: Box::new(IpcCall::External(signal::Request::Signal {
                    op: request.op,
                    envelope,
                })),
            }
        }
        Op::BrowserState => {
            let Ok(state) = serde_json::from_value::<BrowserStateRequest>(request.body) else {
                return Action::error(Some(id), ErrorKind::BadRequest);
            };
            Action::BrowserState { id, state }
        }
        Op::BrowserHostsStatus => {
            if serde_json::from_value::<BrowserHostsStatusRequest>(request.body).is_err() {
                return Action::error(Some(id), ErrorKind::BadRequest);
            }
            Action::BrowserHostsStatus { id }
        }
        Op::Hello => Action::error(Some(id), ErrorKind::BadRequest),
        _ => Action::error(Some(id), ErrorKind::UnknownOp),
    }
}
