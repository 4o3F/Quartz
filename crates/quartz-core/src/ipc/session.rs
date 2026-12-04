//! Pure connection state and request decisions, independent of named pipes.

use super::{
    ProcessId, UiCommand,
    registry::{ConnectionPeer, UiPeer},
};

use quartz_protocol::{
    BROWSER_MAX_FRAME_LEN, Envelope, ErrorKind, Hello, HelloResponse, HelloRole, MAX_FRAME_LEN, Op,
    PROTOCOL_VERSION, ProtoRange, ProtocolError, RequestId, Response, ResponseOutcome, Role,
    UiState,
    browser::{BrowserHello, BrowserStateRequest},
    browser_hosts::BrowserHostsStatusRequest,
    client_request::CoreRequest,
    status::{
        CoreStatusRequest, CoreStatusResponse, UiFirstFrameRequest, UiHiddenRequest, UiOpenRequest,
    },
    topic::Subscribe,
};

/// Roles permitted by the authenticated executable path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowedRoles {
    Quartz,
    Host,
}
impl AllowedRoles {
    pub(crate) fn permits(self, role: Role) -> bool {
        matches!(
            (self, role),
            (Self::Quartz, Role::Ui | Role::Cli | Role::External) | (Self::Host, Role::Browser)
        )
    }
}
#[derive(Debug, Clone)]
enum ReadyRole {
    Ui { state: UiState },
    Cli,
    Browser,
    External,
}
impl ReadyRole {
    fn role(&self) -> Role {
        match self {
            Self::Ui { .. } => Role::Ui,
            Self::Cli => Role::Cli,
            Self::Browser => Role::Browser,
            Self::External => Role::External,
        }
    }
    fn peer(&self, pid: ProcessId) -> Option<ConnectionPeer> {
        match self {
            Self::Ui { state } => Some(ConnectionPeer::Ui(UiPeer { pid, state: *state })),
            Self::Cli => Some(ConnectionPeer::Cli),
            // Browser connections register explicitly after upserting `browser_streams`.
            Self::Browser | Self::External => None,
        }
    }
}
impl From<HelloRole> for ReadyRole {
    fn from(role: HelloRole) -> Self {
        match role {
            HelloRole::Ui { ui } => Self::Ui { state: ui.state },
            HelloRole::Cli => Self::Cli,
            HelloRole::Browser { .. } => Self::Browser,
            HelloRole::External => Self::External,
        }
    }
}
#[derive(Debug)]
enum State {
    HelloPending,
    Ready(ReadyRole),
    Closing,
}
#[derive(Debug)]
pub struct ConnectionSession {
    state: State,
    allowed: AllowedRoles,
}
#[derive(Debug)]
pub enum Action {
    Icon {
        id: RequestId,
        request: quartz_protocol::app_icon::AppIconRequest,
    },
    Reply(Response),
    Hidden {
        id: RequestId,
    },
    FirstFrame {
        id: RequestId,
    },
    Timed {
        id: RequestId,
        command: super::TimedCommand,
    },
    Ui {
        id: RequestId,
        command: UiCommand,
    },
    Subscribe {
        id: RequestId,
        subscription: Subscribe,
    },
    Unsubscribe {
        id: RequestId,
        subscription: quartz_protocol::topic::Unsubscribe,
    },
    Focus {
        id: RequestId,
        request: super::selfreg::focus::WriteRequest,
    },
    Toast {
        id: RequestId,
        activation: crate::core::app::selfreg::toast::Activation,
    },
    Policy {
        id: RequestId,
        request: super::selfreg::policy::WriteRequest,
    },
    External {
        id: RequestId,
        request: super::selfreg::signal::Request,
    },
    PolicyEvaluate {
        id: RequestId,
        request: quartz_protocol::selfreg::PolicyEvaluateRequest,
    },
    FocusPreview {
        id: RequestId,
        request: quartz_protocol::selfreg::FocusPreviewAllowRequest,
    },
    Selfreg {
        id: RequestId,
        request: super::selfreg::ReadRequest,
    },
    Read {
        id: RequestId,
        request: crate::query::read::ReadRequest,
    },
    Write {
        id: RequestId,
        request: crate::persistence::dispatch::WriteRequest,
    },
    Rules {
        id: RequestId,
        request: crate::rules::read::ReadRequest,
    },
    Preview {
        id: RequestId,
        request: crate::query::preview::PreviewRequest,
    },
    Query {
        id: RequestId,
        request: crate::query::QueryRequest,
    },
    BrowserHello {
        id: RequestId,
        hello: BrowserHello,
        response: HelloResponse,
    },
    BrowserState {
        id: RequestId,
        state: BrowserStateRequest,
    },
    BrowserHostsStatus {
        id: RequestId,
    },
}
impl Action {
    fn from_query(
        id: RequestId,
        query: Result<crate::query::QueryRequest, serde_json::Error>,
    ) -> Self {
        match query {
            Ok(request) => Self::Query { id, request },
            Err(_) => Self::error(Some(id), ErrorKind::BadRequest),
        }
    }

    fn error(id: Option<RequestId>, kind: ErrorKind) -> Self {
        Self::Reply(Self::error_response(id, ProtocolError::new(kind)))
    }
    pub(super) fn error_response(id: Option<RequestId>, error: ProtocolError) -> Response {
        Response {
            id,
            outcome: ResponseOutcome::Err { error },
        }
    }
    /// Encodes the response schema associated with the decoded request.
    pub(super) fn respond<R: CoreRequest>(id: RequestId, body: R::Response) -> Response {
        Self::success_response(id, body)
    }
    /// Encodes replies from ports that return a response enum or a raw JSON body.
    pub(super) fn success_response(id: RequestId, body: impl serde::Serialize) -> Response {
        match serde_json::to_value(body) {
            Ok(body) => Response {
                id: Some(id),
                outcome: ResponseOutcome::Ok { body },
            },
            Err(error) => {
                tracing::error!(%error, "could not encode IPC response body");
                Self::error_response(Some(id), ProtocolError::new(ErrorKind::Internal))
            }
        }
    }
}
impl ConnectionSession {
    pub fn new(allowed: AllowedRoles) -> Self {
        Self {
            state: State::HelloPending,
            allowed,
        }
    }
    pub(crate) fn hello_pending(&self) -> bool {
        matches!(self.state, State::HelloPending)
    }
    pub fn peer(&self, pid: ProcessId) -> Option<ConnectionPeer> {
        match &self.state {
            State::Ready(role) => role.peer(pid),
            State::HelloPending | State::Closing => None,
        }
    }
    pub fn role(&self) -> Option<Role> {
        match &self.state {
            State::Ready(role) => Some(role.role()),
            State::HelloPending | State::Closing => None,
        }
    }
    pub(crate) fn max_frame_len(&self) -> usize {
        if self.allowed == AllowedRoles::Host || self.role() == Some(Role::Browser) {
            BROWSER_MAX_FRAME_LEN
        } else {
            MAX_FRAME_LEN
        }
    }
    pub(crate) fn closing(&self) -> bool {
        matches!(self.state, State::Closing)
    }
    pub fn close(&mut self) {
        self.state = State::Closing;
    }
    pub fn fail(&mut self, kind: ErrorKind) -> Action {
        self.state = State::Closing;
        Action::error(None, kind)
    }
    pub fn receive(&mut self, envelope: Envelope, status: &CoreStatusResponse) -> Action {
        let Envelope::Request(request) = envelope else {
            return self.fail(ErrorKind::BadRequest);
        };
        let id = request.id;
        match &self.state {
            State::HelloPending => {
                self.state = State::Closing;
                if request.op != Op::Hello {
                    return Action::error(Some(id), ErrorKind::HandshakeRequired);
                }
                let Ok(hello) = serde_json::from_value::<Hello>(request.body) else {
                    return Action::error(Some(id), ErrorKind::BadRequest);
                };
                let supported = ProtoRange::new(PROTOCOL_VERSION, PROTOCOL_VERSION)
                    .expect("single protocol version is valid");
                let proto = match supported.negotiate(hello.proto) {
                    Ok(proto) => proto,
                    Err(error) => {
                        return Action::error(
                            Some(id),
                            ErrorKind::ProtoMismatch {
                                supported: error.supported,
                                core_version: status.core_version.clone(),
                            },
                        );
                    }
                };
                let role = hello.role.role();
                if !self.allowed.permits(role) {
                    return Action::error(Some(id), ErrorKind::Forbidden);
                }
                let response = HelloResponse {
                    proto,
                    instance_id: status.instance_id.clone(),
                    core_version: status.core_version.clone(),
                };
                match hello.role {
                    HelloRole::Browser { browser } => {
                        self.state = State::Ready(ReadyRole::Browser);
                        Action::BrowserHello {
                            id,
                            hello: browser,
                            response,
                        }
                    }
                    other => {
                        self.state = State::Ready(other.into());
                        Action::Reply(Action::respond::<Hello>(id, response))
                    }
                }
            }
            State::Ready(role) => {
                let role = role.role();
                if request.op == Op::SettingsSet
                    && role != Role::Ui
                    && request.body.get("selfreg").is_some()
                {
                    return Action::error(Some(id), ErrorKind::Forbidden);
                }
                if request.op == Op::Unknown {
                    return Action::error(Some(id), ErrorKind::UnknownOp);
                }
                if role.authorize(request.op).is_err() {
                    return Action::error(Some(id), ErrorKind::Forbidden);
                }
                match request.op {
                    Op::AppIcon => match serde_json::from_value::<
                        quartz_protocol::app_icon::AppIconRequest,
                    >(request.body)
                    {
                        Ok(request) if request.app_id.0 > 0 => Action::Icon { id, request },
                        _ => Action::error(Some(id), ErrorKind::BadRequest),
                    },
                    Op::TrackingPause
                    | Op::TrackingResume
                    | Op::TrackingKeepAlive
                    | Op::PrivacyModeSet => {
                        match super::TimedCommand::decode(request.op, request.body) {
                            Ok(command) => Action::Timed { id, command },
                            Err(error) => Action::Reply(Action::error_response(Some(id), error)),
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
                    Op::UiOpen | Op::UiFirstFrame => {
                        let command = if request.op == Op::UiOpen {
                            if request.body.get("toast").is_some() {
                                let parsed = serde_json::from_value::<
                                    crate::core::app::selfreg::toast::ForwardRequest,
                                >(request.body)
                                .ok()
                                .and_then(|request| request.toast.parse().ok());
                                return match parsed {
                                    Some(activation) => Action::Toast { id, activation },
                                    None => Action::error(Some(id), ErrorKind::BadRequest),
                                };
                            }
                            if serde_json::from_value::<UiOpenRequest>(request.body).is_err() {
                                return Action::error(Some(id), ErrorKind::BadRequest);
                            }
                            UiCommand::Open
                        } else {
                            if serde_json::from_value::<UiFirstFrameRequest>(request.body).is_err()
                            {
                                return Action::error(Some(id), ErrorKind::BadRequest);
                            }
                            return Action::FirstFrame { id };
                        };
                        Action::Ui { id, command }
                    }
                    Op::Subscribe => {
                        let Ok(subscription) = serde_json::from_value::<Subscribe>(request.body)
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
                        Action::Subscribe { id, subscription }
                    }
                    Op::Unsubscribe => {
                        let Ok(subscription) = serde_json::from_value::<
                            quartz_protocol::topic::Unsubscribe,
                        >(request.body) else {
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
                    Op::RuleSetsTree | Op::RuleSetsGet | Op::RulesTextExport => {
                        match crate::rules::read::ReadRequest::decode(request.op, request.body) {
                            Ok(request) => Action::Rules { id, request },
                            Err(_) => Action::error(Some(id), ErrorKind::BadRequest),
                        }
                    }
                    Op::RulesPreview => {
                        match crate::query::preview::PreviewRequest::decode(request.body) {
                            Ok(request) => Action::Preview { id, request },
                            Err(error) => Action::Reply(Action::error_response(Some(id), error)),
                        }
                    }
                    Op::QueryFacts
                    | Op::QueryDay
                    | Op::QueryTimeline
                    | Op::QueryAnnotations
                    | Op::QueryPendingAway
                    | Op::QuerySegmentDetail
                    | Op::QueryUnclassified
                    | Op::QueryRange
                    | Op::QueryEntityDetail => Action::from_query(
                        id,
                        crate::query::QueryRequest::decode(request.op, request.body),
                    ),
                    Op::SettingsGet | Op::RulesTextValidate | Op::CategoriesList | Op::DataInfo => {
                        match crate::query::read::ReadRequest::decode(request.op, request.body) {
                            Ok(request) => Action::Read { id, request },
                            Err(_) => Action::error(Some(id), ErrorKind::BadRequest),
                        }
                    }
                    Op::RulesTextImport
                    | Op::RuleSetsEdit
                    | Op::RuleSetsSetEnabled
                    | Op::RuleSetsDelete
                    | Op::SettingsSet
                    | Op::AnnotationsCreate
                    | Op::AnnotationsUpdate
                    | Op::AnnotationsDelete
                    | Op::CategoriesCreate
                    | Op::CategoriesUpdate
                    | Op::CategoriesArchive
                    | Op::CategoriesReorder
                    | Op::DataBackup
                    | Op::DataCompact
                    | Op::DataDeleteSubject
                    | Op::DataDeleteRange => {
                        match crate::persistence::dispatch::WriteRequest::decode(
                            request.op,
                            request.body,
                        ) {
                            Ok(request) => Action::Write { id, request },
                            Err(_) => Action::error(Some(id), ErrorKind::BadRequest),
                        }
                    }
                    Op::BrowserState => {
                        let Ok(state) = serde_json::from_value::<BrowserStateRequest>(request.body)
                        else {
                            return Action::error(Some(id), ErrorKind::BadRequest);
                        };
                        Action::BrowserState { id, state }
                    }
                    Op::BrowserHostsStatus => {
                        if serde_json::from_value::<BrowserHostsStatusRequest>(request.body)
                            .is_err()
                        {
                            return Action::error(Some(id), ErrorKind::BadRequest);
                        }
                        Action::BrowserHostsStatus { id }
                    }
                    Op::Hello => Action::error(Some(id), ErrorKind::BadRequest),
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
                    | Op::SignalSourcesList => {
                        match super::selfreg::ReadRequest::decode(request.op, request.body) {
                            Ok(request) => Action::Selfreg { id, request },
                            Err(error) => Action::Reply(Action::error_response(Some(id), error)),
                        }
                    }
                    Op::FocusSaveChain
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
                    | Op::FocusJudgeAllow => {
                        match super::selfreg::focus::WriteRequest::decode(request.op, request.body)
                        {
                            Ok(request) => Action::Focus { id, request },
                            Err(error) => Action::Reply(Action::error_response(Some(id), error)),
                        }
                    }
                    Op::FocusPreviewAllow => match serde_json::from_value(request.body) {
                        Ok(request) => Action::FocusPreview { id, request },
                        Err(_) => Action::error(Some(id), ErrorKind::BadRequest),
                    },
                    Op::PolicyCreate
                    | Op::PolicyUpdate
                    | Op::PolicyArchive
                    | Op::PolicyGroupCreate
                    | Op::PolicyGroupRelightMember
                    | Op::PolicyStrengthen
                    | Op::PolicyFreeze
                    | Op::PolicyUnfreeze
                    | Op::PolicyLight
                    | Op::PolicyExtinguish
                    | Op::PolicySettle => {
                        match super::selfreg::policy::WriteRequest::decode(request.op, request.body)
                        {
                            Ok(request) => Action::Policy { id, request },
                            Err(error) => Action::Reply(Action::error_response(Some(id), error)),
                        }
                    }
                    Op::PolicyEvaluate => match serde_json::from_value(request.body) {
                        Ok(request) => Action::PolicyEvaluate { id, request },
                        Err(_) => Action::error(Some(id), ErrorKind::BadRequest),
                    },
                    Op::SignalSourcesCreate
                    | Op::SignalSourcesUpdate
                    | Op::SignalSourcesRotate
                    | Op::SignalSourcesDelete
                    | Op::SignalStart
                    | Op::SignalReserve
                    | Op::SignalImmediate
                    | Op::SignalReport
                    | Op::SignalPolicyEvidence
                    | Op::SignalHeartbeat => {
                        match super::selfreg::signal::Request::decode(request.op, request.body) {
                            Ok(request) => Action::External { id, request },
                            Err(error) => Action::Reply(Action::error_response(Some(id), error)),
                        }
                    }
                    Op::Unknown => Action::error(Some(id), ErrorKind::UnknownOp),
                }
            }
            State::Closing => Action::error(Some(id), ErrorKind::BadRequest),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_protocol::topic::Topic;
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
        ConnectionSession {
            state: State::Ready(role),
            allowed: AllowedRoles::Quartz,
        }
    }
    #[test]
    fn selfreg_page_dispatches_to_reads_for_ui_and_cli() {
        let status = crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("page".into()));
        let status = status.subscribe();
        let body = serde_json::json!({
            "logical_day":{"date":"2026-11-28","start_utc_ms":0,"end_utc_ms":86400000},
            "after":4,"policy_after":9,
        });
        for role in [
            ReadyRole::Ui {
                state: UiState::Visible,
            },
            ReadyRole::Cli,
        ] {
            let action = ready(role).receive(
                request(18, Op::SelfregPage, body.clone()),
                &status.borrow().status,
            );
            let Action::Selfreg {
                id,
                request: super::super::selfreg::ReadRequest::Page(page),
            } = action
            else {
                panic!("self-regulation page read")
            };
            assert_eq!(id, RequestId(18));
            assert_eq!(
                page.after,
                Some(quartz_protocol::selfreg::SelfregEventId(4))
            );
            assert_eq!(
                page.policy_after,
                Some(quartz_protocol::selfreg::SelfregEventId(9))
            );
        }
        for role in [ReadyRole::Browser, ReadyRole::External] {
            assert_eq!(
                ready(role)
                    .receive(
                        request(18, Op::SelfregPage, body.clone()),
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
    fn dispatch_read_only_requests_use_query_actions() {
        let status =
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("read-dispatch".into()));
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
        use quartz_protocol::{
            status::AcceptedBody,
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
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("unknown-op".into()));
        let receiver = publisher.subscribe();
        for role in [
            ReadyRole::Ui {
                state: UiState::Visible,
            },
            ReadyRole::Cli,
            ReadyRole::Browser,
            ReadyRole::External,
        ] {
            let mut session = ready(role);
            assert_eq!(
                session
                    .receive(
                        request(42, Op::Unknown, serde_json::json!({})),
                        &receiver.borrow().status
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
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("topic-roles".into()));
        let receiver = publisher.subscribe();
        for role in [
            ReadyRole::Ui {
                state: UiState::Visible,
            },
            ReadyRole::Cli,
            ReadyRole::Browser,
            ReadyRole::External,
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
        let status = crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("roles".into()));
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
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("duplicate-hello".into()));
        let receiver = publisher.subscribe();
        let mut session = ConnectionSession {
            state: State::Ready(ReadyRole::Cli),
            allowed: AllowedRoles::Quartz,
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
        let publisher =
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("session".into()));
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
        let hello =
            serde_json::json!({"proto":{"min":1,"max":1},"role":"cli","client_version":"test"});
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
        let publisher =
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("host-test".into()));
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
    fn toast_handoff_is_cli_or_ui_only_and_rejects_invalid_arguments() {
        let publisher =
            super::super::StatusPublisher::new(quartz_protocol::InstanceId("toast-role".into()));
        let status = publisher.subscribe();
        let args = "action=open_adjudicate&v=1&vid=10000000-0000-0000-0000-000000000001&cid=20000000-0000-0000-0000-000000000001&gen=2&ver=7";
        for role in [
            ReadyRole::Cli,
            ReadyRole::Ui {
                state: UiState::Visible,
            },
        ] {
            assert!(matches!(
                ready(role).receive(
                    request(2, Op::UiOpen, serde_json::json!({"toast":args})),
                    &status.borrow().status
                ),
                Action::Toast { .. }
            ));
        }
        for role in [ReadyRole::Browser, ReadyRole::External] {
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
            ready(ReadyRole::Cli).receive(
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
    #[test]
    fn hotkey_settings_updates_are_ui_only() {
        let publisher = super::super::StatusPublisher::new(quartz_protocol::InstanceId(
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
        let action =
            ready(ReadyRole::Cli).receive(request(), &publisher.subscribe().borrow().status);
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
        }
        assert!(!AllowedRoles::Quartz.permits(Role::Browser));
        assert!(AllowedRoles::Host.permits(Role::Browser));
    }
    #[test]
    fn subscribe_validation_is_atomic_and_role_checked_without_io() {
        let publisher =
            crate::ipc::StatusPublisher::new(quartz_protocol::InstanceId("subscribe".into()));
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
}
