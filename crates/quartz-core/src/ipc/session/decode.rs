//! Decode authenticated requests into domain commands before channel admission.
use super::{Action, body};
use quartz_protocol::{ErrorKind, Op, Request, Role};
use quartz_schema::status::CoreStatusResponse;

macro_rules! decode {
    ($request:ident, $ty:ty) => {
        match serde_json::from_value::<$ty>($request.body) {
            Ok(request) => request,
            Err(_) => return Action::error(Some($request.id), ErrorKind::BadRequest),
        }
    };
}

pub(super) fn request(request: Request, role: Role, status: &CoreStatusResponse) -> Action {
    let id = request.id;
    if request.op == Op::Unknown {
        return Action::error(Some(id), ErrorKind::UnknownOp);
    }
    if role.authorize(request.op).is_err() {
        return Action::error(Some(id), ErrorKind::Forbidden);
    }
    match request.op {
        Op::QueryFacts
        | Op::QueryDay
        | Op::QueryTimeline
        | Op::QueryAnnotations
        | Op::QueryPendingAway
        | Op::QuerySegmentDetail
        | Op::QueryUnclassified
        | Op::QueryRange
        | Op::QueryEntityDetail
        | Op::AnnotationsCreate
        | Op::AnnotationsUpdate
        | Op::AnnotationsDelete => query(request),
        Op::RuleSetsTree
        | Op::RuleSetsGet
        | Op::RulesTextExport
        | Op::CategoriesList
        | Op::RulesTextValidate
        | Op::RulesPreview
        | Op::RulesTextImport
        | Op::RuleSetsEdit
        | Op::RuleSetsSetEnabled
        | Op::RuleSetsDelete
        | Op::CategoriesCreate
        | Op::CategoriesUpdate
        | Op::CategoriesArchive
        | Op::CategoriesReorder => rules_categories(request),
        Op::SelfregPage
        | Op::FocusChains
        | Op::FocusEvidence
        | Op::FocusGet
        | Op::FocusHistory
        | Op::PolicyLibrary
        | Op::PolicyTree
        | Op::PolicyHistory
        | Op::PolicyReview
        | Op::PolicyPreviewExtinguish
        | Op::SignalSourcesList
        | Op::FocusSaveChain
        | Op::FocusCreate
        | Op::FocusUpdate
        | Op::FocusArchive
        | Op::FocusStart
        | Op::FocusReserve
        | Op::FocusImmediate
        | Op::FocusComplete
        | Op::FocusAbandon
        | Op::FocusReport
        | Op::FocusJudgeFail
        | Op::FocusJudgeAllow
        | Op::PolicyCreate
        | Op::PolicyUpdate
        | Op::PolicyArchive
        | Op::PolicyGroupCreate
        | Op::PolicyGroupRelightMember
        | Op::PolicyStrengthen
        | Op::PolicyFreeze
        | Op::PolicyUnfreeze
        | Op::PolicyLight
        | Op::PolicyExtinguish
        | Op::PolicySettle
        | Op::FocusPreviewAllow
        | Op::PolicyEvaluate
        | Op::SignalSourcesCreate
        | Op::SignalSourcesUpdate
        | Op::SignalSourcesRotate
        | Op::SignalSourcesDelete
        | Op::SignalStart
        | Op::SignalReserve
        | Op::SignalImmediate
        | Op::SignalReport
        | Op::SignalPolicyEvidence
        | Op::SignalHeartbeat => selfreg(request),
        Op::TrackingPause
        | Op::TrackingResume
        | Op::TrackingKeepAlive
        | Op::PrivacyModeSet
        | Op::SettingsGet
        | Op::DataInfo
        | Op::SettingsSet
        | Op::DataBackup
        | Op::DataCompact
        | Op::DataDeleteSubject
        | Op::DataDeleteRange => settings_tracking_data(request, role),
        Op::AppIcon
        | Op::CoreStatus
        | Op::UiHidden
        | Op::UiOpen
        | Op::UiFirstFrame
        | Op::Subscribe
        | Op::Unsubscribe
        | Op::BrowserState
        | Op::BrowserHostsStatus => control_browser(request, role, status),
        Op::Hello => Action::error(Some(id), ErrorKind::BadRequest),
        Op::Unknown => Action::error(Some(id), ErrorKind::UnknownOp),
    }
}

fn query(request: Request) -> Action {
    use crate::persistence::dispatch::{AnnotationWrite, WriteRequest};
    use quartz_data::query::QueryRequest;
    let id = request.id;
    match request.op {
        Op::QueryFacts => Action::Query {
            id,
            request: QueryRequest::Facts(decode!(request, quartz_schema::query::QueryFactsRequest)),
        },
        Op::QueryDay => Action::Query {
            id,
            request: QueryRequest::Day(decode!(request, quartz_schema::query::QueryDayRequest)),
        },
        Op::QueryTimeline => Action::Query {
            id,
            request: QueryRequest::Timeline(decode!(
                request,
                quartz_schema::query::QueryTimelineRequest
            )),
        },
        Op::QueryAnnotations => Action::Query {
            id,
            request: QueryRequest::Annotations(decode!(
                request,
                quartz_schema::annotations::QueryAnnotationsRequest
            )),
        },
        Op::QueryPendingAway => Action::Query {
            id,
            request: QueryRequest::PendingAway(decode!(
                request,
                quartz_schema::query::QueryPendingAwayRequest
            )),
        },
        Op::QuerySegmentDetail => Action::Query {
            id,
            request: QueryRequest::SegmentDetail(decode!(
                request,
                quartz_schema::query::QuerySegmentDetailRequest
            )),
        },
        Op::QueryUnclassified => Action::Query {
            id,
            request: QueryRequest::Unclassified(decode!(
                request,
                quartz_schema::query::QueryUnclassifiedRequest
            )),
        },
        Op::QueryRange => Action::Query {
            id,
            request: QueryRequest::Range(decode!(request, quartz_schema::query::QueryRangeRequest)),
        },
        Op::QueryEntityDetail => Action::Query {
            id,
            request: QueryRequest::EntityDetail(decode!(
                request,
                quartz_schema::query::QueryEntityDetailRequest
            )),
        },
        Op::AnnotationsCreate => Action::Write {
            id,
            request: WriteRequest::Annotations(AnnotationWrite::Create(decode!(
                request,
                quartz_schema::annotations::AnnotationsCreateRequest
            ))),
        },
        Op::AnnotationsUpdate => Action::Write {
            id,
            request: WriteRequest::Annotations(AnnotationWrite::Update(decode!(
                request,
                quartz_schema::annotations::AnnotationsUpdateRequest
            ))),
        },
        Op::AnnotationsDelete => Action::Write {
            id,
            request: WriteRequest::Annotations(AnnotationWrite::Delete(decode!(
                request,
                quartz_schema::annotations::AnnotationsDeleteRequest
            ))),
        },
        _ => Action::error(Some(id), ErrorKind::UnknownOp),
    }
}

fn rules_categories(request: Request) -> Action {
    use crate::persistence::dispatch::WriteRequest;
    use quartz_data::{
        query::read::ReadRequest,
        rules::{read::ReadRequest as RuleReadRequest, write::RuleMutation},
        store::CategoryMutation,
    };
    let id = request.id;
    match request.op {
        Op::RuleSetsTree => Action::Rules {
            id,
            request: RuleReadRequest::Tree(decode!(
                request,
                quartz_schema::rules::RuleSetsTreeRequest
            )),
        },
        Op::RuleSetsGet => Action::Rules {
            id,
            request: RuleReadRequest::Get(decode!(
                request,
                quartz_schema::rules::RuleSetsGetRequest
            )),
        },
        Op::RulesTextExport => Action::Rules {
            id,
            request: RuleReadRequest::Export(decode!(
                request,
                quartz_schema::rules::RulesTextExportRequest
            )),
        },
        Op::CategoriesList => Action::Read {
            id,
            request: ReadRequest::Categories(decode!(
                request,
                quartz_schema::categories::CategoriesListRequest
            )),
        },
        Op::RulesTextValidate => Action::Read {
            id,
            request: ReadRequest::RuleValidation(decode!(
                request,
                quartz_schema::rules::RulesTextValidateRequest
            )),
        },
        Op::RulesPreview => {
            let request = decode!(request, quartz_schema::rules::RulesPreviewRequest);
            match request
                .try_into()
                .map_err(crate::persistence::data_error::data_error)
            {
                Ok(request) => Action::Preview { id, request },
                Err(error) => Action::Reply(Action::error_response(Some(id), error)),
            }
        }
        Op::RulesTextImport => Action::Write {
            id,
            request: WriteRequest::Rules(
                RuleMutation::Import(decode!(request, quartz_schema::rules::RuleSetsEditRequest))
                    .into(),
            ),
        },
        Op::RuleSetsEdit => Action::Write {
            id,
            request: WriteRequest::Rules(
                RuleMutation::Edit(decode!(request, quartz_schema::rules::RuleSetsEditRequest))
                    .into(),
            ),
        },
        Op::RuleSetsSetEnabled => Action::Write {
            id,
            request: WriteRequest::Rules(
                RuleMutation::SetEnabled(decode!(
                    request,
                    quartz_schema::rules::RuleSetsSetEnabledRequest
                ))
                .into(),
            ),
        },
        Op::RuleSetsDelete => Action::Write {
            id,
            request: WriteRequest::Rules(
                RuleMutation::Delete(decode!(
                    request,
                    quartz_schema::rules::RuleSetsDeleteRequest
                ))
                .into(),
            ),
        },
        Op::CategoriesCreate => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryMutation::Create(decode!(
                request,
                quartz_schema::categories::CategoriesCreateRequest
            ))),
        },
        Op::CategoriesUpdate => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryMutation::Update(decode!(
                request,
                quartz_schema::categories::CategoriesUpdateRequest
            ))),
        },
        Op::CategoriesArchive => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryMutation::Archive(decode!(
                request,
                quartz_schema::categories::CategoriesArchiveRequest
            ))),
        },
        Op::CategoriesReorder => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryMutation::Reorder(decode!(
                request,
                quartz_schema::categories::CategoriesReorderRequest
            ))),
        },
        _ => Action::error(Some(id), ErrorKind::UnknownOp),
    }
}

fn selfreg(request: Request) -> Action {
    use crate::core::app::selfreg::calls::{focus, policy, signal};
    use crate::ipc::selfreg::IpcCall;
    let id = request.id;
    match request.op {
        Op::SelfregPage => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Page(
                decode!(request, quartz_schema::selfreg::SelfregPageRequest),
            ))),
        },
        Op::FocusChains => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Chains(
                decode!(request, quartz_schema::selfreg::FocusChainsRequest),
            ))),
        },
        Op::FocusEvidence => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Evidence(
                decode!(request, quartz_schema::selfreg::FocusEvidenceRequest),
            ))),
        },
        Op::FocusGet => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Get(
                decode!(request, quartz_schema::selfreg::FocusGetRequest),
            ))),
        },
        Op::FocusHistory => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(
                crate::ipc::selfreg::ReadRequest::FocusHistory(decode!(
                    request,
                    quartz_schema::selfreg::FocusHistoryRequest
                )),
            )),
        },
        Op::PolicyLibrary => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Library(
                decode!(request, quartz_schema::selfreg::PolicyLibraryRequest),
            ))),
        },
        Op::PolicyTree => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Tree(
                decode!(request, quartz_schema::selfreg::PolicyTreeRequest),
            ))),
        },
        Op::PolicyHistory => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(
                crate::ipc::selfreg::ReadRequest::PolicyHistory(decode!(
                    request,
                    quartz_schema::selfreg::PolicyHistoryRequest
                )),
            )),
        },
        Op::PolicyReview => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Review(
                decode!(request, quartz_schema::selfreg::PolicyReviewRequest),
            ))),
        },
        Op::PolicyPreviewExtinguish => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Preview(
                decode!(
                    request,
                    quartz_schema::selfreg::PolicyPreviewExtinguishRequest
                ),
            ))),
        },
        Op::SignalSourcesList => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Sources(
                decode!(request, quartz_schema::selfreg::SignalSourcesListRequest),
            ))),
        },
        Op::FocusSaveChain => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Save(decode!(
                request,
                quartz_schema::selfreg::FocusSaveChainRequest
            )))),
        },
        Op::FocusCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Create(decode!(
                request,
                quartz_schema::selfreg::FocusCreateRequest
            )))),
        },
        Op::FocusUpdate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Update(decode!(
                request,
                quartz_schema::selfreg::FocusUpdateRequest
            )))),
        },
        Op::FocusArchive => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Archive(decode!(
                request,
                quartz_schema::selfreg::FocusArchiveRequest
            )))),
        },
        Op::FocusStart => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Start(decode!(
                request,
                quartz_schema::selfreg::FocusStartRequest
            )))),
        },
        Op::FocusReserve => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Reserve(decode!(
                request,
                quartz_schema::selfreg::FocusReserveRequest
            )))),
        },
        Op::FocusImmediate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Immediate(decode!(
                request,
                quartz_schema::selfreg::FocusImmediateRequest
            )))),
        },
        Op::FocusComplete => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Complete(decode!(
                request,
                quartz_schema::selfreg::FocusCompleteRequest
            )))),
        },
        Op::FocusAbandon => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Abandon(decode!(
                request,
                quartz_schema::selfreg::FocusAbandonRequest
            )))),
        },
        Op::FocusReport => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Report(decode!(
                request,
                quartz_schema::selfreg::FocusReportRequest
            )))),
        },
        Op::FocusJudgeFail => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::JudgeFail(decode!(
                request,
                quartz_schema::selfreg::FocusJudgeFailRequest
            )))),
        },
        Op::FocusJudgeAllow => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::JudgeAllow(decode!(
                request,
                quartz_schema::selfreg::FocusJudgeAllowRequest
            )))),
        },
        Op::PolicyCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Create(decode!(
                request,
                quartz_schema::selfreg::PolicyCreateRequest
            )))),
        },
        Op::PolicyUpdate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Update(decode!(
                request,
                quartz_schema::selfreg::PolicyUpdateRequest
            )))),
        },
        Op::PolicyArchive => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Archive(decode!(
                request,
                quartz_schema::selfreg::PolicyArchiveRequest
            )))),
        },
        Op::PolicyGroupCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::GroupCreate(decode!(
                request,
                quartz_schema::selfreg::PolicyGroupCreateRequest
            )))),
        },
        Op::PolicyGroupRelightMember => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::GroupRelightMember(
                decode!(
                    request,
                    quartz_schema::selfreg::PolicyGroupRelightMemberRequest
                ),
            ))),
        },
        Op::PolicyStrengthen => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Strengthen(decode!(
                request,
                quartz_schema::selfreg::PolicyStrengthenRequest
            )))),
        },
        Op::PolicyFreeze => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Freeze(decode!(
                request,
                quartz_schema::selfreg::PolicyFreezeRequest
            )))),
        },
        Op::PolicyUnfreeze => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Unfreeze(decode!(
                request,
                quartz_schema::selfreg::PolicyUnfreezeRequest
            )))),
        },
        Op::PolicyLight => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Light(decode!(
                request,
                quartz_schema::selfreg::PolicyLightRequest
            )))),
        },
        Op::PolicyExtinguish => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Extinguish(decode!(
                request,
                quartz_schema::selfreg::PolicyExtinguishRequest
            )))),
        },
        Op::PolicySettle => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Settle(decode!(
                request,
                quartz_schema::selfreg::PolicySettleRequest
            )))),
        },
        Op::FocusPreviewAllow => Action::Selfreg {
            id,
            call: Box::new(IpcCall::FocusPreview(decode!(
                request,
                quartz_schema::selfreg::FocusPreviewAllowRequest
            ))),
        },
        Op::PolicyEvaluate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::PolicyEvaluate(decode!(
                request,
                quartz_schema::selfreg::PolicyEvaluateRequest
            ))),
        },
        Op::SignalSourcesCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Create(decode!(
                    request,
                    quartz_schema::selfreg::SignalSourcesCreateRequest
                )),
            ))),
        },
        Op::SignalSourcesUpdate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Update(decode!(
                    request,
                    quartz_schema::selfreg::SignalSourcesUpdateRequest
                )),
            ))),
        },
        Op::SignalSourcesRotate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Rotate(decode!(
                    request,
                    quartz_schema::selfreg::SignalSourcesRotateRequest
                )),
            ))),
        },
        Op::SignalSourcesDelete => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Delete(decode!(
                    request,
                    quartz_schema::selfreg::SignalSourcesDeleteRequest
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
        _ => Action::error(Some(id), ErrorKind::UnknownOp),
    }
}

fn settings_tracking_data(request: Request, role: Role) -> Action {
    use crate::core::app::ports::timed::TimedDeadline;
    use crate::ipc::TimedCommand;
    use crate::persistence::{data::DataRequest, dispatch::WriteRequest};
    use quartz_data::query::read::ReadRequest;
    use quartz_schema::timed::PrivacyModeSetRequest;
    let id = request.id;
    match request.op {
        Op::TrackingPause => {
            let request = decode!(request, quartz_schema::timed::TrackingPauseRequest);
            Action::Timed {
                id,
                command: TimedCommand::Pause(TimedDeadline::UtcMillis(request.until_utc_ms)),
            }
        }
        Op::TrackingResume => {
            let _ = decode!(request, quartz_schema::timed::TrackingResumeRequest);
            Action::Timed {
                id,
                command: TimedCommand::Resume,
            }
        }
        Op::TrackingKeepAlive => {
            let request = decode!(request, quartz_schema::timed::TrackingKeepAliveRequest);
            Action::Timed {
                id,
                command: TimedCommand::KeepTiming(TimedDeadline::UtcMillis(request.until_utc_ms)),
            }
        }
        Op::PrivacyModeSet => {
            let request = decode!(request, quartz_schema::timed::PrivacyModeSetRequest);
            let command = match request {
                PrivacyModeSetRequest::Enable { until_utc_ms } => {
                    TimedCommand::EnablePrivacy(TimedDeadline::UtcMillis(until_utc_ms))
                }
                PrivacyModeSetRequest::Disable => TimedCommand::DisablePrivacy,
            };
            Action::Timed { id, command }
        }
        Op::SettingsGet => {
            let _ = decode!(request, quartz_schema::settings::SettingsGetRequest);
            Action::Read {
                id,
                request: ReadRequest::SettingsGet,
            }
        }
        Op::DataInfo => {
            let _ = decode!(request, quartz_schema::data::DataInfoRequest);
            Action::Read {
                id,
                request: ReadRequest::DataInfo,
            }
        }
        Op::SettingsSet => {
            let body = decode!(request, body::SettingsBody);
            match body.request(role) {
                Ok(request) => Action::Write {
                    id,
                    request: WriteRequest::SettingsSet(request),
                },
                Err(error) => Action::Reply(Action::error_response(Some(id), error)),
            }
        }
        Op::DataBackup => {
            let _ = decode!(request, quartz_schema::data::DataBackupRequest);
            Action::Write {
                id,
                request: WriteRequest::Data(DataRequest::Backup),
            }
        }
        Op::DataCompact => {
            let _ = decode!(request, quartz_schema::data::DataCompactRequest);
            Action::Write {
                id,
                request: WriteRequest::Data(DataRequest::Compact),
            }
        }
        Op::DataDeleteSubject => Action::Write {
            id,
            request: WriteRequest::Data(DataRequest::DeleteSubject(decode!(
                request,
                quartz_schema::data::DataDeleteSubjectRequest
            ))),
        },
        Op::DataDeleteRange => Action::Write {
            id,
            request: WriteRequest::Data(DataRequest::DeleteRange(decode!(
                request,
                quartz_schema::data::DataDeleteRangeRequest
            ))),
        },
        _ => Action::error(Some(id), ErrorKind::UnknownOp),
    }
}

fn control_browser(request: Request, role: Role, status: &CoreStatusResponse) -> Action {
    use crate::ipc::{UiCommand, selfreg::IpcCall};
    use quartz_schema::{
        browser::BrowserStateRequest,
        browser_hosts::BrowserHostsStatusRequest,
        status::{CoreStatusRequest, UiFirstFrameRequest, UiHiddenRequest},
        topic::Subscribe,
    };
    let id = request.id;
    match request.op {
        Op::AppIcon => {
            match serde_json::from_value::<quartz_schema::app_icon::AppIconRequest>(request.body) {
                Ok(request) if request.app_id.0 > 0 => Action::Icon { id, request },
                _ => Action::error(Some(id), ErrorKind::BadRequest),
            }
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
            let body = decode!(request, body::UiOpenBody);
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
            let _ = decode!(request, UiFirstFrameRequest);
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
                serde_json::from_value::<quartz_schema::topic::Unsubscribe>(request.body)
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
        _ => Action::error(Some(id), ErrorKind::UnknownOp),
    }
}
