//! Pure connection state and request decisions, independent of named pipes.

use super::{
    ProcessId, UiCommand,
    registry::{ConnectionPeer, UiPeer},
};

use quartz_protocol::{
    BROWSER_MAX_FRAME_LEN, Envelope, ErrorKind, Hello, HelloRole, MAX_FRAME_LEN, Op,
    PROTOCOL_VERSION, ProtocolError, RequestId, Response, ResponseOutcome, Role,
    client_request::CoreRequest,
};
use quartz_schema::{
    HelloResponse, ProtoRange, UiState,
    browser::{BrowserHello, BrowserStateRequest},
    settings::{McpPrivacy, McpSettings},
    status::CoreStatusResponse,
    topic::Subscribe,
};

mod body;
mod decode;

/// Roles permitted by the authenticated executable path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllowedRoles {
    Quartz,
    Host,
    Mcp,
}
impl AllowedRoles {
    pub(crate) fn permits(self, role: Role) -> bool {
        matches!(
            (self, role),
            (Self::Quartz, Role::Ui | Role::Cli | Role::External)
                | (Self::Host, Role::Browser)
                | (Self::Mcp, Role::Mcp)
        )
    }
}
#[derive(Debug, Clone)]
enum ReadyRole {
    Ui { state: UiState },
    Cli,
    Browser,
    External,
    Mcp,
}
impl ReadyRole {
    fn role(&self) -> Role {
        match self {
            Self::Ui { .. } => Role::Ui,
            Self::Cli => Role::Cli,
            Self::Browser => Role::Browser,
            Self::External => Role::External,
            Self::Mcp => Role::Mcp,
        }
    }
    fn peer(&self, pid: ProcessId) -> Option<ConnectionPeer> {
        match self {
            Self::Ui { state } => Some(ConnectionPeer::Ui(UiPeer { pid, state: *state })),
            Self::Cli => Some(ConnectionPeer::Cli),
            // Browser connections register explicitly after upserting `browser_streams`.
            Self::Browser | Self::External | Self::Mcp => None,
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
            HelloRole::Mcp => Self::Mcp,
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
    /// Privacy level reported in the MCP hello; a later change closes the session so the
    /// client reconnects and learns the new level.
    mcp_privacy: Option<McpPrivacy>,
    /// Write permission reported in the MCP hello; a later change closes the session so the
    /// client reconnects and learns the new permission.
    mcp_allow_write: Option<bool>,
}
#[derive(Debug)]
pub enum Action {
    Icon {
        id: RequestId,
        request: quartz_schema::app_icon::AppIconRequest,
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
        subscription: quartz_schema::topic::Unsubscribe,
    },
    Selfreg {
        id: RequestId,
        call: Box<super::selfreg::IpcCall>,
    },
    Read {
        id: RequestId,
        request: quartz_data::query::read::ReadRequest,
    },
    Write {
        id: RequestId,
        request: crate::persistence::dispatch::WriteRequest,
    },
    Rules {
        id: RequestId,
        request: quartz_data::rules::read::ReadRequest,
    },
    Preview {
        id: RequestId,
        request: quartz_data::query::preview::PreviewRequest,
    },
    Query {
        id: RequestId,
        request: quartz_data::query::QueryRequest,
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
            mcp_privacy: None,
            mcp_allow_write: None,
        }
    }
    pub(crate) fn hello_pending(&self) -> bool {
        matches!(self.state, State::HelloPending)
    }
    pub(crate) fn peer(&self, pid: ProcessId) -> Option<ConnectionPeer> {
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
    pub(crate) fn fail(&mut self, kind: ErrorKind) -> Action {
        self.state = State::Closing;
        Action::error(None, kind)
    }
    #[cfg(test)]
    pub(crate) fn receive(&mut self, envelope: Envelope, status: &CoreStatusResponse) -> Action {
        self.receive_with_mcp(envelope, status, McpSettings::default())
    }
    pub(crate) fn receive_with_mcp(
        &mut self,
        envelope: Envelope,
        status: &CoreStatusResponse,
        mcp: McpSettings,
    ) -> Action {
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
                if role == Role::Mcp {
                    audit_mcp(request.op, mcp.privacy, mcp.enabled);
                    if !mcp.enabled {
                        return Action::error(Some(id), ErrorKind::Forbidden);
                    }
                    self.mcp_privacy = Some(mcp.privacy);
                    self.mcp_allow_write = Some(mcp.allow_write);
                }
                let response = HelloResponse {
                    mcp_privacy: (role == Role::Mcp).then_some(mcp.privacy),
                    mcp_allow_write: (role == Role::Mcp).then_some(mcp.allow_write),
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
                if role.role() == Role::Mcp {
                    let unchanged = self.mcp_privacy == Some(mcp.privacy)
                        && self.mcp_allow_write == Some(mcp.allow_write);
                    let write_permitted = !is_mcp_write_op(request.op) || mcp.allow_write;
                    audit_mcp(
                        request.op,
                        mcp.privacy,
                        mcp.enabled
                            && unchanged
                            && write_permitted
                            && Role::Mcp.authorize(request.op).is_ok(),
                    );
                    if !mcp.enabled || !unchanged {
                        self.state = State::Closing;
                        return Action::error(Some(id), ErrorKind::Forbidden);
                    }
                    if !write_permitted {
                        return Action::error(Some(id), ErrorKind::Forbidden);
                    }
                }
                decode::request(request, role.role(), status)
            }
            State::Closing => Action::error(Some(id), ErrorKind::BadRequest),
        }
    }
}

fn is_mcp_write_op(op: Op) -> bool {
    matches!(op, Op::RulesTextImport | Op::PolicyCreate)
}

fn audit_mcp(op: Op, privacy: McpPrivacy, admitted: bool) {
    let privacy = match privacy {
        McpPrivacy::Aggregate => "aggregate",
        McpPrivacy::Detailed => "detailed",
    };
    let result = if admitted { "admitted" } else { "forbidden" };
    tracing::info!(target: "quartz_mcp_audit", op = op.name().unwrap_or("unknown"), privacy, result);
}

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;
