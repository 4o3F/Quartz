//! Self-regulation request and response types for focus, policy, and external signal operations.
//!
//! Per `docs/design/04-ipc.md` §35, request bodies reject unknown fields, including nested bodies; responses ignore them.

mod common;
mod event;
mod focus;
mod page;
mod policy;
mod signal;

pub use quartz_types::ChainId;

pub use common::{
    ChainGeneration, ExternalSourceGeneration, ExternalSourceId, IncompleteHistoryChoice,
    PrecedentId, ProtocolObjectId, SELFREG_CREATE_VERSION, SelfregCondition, SelfregEventId,
    SelfregEventRecord, SelfregEvidence, SelfregEvidenceSegment, SelfregEvidenceView,
    SelfregFactKind, SelfregFocusSummary, SelfregHistoryResponse, SelfregLogicalDay,
    SelfregLogicalDayView, SelfregOpenReview, SelfregPolicySummary, SelfregPreviewToken,
    SelfregReceipt, SelfregRequestUuid, SelfregRuleReference, SelfregRuleReferenceView,
    SelfregSignalSource, SelfregSnapshot, SelfregVersion, ToastFeedback, UserConfirmation,
};
pub use event::{SelfregEventKind, SelfregEventPayload};
pub use focus::{
    FOCUS_PREVIEW_DAYS, FocusAbandonRequest, FocusActivity, FocusActivityRef, FocusArchiveFilter,
    FocusArchiveRequest, FocusChainDefinition, FocusChainDefinitionView, FocusChainsRequest,
    FocusChainsResponse, FocusCompleteRequest, FocusCreateRequest, FocusDefinition,
    FocusDefinitionView, FocusEventSummary, FocusEventTrigger, FocusEvidence, FocusEvidenceLoaded,
    FocusEvidenceRequest, FocusEvidenceResponse, FocusEvidenceSource, FocusEvidenceTarget,
    FocusGetRequest, FocusGetResponse, FocusGroupRequirement, FocusGroupRequirementView,
    FocusHierarchy, FocusHierarchyView, FocusHistoryRequest, FocusImmediateRequest,
    FocusJudgeAllowRequest, FocusJudgeFailRequest, FocusLevelProgress, FocusLevelRequirements,
    FocusLevelRequirementsView, FocusMonitorCondition, FocusMonitorConditionView,
    FocusMonitorSettings, FocusMonitorSettingsView, FocusObjectState, FocusObservability,
    FocusPendingSuspect, FocusPhase, FocusPrecedent, FocusPreviewAllowRequest,
    FocusPreviewAllowResponse, FocusPreviewSample, FocusReportRequest, FocusReportResponse,
    FocusRequirementProgress, FocusReservationDefinition, FocusReservationDefinitionView,
    FocusReservationStage, FocusReservationStageView, FocusReservationState, FocusReserveRequest,
    FocusSaveChainRequest, FocusStageSignal, FocusStartRequest, FocusSuspectRef,
    FocusSuspectRefView, FocusTaskSpec, FocusTaskSpecView, FocusTaskState, FocusUpdateRequest,
    InvalidSelfregText, PrecedentCaps, PrecedentChoice, PrecedentEntitySummary,
    PrecedentMachineRule, PrecedentScope, PrecedentText,
};
pub use page::{SelfregPageRequest, SelfregPageResponse};
pub use policy::{
    PolicyArchiveRequest, PolicyCheckEvidence, PolicyCheckResult, PolicyCreateRequest,
    PolicyDefinition, PolicyDefinitionView, PolicyEvaluateRequest, PolicyEvaluateResponse,
    PolicyEvaluationMode, PolicyEvaluationModeView, PolicyExtinguishRequest, PolicyFreezeRequest,
    PolicyFrozenRange, PolicyGroupCreateRequest, PolicyGroupRelightMemberRequest, PolicyGroupView,
    PolicyHistoryRequest, PolicyKind, PolicyLibraryRequest, PolicyLibraryResponse,
    PolicyLightRequest, PolicyPreviewExtinguishRequest, PolicyPreviewExtinguishResponse,
    PolicyReviewEntry, PolicyReviewRequest, PolicyReviewResponse, PolicySettleRequest,
    PolicySettlementTiming, PolicyState, PolicyStrengthenRequest, PolicySuggestion,
    PolicyTreeRequest, PolicyTreeResponse, PolicyTreeRow, PolicyUnfreezeRequest, PolicyUnmetAction,
    PolicyUpdateRequest,
};
pub use signal::{
    ExternalObservation, ExternalObservationView, ExternalPolicySuggestion, ExternalSignal,
    ExternalSignalKind, ExternalSource, ExternalSourceRate, ExternalSourceRateView,
    ExternalSourceScope, ExternalSourceScopeView, InvalidSignalSignature, InvalidSignalTimestamp,
    OneTimeSourceSecret, SignalHeartbeatRequest, SignalImmediateRequest,
    SignalPolicyEvidenceRequest, SignalReportRequest, SignalReserveRequest, SignalSignature,
    SignalSourcesCreateRequest, SignalSourcesDeleteRequest, SignalSourcesListRequest,
    SignalSourcesListResponse, SignalSourcesRotateRequest, SignalSourcesSecretResponse,
    SignalSourcesUpdateRequest, SignalSourcesUpdateResponse, SignalStartRequest, SignalTimestamp,
    SignedSignal,
};

#[cfg(test)]
mod tests;
