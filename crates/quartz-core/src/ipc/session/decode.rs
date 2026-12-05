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

macro_rules! operation_families {
    ($( $family:ident($ty:ident) { $($op:ident),+ $(,)? } )+) => {
        enum DecodedOp {
            $( $family($ty), )+
            Hello,
            Unknown,
        }

        $( enum $ty { $( $op, )+ } )+

        impl From<Op> for DecodedOp {
            fn from(op: Op) -> Self {
                match op {
                    $( $( Op::$op => Self::$family($ty::$op), )+ )+
                    Op::Hello => Self::Hello,
                    Op::Unknown => Self::Unknown,
                }
            }
        }

        #[cfg(test)]
        const ALL_OPS: &[Op] = &[Op::Hello, $( $( Op::$op, )+ )+ Op::Unknown];
    };
}

operation_families! {
    Query(QueryOp) {
        QueryFacts,
        QueryDay,
        QueryTimeline,
        QueryAnnotations,
        QueryPendingAway,
        QuerySegmentDetail,
        QueryUnclassified,
        QueryRange,
        QueryEntityDetail,
        AnnotationsCreate,
        AnnotationsUpdate,
        AnnotationsDelete,
    }
    RulesCategories(RulesCategoriesOp) {
        RuleSetsTree,
        RuleSetsGet,
        RulesTextExport,
        CategoriesList,
        RulesTextValidate,
        RulesPreview,
        RulesTextImport,
        RuleSetsEdit,
        RuleSetsSetEnabled,
        RuleSetsDelete,
        CategoriesCreate,
        CategoriesUpdate,
        CategoriesArchive,
        CategoriesReorder,
    }
    Selfreg(SelfregOp) {
        SelfregPage,
        FocusChains,
        FocusEvidence,
        FocusGet,
        FocusHistory,
        PolicyLibrary,
        PolicyTree,
        PolicyHistory,
        PolicyReview,
        PolicyPreviewExtinguish,
        SignalSourcesList,
        FocusSaveChain,
        FocusCreate,
        FocusUpdate,
        FocusArchive,
        FocusStart,
        FocusReserve,
        FocusImmediate,
        FocusComplete,
        FocusAbandon,
        FocusReport,
        FocusJudgeFail,
        FocusJudgeAllow,
        PolicyCreate,
        PolicyUpdate,
        PolicyArchive,
        PolicyGroupCreate,
        PolicyGroupRelightMember,
        PolicyStrengthen,
        PolicyFreeze,
        PolicyUnfreeze,
        PolicyLight,
        PolicyExtinguish,
        PolicySettle,
        FocusPreviewAllow,
        PolicyEvaluate,
        SignalSourcesCreate,
        SignalSourcesUpdate,
        SignalSourcesRotate,
        SignalSourcesDelete,
        SignalStart,
        SignalReserve,
        SignalImmediate,
        SignalReport,
        SignalPolicyEvidence,
        SignalHeartbeat,
    }
    SettingsTrackingData(SettingsTrackingDataOp) {
        TrackingPause,
        TrackingResume,
        TrackingKeepAlive,
        PrivacyModeSet,
        SettingsGet,
        DataInfo,
        SettingsSet,
        DataBackup,
        DataCompact,
        DataDeleteSubject,
        DataDeleteRange,
    }
    ControlBrowser(ControlBrowserOp) {
        AppIcon,
        CoreStatus,
        UiHidden,
        UiOpen,
        UiFirstFrame,
        Subscribe,
        Unsubscribe,
        BrowserState,
        BrowserHostsStatus,
    }
}

pub(super) fn request(request: Request, role: Role, status: &CoreStatusResponse) -> Action {
    let id = request.id;
    if request.op == Op::Unknown {
        return Action::error(Some(id), ErrorKind::UnknownOp);
    }
    if role.authorize(request.op).is_err() {
        return Action::error(Some(id), ErrorKind::Forbidden);
    }
    match DecodedOp::from(request.op) {
        DecodedOp::Query(op) => query(op, request),
        DecodedOp::RulesCategories(op) => rules_categories(op, request),
        DecodedOp::Selfreg(op) => selfreg(op, request),
        DecodedOp::SettingsTrackingData(op) => settings_tracking_data(op, request, role),
        DecodedOp::ControlBrowser(op) => control_browser(op, request, role, status),
        DecodedOp::Hello => Action::error(Some(id), ErrorKind::BadRequest),
        DecodedOp::Unknown => Action::error(Some(id), ErrorKind::UnknownOp),
    }
}

fn query(op: QueryOp, request: Request) -> Action {
    use crate::persistence::dispatch::{AnnotationWrite, WriteRequest};
    use quartz_data::query::QueryRequest;
    let id = request.id;
    match op {
        QueryOp::QueryFacts => Action::Query {
            id,
            request: QueryRequest::Facts(decode!(request, quartz_schema::query::QueryFactsRequest)),
        },
        QueryOp::QueryDay => Action::Query {
            id,
            request: QueryRequest::Day(decode!(request, quartz_schema::query::QueryDayRequest)),
        },
        QueryOp::QueryTimeline => Action::Query {
            id,
            request: QueryRequest::Timeline(decode!(
                request,
                quartz_schema::query::QueryTimelineRequest
            )),
        },
        QueryOp::QueryAnnotations => Action::Query {
            id,
            request: QueryRequest::Annotations(decode!(
                request,
                quartz_schema::annotations::QueryAnnotationsRequest
            )),
        },
        QueryOp::QueryPendingAway => Action::Query {
            id,
            request: QueryRequest::PendingAway(decode!(
                request,
                quartz_schema::query::QueryPendingAwayRequest
            )),
        },
        QueryOp::QuerySegmentDetail => Action::Query {
            id,
            request: QueryRequest::SegmentDetail(decode!(
                request,
                quartz_schema::query::QuerySegmentDetailRequest
            )),
        },
        QueryOp::QueryUnclassified => Action::Query {
            id,
            request: QueryRequest::Unclassified(decode!(
                request,
                quartz_schema::query::QueryUnclassifiedRequest
            )),
        },
        QueryOp::QueryRange => Action::Query {
            id,
            request: QueryRequest::Range(decode!(request, quartz_schema::query::QueryRangeRequest)),
        },
        QueryOp::QueryEntityDetail => Action::Query {
            id,
            request: QueryRequest::EntityDetail(decode!(
                request,
                quartz_schema::query::QueryEntityDetailRequest
            )),
        },
        QueryOp::AnnotationsCreate => Action::Write {
            id,
            request: WriteRequest::Annotations(AnnotationWrite::Create(decode!(
                request,
                quartz_schema::annotations::AnnotationsCreateRequest
            ))),
        },
        QueryOp::AnnotationsUpdate => Action::Write {
            id,
            request: WriteRequest::Annotations(AnnotationWrite::Update(decode!(
                request,
                quartz_schema::annotations::AnnotationsUpdateRequest
            ))),
        },
        QueryOp::AnnotationsDelete => Action::Write {
            id,
            request: WriteRequest::Annotations(AnnotationWrite::Delete(decode!(
                request,
                quartz_schema::annotations::AnnotationsDeleteRequest
            ))),
        },
    }
}

fn rules_categories(op: RulesCategoriesOp, request: Request) -> Action {
    use crate::persistence::dispatch::WriteRequest;
    use quartz_data::{
        query::read::ReadRequest,
        rules::{read::ReadRequest as RuleReadRequest, write::RuleMutation},
        store::CategoryMutation,
    };
    let id = request.id;
    match op {
        RulesCategoriesOp::RuleSetsTree => Action::Rules {
            id,
            request: RuleReadRequest::Tree(decode!(
                request,
                quartz_schema::rules::RuleSetsTreeRequest
            )),
        },
        RulesCategoriesOp::RuleSetsGet => Action::Rules {
            id,
            request: RuleReadRequest::Get(decode!(
                request,
                quartz_schema::rules::RuleSetsGetRequest
            )),
        },
        RulesCategoriesOp::RulesTextExport => Action::Rules {
            id,
            request: RuleReadRequest::Export(decode!(
                request,
                quartz_schema::rules::RulesTextExportRequest
            )),
        },
        RulesCategoriesOp::CategoriesList => Action::Read {
            id,
            request: ReadRequest::Categories(decode!(
                request,
                quartz_schema::categories::CategoriesListRequest
            )),
        },
        RulesCategoriesOp::RulesTextValidate => Action::Read {
            id,
            request: ReadRequest::RuleValidation(decode!(
                request,
                quartz_schema::rules::RulesTextValidateRequest
            )),
        },
        RulesCategoriesOp::RulesPreview => {
            let request = decode!(request, quartz_schema::rules::RulesPreviewRequest);
            match request
                .try_into()
                .map_err(crate::persistence::data_error::data_error)
            {
                Ok(request) => Action::Preview { id, request },
                Err(error) => Action::Reply(Action::error_response(Some(id), error)),
            }
        }
        RulesCategoriesOp::RulesTextImport => Action::Write {
            id,
            request: WriteRequest::Rules(
                RuleMutation::Import(decode!(request, quartz_schema::rules::RuleSetsEditRequest))
                    .into(),
            ),
        },
        RulesCategoriesOp::RuleSetsEdit => Action::Write {
            id,
            request: WriteRequest::Rules(
                RuleMutation::Edit(decode!(request, quartz_schema::rules::RuleSetsEditRequest))
                    .into(),
            ),
        },
        RulesCategoriesOp::RuleSetsSetEnabled => Action::Write {
            id,
            request: WriteRequest::Rules(
                RuleMutation::SetEnabled(decode!(
                    request,
                    quartz_schema::rules::RuleSetsSetEnabledRequest
                ))
                .into(),
            ),
        },
        RulesCategoriesOp::RuleSetsDelete => Action::Write {
            id,
            request: WriteRequest::Rules(
                RuleMutation::Delete(decode!(
                    request,
                    quartz_schema::rules::RuleSetsDeleteRequest
                ))
                .into(),
            ),
        },
        RulesCategoriesOp::CategoriesCreate => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryMutation::Create(decode!(
                request,
                quartz_schema::categories::CategoriesCreateRequest
            ))),
        },
        RulesCategoriesOp::CategoriesUpdate => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryMutation::Update(decode!(
                request,
                quartz_schema::categories::CategoriesUpdateRequest
            ))),
        },
        RulesCategoriesOp::CategoriesArchive => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryMutation::Archive(decode!(
                request,
                quartz_schema::categories::CategoriesArchiveRequest
            ))),
        },
        RulesCategoriesOp::CategoriesReorder => Action::Write {
            id,
            request: WriteRequest::Categories(CategoryMutation::Reorder(decode!(
                request,
                quartz_schema::categories::CategoriesReorderRequest
            ))),
        },
    }
}

fn selfreg(op: SelfregOp, request: Request) -> Action {
    use crate::core::app::selfreg::adapters::signal;
    use crate::core::app::selfreg::calls::{focus, policy};
    use crate::ipc::selfreg::IpcCall;
    let id = request.id;
    match op {
        SelfregOp::SelfregPage => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Page(
                decode!(request, quartz_schema::selfreg::SelfregPageRequest),
            ))),
        },
        SelfregOp::FocusChains => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Chains(
                decode!(request, quartz_schema::selfreg::FocusChainsRequest),
            ))),
        },
        SelfregOp::FocusEvidence => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Evidence(
                decode!(request, quartz_schema::selfreg::FocusEvidenceRequest),
            ))),
        },
        SelfregOp::FocusGet => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Get(
                decode!(request, quartz_schema::selfreg::FocusGetRequest),
            ))),
        },
        SelfregOp::FocusHistory => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(
                crate::ipc::selfreg::ReadRequest::FocusHistory(decode!(
                    request,
                    quartz_schema::selfreg::FocusHistoryRequest
                )),
            )),
        },
        SelfregOp::PolicyLibrary => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Library(
                decode!(request, quartz_schema::selfreg::PolicyLibraryRequest),
            ))),
        },
        SelfregOp::PolicyTree => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Tree(
                decode!(request, quartz_schema::selfreg::PolicyTreeRequest),
            ))),
        },
        SelfregOp::PolicyHistory => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(
                crate::ipc::selfreg::ReadRequest::PolicyHistory(decode!(
                    request,
                    quartz_schema::selfreg::PolicyHistoryRequest
                )),
            )),
        },
        SelfregOp::PolicyReview => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Review(
                decode!(request, quartz_schema::selfreg::PolicyReviewRequest),
            ))),
        },
        SelfregOp::PolicyPreviewExtinguish => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Preview(
                decode!(
                    request,
                    quartz_schema::selfreg::PolicyPreviewExtinguishRequest
                ),
            ))),
        },
        SelfregOp::SignalSourcesList => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Read(crate::ipc::selfreg::ReadRequest::Sources(
                decode!(request, quartz_schema::selfreg::SignalSourcesListRequest),
            ))),
        },
        SelfregOp::FocusSaveChain => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Save(decode!(
                request,
                quartz_schema::selfreg::FocusSaveChainRequest
            )))),
        },
        SelfregOp::FocusCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Create(decode!(
                request,
                quartz_schema::selfreg::FocusCreateRequest
            )))),
        },
        SelfregOp::FocusUpdate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Update(decode!(
                request,
                quartz_schema::selfreg::FocusUpdateRequest
            )))),
        },
        SelfregOp::FocusArchive => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Archive(decode!(
                request,
                quartz_schema::selfreg::FocusArchiveRequest
            )))),
        },
        SelfregOp::FocusStart => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Start(decode!(
                request,
                quartz_schema::selfreg::FocusStartRequest
            )))),
        },
        SelfregOp::FocusReserve => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Reserve(decode!(
                request,
                quartz_schema::selfreg::FocusReserveRequest
            )))),
        },
        SelfregOp::FocusImmediate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Immediate(decode!(
                request,
                quartz_schema::selfreg::FocusImmediateRequest
            )))),
        },
        SelfregOp::FocusComplete => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Complete(decode!(
                request,
                quartz_schema::selfreg::FocusCompleteRequest
            )))),
        },
        SelfregOp::FocusAbandon => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Abandon(decode!(
                request,
                quartz_schema::selfreg::FocusAbandonRequest
            )))),
        },
        SelfregOp::FocusReport => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::Report(decode!(
                request,
                quartz_schema::selfreg::FocusReportRequest
            )))),
        },
        SelfregOp::FocusJudgeFail => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::JudgeFail(decode!(
                request,
                quartz_schema::selfreg::FocusJudgeFailRequest
            )))),
        },
        SelfregOp::FocusJudgeAllow => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Focus(focus::WriteRequest::JudgeAllow(decode!(
                request,
                quartz_schema::selfreg::FocusJudgeAllowRequest
            )))),
        },
        SelfregOp::PolicyCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Create(decode!(
                request,
                quartz_schema::selfreg::PolicyCreateRequest
            )))),
        },
        SelfregOp::PolicyUpdate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Update(decode!(
                request,
                quartz_schema::selfreg::PolicyUpdateRequest
            )))),
        },
        SelfregOp::PolicyArchive => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Archive(decode!(
                request,
                quartz_schema::selfreg::PolicyArchiveRequest
            )))),
        },
        SelfregOp::PolicyGroupCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::GroupCreate(decode!(
                request,
                quartz_schema::selfreg::PolicyGroupCreateRequest
            )))),
        },
        SelfregOp::PolicyGroupRelightMember => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::GroupRelightMember(
                decode!(
                    request,
                    quartz_schema::selfreg::PolicyGroupRelightMemberRequest
                ),
            ))),
        },
        SelfregOp::PolicyStrengthen => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Strengthen(decode!(
                request,
                quartz_schema::selfreg::PolicyStrengthenRequest
            )))),
        },
        SelfregOp::PolicyFreeze => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Freeze(decode!(
                request,
                quartz_schema::selfreg::PolicyFreezeRequest
            )))),
        },
        SelfregOp::PolicyUnfreeze => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Unfreeze(decode!(
                request,
                quartz_schema::selfreg::PolicyUnfreezeRequest
            )))),
        },
        SelfregOp::PolicyLight => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Light(decode!(
                request,
                quartz_schema::selfreg::PolicyLightRequest
            )))),
        },
        SelfregOp::PolicyExtinguish => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Extinguish(decode!(
                request,
                quartz_schema::selfreg::PolicyExtinguishRequest
            )))),
        },
        SelfregOp::PolicySettle => Action::Selfreg {
            id,
            call: Box::new(IpcCall::Policy(policy::WriteRequest::Settle(decode!(
                request,
                quartz_schema::selfreg::PolicySettleRequest
            )))),
        },
        SelfregOp::FocusPreviewAllow => Action::Selfreg {
            id,
            call: Box::new(IpcCall::FocusPreview(decode!(
                request,
                quartz_schema::selfreg::FocusPreviewAllowRequest
            ))),
        },
        SelfregOp::PolicyEvaluate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::PolicyEvaluate(decode!(
                request,
                quartz_schema::selfreg::PolicyEvaluateRequest
            ))),
        },
        SelfregOp::SignalSourcesCreate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Create(decode!(
                    request,
                    quartz_schema::selfreg::SignalSourcesCreateRequest
                )),
            ))),
        },
        SelfregOp::SignalSourcesUpdate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Update(decode!(
                    request,
                    quartz_schema::selfreg::SignalSourcesUpdateRequest
                )),
            ))),
        },
        SelfregOp::SignalSourcesRotate => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Rotate(decode!(
                    request,
                    quartz_schema::selfreg::SignalSourcesRotateRequest
                )),
            ))),
        },
        SelfregOp::SignalSourcesDelete => Action::Selfreg {
            id,
            call: Box::new(IpcCall::External(signal::Request::Sources(
                signal::Sources::Delete(decode!(
                    request,
                    quartz_schema::selfreg::SignalSourcesDeleteRequest
                )),
            ))),
        },
        SelfregOp::SignalStart
        | SelfregOp::SignalReserve
        | SelfregOp::SignalImmediate
        | SelfregOp::SignalReport
        | SelfregOp::SignalPolicyEvidence
        | SelfregOp::SignalHeartbeat => {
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
    }
}

fn settings_tracking_data(op: SettingsTrackingDataOp, request: Request, role: Role) -> Action {
    use crate::core::app::ports::timed::TimedDeadline;
    use crate::ipc::TimedCommand;
    use crate::persistence::{data::DataRequest, dispatch::WriteRequest};
    use quartz_data::query::read::ReadRequest;
    use quartz_schema::timed::PrivacyModeSetRequest;
    let id = request.id;
    match op {
        SettingsTrackingDataOp::TrackingPause => {
            let request = decode!(request, quartz_schema::timed::TrackingPauseRequest);
            Action::Timed {
                id,
                command: TimedCommand::Pause(TimedDeadline::UtcMillis(request.until_utc_ms)),
            }
        }
        SettingsTrackingDataOp::TrackingResume => {
            let _ = decode!(request, quartz_schema::timed::TrackingResumeRequest);
            Action::Timed {
                id,
                command: TimedCommand::Resume,
            }
        }
        SettingsTrackingDataOp::TrackingKeepAlive => {
            let request = decode!(request, quartz_schema::timed::TrackingKeepAliveRequest);
            Action::Timed {
                id,
                command: TimedCommand::KeepTiming(TimedDeadline::UtcMillis(request.until_utc_ms)),
            }
        }
        SettingsTrackingDataOp::PrivacyModeSet => {
            let request = decode!(request, quartz_schema::timed::PrivacyModeSetRequest);
            let command = match request {
                PrivacyModeSetRequest::Enable { until_utc_ms } => {
                    TimedCommand::EnablePrivacy(TimedDeadline::UtcMillis(until_utc_ms))
                }
                PrivacyModeSetRequest::Disable => TimedCommand::DisablePrivacy,
            };
            Action::Timed { id, command }
        }
        SettingsTrackingDataOp::SettingsGet => {
            let _ = decode!(request, quartz_schema::settings::SettingsGetRequest);
            Action::Read {
                id,
                request: ReadRequest::SettingsGet,
            }
        }
        SettingsTrackingDataOp::DataInfo => {
            let _ = decode!(request, quartz_schema::data::DataInfoRequest);
            Action::Read {
                id,
                request: ReadRequest::DataInfo,
            }
        }
        SettingsTrackingDataOp::SettingsSet => {
            let body = decode!(request, body::SettingsBody);
            match body.request(role) {
                Ok(request) => Action::Write {
                    id,
                    request: WriteRequest::SettingsSet(request),
                },
                Err(error) => Action::Reply(Action::error_response(Some(id), error)),
            }
        }
        SettingsTrackingDataOp::DataBackup => {
            let _ = decode!(request, quartz_schema::data::DataBackupRequest);
            Action::Write {
                id,
                request: WriteRequest::Data(DataRequest::Backup),
            }
        }
        SettingsTrackingDataOp::DataCompact => {
            let _ = decode!(request, quartz_schema::data::DataCompactRequest);
            Action::Write {
                id,
                request: WriteRequest::Data(DataRequest::Compact),
            }
        }
        SettingsTrackingDataOp::DataDeleteSubject => Action::Write {
            id,
            request: WriteRequest::Data(DataRequest::DeleteSubject(decode!(
                request,
                quartz_schema::data::DataDeleteSubjectRequest
            ))),
        },
        SettingsTrackingDataOp::DataDeleteRange => Action::Write {
            id,
            request: WriteRequest::Data(DataRequest::DeleteRange(decode!(
                request,
                quartz_schema::data::DataDeleteRangeRequest
            ))),
        },
    }
}

fn control_browser(
    op: ControlBrowserOp,
    request: Request,
    role: Role,
    status: &CoreStatusResponse,
) -> Action {
    use crate::ipc::{UiCommand, selfreg::IpcCall};
    use quartz_schema::{
        browser::BrowserStateRequest,
        browser_hosts::BrowserHostsStatusRequest,
        status::{CoreStatusRequest, UiFirstFrameRequest, UiHiddenRequest},
        topic::Subscribe,
    };
    let id = request.id;
    match op {
        ControlBrowserOp::AppIcon => {
            match serde_json::from_value::<quartz_schema::app_icon::AppIconRequest>(request.body) {
                Ok(request) if request.app_id.0 > 0 => Action::Icon { id, request },
                _ => Action::error(Some(id), ErrorKind::BadRequest),
            }
        }
        ControlBrowserOp::CoreStatus => {
            if serde_json::from_value::<CoreStatusRequest>(request.body).is_err() {
                return Action::error(Some(id), ErrorKind::BadRequest);
            }
            Action::Reply(Action::respond::<CoreStatusRequest>(id, status.clone()))
        }
        ControlBrowserOp::UiHidden => {
            if serde_json::from_value::<UiHiddenRequest>(request.body).is_err() {
                return Action::error(Some(id), ErrorKind::BadRequest);
            }
            Action::Hidden { id }
        }
        ControlBrowserOp::UiOpen => {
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
        ControlBrowserOp::UiFirstFrame => {
            let _ = decode!(request, UiFirstFrameRequest);
            Action::FirstFrame { id }
        }
        ControlBrowserOp::Subscribe => {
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
        ControlBrowserOp::Unsubscribe => {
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
        ControlBrowserOp::BrowserState => {
            let Ok(state) = serde_json::from_value::<BrowserStateRequest>(request.body) else {
                return Action::error(Some(id), ErrorKind::BadRequest);
            };
            Action::BrowserState { id, state }
        }
        ControlBrowserOp::BrowserHostsStatus => {
            if serde_json::from_value::<BrowserHostsStatusRequest>(request.body).is_err() {
                return Action::error(Some(id), ErrorKind::BadRequest);
            }
            Action::BrowserHostsStatus { id }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_protocol::{RequestId, Response, ResponseOutcome};

    #[test]
    fn every_operation_preserves_invalid_body_error_kinds() {
        let publisher =
            crate::ipc::StatusPublisher::new(quartz_schema::InstanceId("invalid-decode".into()));
        let status = publisher.subscribe();
        for &op in ALL_OPS {
            for role in [Role::Ui, Role::Cli, Role::Browser, Role::External] {
                let expected = if op == Op::Unknown {
                    ErrorKind::UnknownOp
                } else if role.authorize(op).is_err() {
                    ErrorKind::Forbidden
                } else if matches!(
                    op,
                    Op::SignalStart
                        | Op::SignalReserve
                        | Op::SignalImmediate
                        | Op::SignalReport
                        | Op::SignalPolicyEvidence
                        | Op::SignalHeartbeat
                ) {
                    ErrorKind::SignalRejected
                } else {
                    ErrorKind::BadRequest
                };
                for body in [serde_json::Value::Null, serde_json::json!("invalid")] {
                    let action = request(
                        Request {
                            id: RequestId(1),
                            op,
                            body,
                        },
                        role,
                        &status.borrow().status,
                    );
                    let Action::Reply(Response { id, outcome }) = action else {
                        panic!("expected error for {op:?} as {role:?}");
                    };
                    assert_eq!(id, Some(RequestId(1)));
                    assert_eq!(
                        outcome,
                        ResponseOutcome::Err {
                            error: quartz_protocol::ProtocolError::new(expected.clone()),
                        },
                        "operation {op:?} as {role:?}"
                    );
                }
            }
        }
    }
}
