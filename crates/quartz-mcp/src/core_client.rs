use std::time::Duration;

#[cfg(any(windows, test))]
use quartz_pipe::AsyncCoreClient;
use quartz_pipe::CallCoreError;
#[cfg(windows)]
use quartz_protocol::HelloRole;
use quartz_protocol::{ErrorKind, Op};
use quartz_schema::{query::QueryDayResponse, settings::McpPrivacy};
use rmcp::{ErrorData, model::CallToolResult};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::{
    output::{self, Handles},
    tools::ToolCall,
};

const QUEUE_CAPACITY: usize = 8;
const CALL_DEADLINE: Duration = Duration::from_secs(15);
const MAX_SESSION_WRITES: usize = 32;

#[derive(Debug)]
struct Request {
    call: ToolCall,
    reply: oneshot::Sender<Result<CallToolResult, ErrorData>>,
}
#[derive(Debug, Clone)]
pub(crate) struct CoreClient {
    tx: mpsc::Sender<Request>,
}

impl CoreClient {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel(QUEUE_CAPACITY);
        tokio::spawn(Worker::default().run(rx));
        Self { tx }
    }
    pub async fn call(&self, call: ToolCall) -> Result<CallToolResult, ErrorData> {
        let (tx, rx) = oneshot::channel();
        let policy_id = call.body.get("request_uuid").cloned();
        match self.tx.try_send(Request { call, reply: tx }) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                return Ok(tool_error("busy", "Quartz MCP 请求队列已满，请稍后重试"));
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                return Ok(tool_error("disconnected", "Quartz MCP 连接已关闭"));
            }
        }
        match tokio::time::timeout(Duration::from_secs(150), rx).await {
            Ok(Ok(result)) => result,
            _ if let Some(id) = policy_id => Ok(unknown_policy_result(&id)),
            _ => Ok(tool_error("timeout", "Quartz 核心请求超时，请稍后重试")),
        }
    }
}
fn unknown_policy_result(id: &Value) -> CallToolResult {
    CallToolResult::structured_error(json!({
        "privacy": null, "truncated": false, "returned_count": 0,
        "error": {"code":"write_outcome_unknown", "request_uuid":id,
            "message":"国策创建结果尚未确认。如需重试，请使用返回的 request_uuid 和相同的国策参数。"},
    }))
}

fn tool_error(code: &'static str, message: &'static str) -> CallToolResult {
    CallToolResult::structured_error(json!({
        "privacy": null,
        "truncated": false,
        "returned_count": 0,
        "error": {"code": code, "message": message},
    }))
}

#[derive(Debug)]
enum Transport {
    #[cfg(windows)]
    Pipe(AsyncCoreClient<tokio::net::windows::named_pipe::NamedPipeClient>),
    #[cfg(test)]
    Memory(AsyncCoreClient<tokio::io::DuplexStream>),
}
impl Transport {
    async fn request(&mut self, op: Op, body: &Value) -> Result<Value, CallCoreError> {
        #[cfg(not(any(windows, test)))]
        {
            let _ = (op, body);
            match *self {}
        }
        #[cfg(any(windows, test))]
        match self {
            #[cfg(windows)]
            Self::Pipe(core) => core.request(op, body).await,
            #[cfg(test)]
            Self::Memory(core) => core.request(op, body).await,
        }
    }
}
#[derive(Debug)]
struct Connection {
    transport: Transport,
    privacy: McpPrivacy,
    allow_write: bool,
}
#[derive(Debug)]
enum Failure {
    Forbidden,
    WriteDisabled,
    WriteLimit,
    Conflict,
    RequestConflict,
    RequestDeleted,
    Busy,
    SelfregDisabled,
    ValidationFailed,
    BadRequest,
    Unavailable,
    Request,
    Arguments(ErrorData),
}
impl From<CallCoreError> for Failure {
    fn from(error: CallCoreError) -> Self {
        match error {
            CallCoreError::Protocol {
                kind: ErrorKind::Forbidden,
            }
            | CallCoreError::ConnectionProtocol {
                kind: ErrorKind::Forbidden,
            } => Self::Forbidden,
            CallCoreError::Protocol {
                kind: ErrorKind::VersionConflict { .. } | ErrorKind::RuleSetStale { .. },
            } => Self::Conflict,
            CallCoreError::Protocol {
                kind: ErrorKind::RequestConflict,
            } => Self::RequestConflict,
            CallCoreError::Protocol {
                kind: ErrorKind::RequestDeleted,
            } => Self::RequestDeleted,
            CallCoreError::Protocol {
                kind: ErrorKind::Busy,
            } => Self::Busy,
            CallCoreError::Protocol {
                kind: ErrorKind::SelfregDisabled,
            } => Self::SelfregDisabled,
            CallCoreError::Protocol {
                kind: ErrorKind::RuleValidationFailed { .. },
            } => Self::ValidationFailed,
            CallCoreError::Protocol {
                kind: ErrorKind::BadRequest,
            } => Self::BadRequest,
            _ => Self::Request,
        }
    }
}
#[derive(Debug, Default)]
struct Worker {
    connection: Option<Connection>,
    handles: Handles,
    write_count: usize,
    #[cfg(test)]
    pending_connections: VecDeque<Result<Connection, Failure>>,
}
#[cfg(test)]
use std::collections::VecDeque;
impl Worker {
    async fn run(mut self, mut rx: mpsc::Receiver<Request>) {
        while let Some(request) = rx.recv().await {
            if request.reply.is_closed() {
                continue;
            }
            let result =
                match tokio::time::timeout(CALL_DEADLINE, self.execute(&request.call)).await {
                    Ok(result) => result,
                    Err(_) => {
                        self.disconnect();
                        if request.call.op == Op::PolicyCreate {
                            Ok(unknown_policy_result(&request.call.body["request_uuid"]))
                        } else {
                            Ok(tool_error("timeout", "Quartz 核心请求超时，请稍后重试"))
                        }
                    }
                };
            let _ = request.reply.send(result);
        }
        self.disconnect();
    }
    fn disconnect(&mut self) {
        self.connection = None;
        self.handles.clear();
    }
    async fn connect(&mut self) -> Result<(), Failure> {
        #[cfg(test)]
        if let Some(connection) = self.pending_connections.pop_front() {
            self.connection = Some(connection?);
            return Ok(());
        }
        #[cfg(windows)]
        {
            let pipe = quartz_pipe::PipeClient::connect_mcp()
                .await
                .map_err(|_| Failure::Unavailable)?;
            let mut core = AsyncCoreClient::new(pipe.into_inner());
            let hello = core
                .handshake(HelloRole::Mcp)
                .await
                .map_err(Failure::from)?;
            let privacy = hello.mcp_privacy.ok_or(Failure::Request)?;
            let allow_write = hello.mcp_allow_write.unwrap_or(false);
            self.connection = Some(Connection {
                transport: Transport::Pipe(core),
                privacy,
                allow_write,
            });
            Ok(())
        }
        #[cfg(not(windows))]
        {
            Err(Failure::Unavailable)
        }
    }
    async fn execute(&mut self, call: &ToolCall) -> Result<CallToolResult, ErrorData> {
        for attempt in 0..=1 {
            if self.connection.is_none()
                && let Err(error) = self.connect().await
            {
                self.disconnect();
                return Self::failure(error);
            }
            if attempt == 0
                && self.connection.as_ref().is_some_and(|connection| {
                    call.check_privacy(connection.privacy).is_err()
                        || (call.write_op && !connection.allow_write)
                })
            {
                self.disconnect();
                continue;
            }
            match self.request(call).await {
                Ok(result) => return Ok(result),
                Err(Failure::Request) if call.op == Op::PolicyCreate => {
                    self.disconnect();
                    return Ok(unknown_policy_result(&call.body["request_uuid"]));
                }
                Err(Failure::Forbidden) if attempt == 0 => {
                    self.disconnect();
                }
                Err(error) => {
                    if matches!(
                        error,
                        Failure::Request | Failure::Forbidden | Failure::Unavailable
                    ) {
                        self.disconnect();
                    }
                    return Self::failure(error);
                }
            }
        }
        Ok(tool_error("disabled", "MCP 未在 Quartz 设置中启用"))
    }
    fn failure(error: Failure) -> Result<CallToolResult, ErrorData> {
        match error {
            Failure::Arguments(error) => Err(error),
            Failure::Forbidden => Ok(tool_error(
                "disabled",
                "MCP 未在 Quartz 设置中启用或操作被拒绝",
            )),
            Failure::WriteDisabled => Ok(tool_error(
                "write_disabled",
                "MCP 写入权限未在 Quartz 设置中启用，请先在设置页开启“允许新建草稿”",
            )),
            Failure::WriteLimit => Ok(tool_error(
                "write_limit",
                "本次 MCP 会话写入次数已达上限，请重启会话后再试",
            )),
            Failure::Busy => Ok(tool_error("busy", "Quartz 核心正忙，请稍后重试")),
            Failure::SelfregDisabled => Ok(tool_error(
                "selfreg_disabled",
                "请先在 Quartz 设置中启用自控功能",
            )),
            Failure::RequestConflict => Ok(tool_error(
                "request_conflict",
                "该请求 UUID 已用于不同的操作或参数",
            )),
            Failure::RequestDeleted => {
                Ok(tool_error("request_deleted", "该请求对应的历史记录已删除"))
            }
            Failure::Conflict => Ok(tool_error(
                "conflict",
                "目标已存在或版本冲突；新建规则集不能覆盖已有 key",
            )),
            Failure::ValidationFailed => Ok(tool_error(
                "validation_failed",
                "规则校验未通过，请先调用 validate_rules 查看详细诊断并修正",
            )),
            Failure::BadRequest => Ok(tool_error(
                "bad_request",
                "请求参数或引用的规则不被 Quartz 核心接受，请检查字段值及引用的 policy_check 规则是否已保存且启用",
            )),
            Failure::Unavailable => Ok(tool_error(
                "core_unavailable",
                "Quartz 核心未运行或无法验证相邻 quartz.exe，请先打开 Quartz",
            )),
            Failure::Request => Ok(tool_error(
                "core_request_failed",
                "Quartz 核心请求失败，请稍后重试",
            )),
        }
    }
    async fn request(&mut self, call: &ToolCall) -> Result<CallToolResult, Failure> {
        let connection = self.connection.as_mut().ok_or(Failure::Unavailable)?;
        let privacy = connection.privacy;
        call.check_privacy(privacy).map_err(Failure::Arguments)?;
        if call.write_op {
            if !connection.allow_write {
                return Err(Failure::WriteDisabled);
            }
            if self.write_count >= MAX_SESSION_WRITES {
                return Err(Failure::WriteLimit);
            }
        }
        let mut body = call.body.clone();
        if call.default_dimensions && privacy == McpPrivacy::Detailed {
            body["dimensions"] = json!(["category", "app", "document"]);
        }
        if let Some(id) = &call.document_handle {
            let (reference, range) = self.handles.resolve(id).map_err(Failure::Arguments)?;
            body["entity"] = json!({
                "kind":"document",
                "document_ref":reference,
            });
            body["reference_range"] = json!(range);
        }
        if let Some(date) = call.date {
            let day = connection
                .transport
                .request(Op::QueryDay, &json!({"local_date":date}))
                .await?;
            let day: QueryDayResponse =
                serde_json::from_value(day).map_err(|_| Failure::Request)?;
            let first = day.hours.first().ok_or(Failure::Request)?;
            let last = day.hours.last().ok_or(Failure::Request)?;
            if day
                .hours
                .iter()
                .any(|hour| hour.start_utc_ms >= hour.end_utc_ms)
                || day
                    .hours
                    .windows(2)
                    .any(|pair| pair[0].end_utc_ms != pair[1].start_utc_ms)
            {
                return Err(Failure::Request);
            }
            body["logical_day"] = json!({
                "date":date,
                "start_utc_ms":first.start_utc_ms,
                "end_utc_ms":last.end_utc_ms,
            });
        }
        let value = connection.transport.request(call.op, &body).await?;
        if call.write_op {
            self.write_count += 1;
        }
        output::project(call, value, privacy)
            .map_err(Failure::Arguments)?
            .finish(privacy, call.budget, &mut self.handles)
            .map_err(Failure::Arguments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools;
    use quartz_protocol::{Envelope, ProtocolError, RequestId, Response, ResponseOutcome};
    use quartz_schema::selfreg::SELFREG_CREATE_VERSION;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn receive(peer: &mut tokio::io::DuplexStream) -> quartz_protocol::Request {
        let size = peer.read_u32_le().await.expect("size");
        let mut bytes = vec![0; size as usize];
        peer.read_exact(&mut bytes).await.expect("body");
        match quartz_protocol::decode_json(&bytes).expect("frame") {
            Envelope::Request(r) => r,
            _ => panic!("request"),
        }
    }
    async fn respond(peer: &mut tokio::io::DuplexStream, id: RequestId, outcome: ResponseOutcome) {
        let bytes = quartz_protocol::encode_json(&Envelope::Response(Response {
            id: Some(id),
            outcome,
        }))
        .expect("encode");
        peer.write_u32_le(bytes.len() as u32).await.expect("size");
        peer.write_all(&bytes).await.expect("body");
    }
    fn memory(privacy: McpPrivacy) -> (Connection, tokio::io::DuplexStream) {
        memory_with_write(privacy, false)
    }
    fn memory_with_write(
        privacy: McpPrivacy,
        allow_write: bool,
    ) -> (Connection, tokio::io::DuplexStream) {
        let (local, peer) = tokio::io::duplex(8192);
        (
            Connection {
                transport: Transport::Memory(AsyncCoreClient::new(local)),
                privacy,
                allow_write,
            },
            peer,
        )
    }
    #[tokio::test(flavor = "current_thread")]
    async fn forbidden_reconnect_rechecks_privacy_before_retry() {
        let (first, mut peer) = memory(McpPrivacy::Detailed);
        let (second, _peer) = memory(McpPrivacy::Aggregate);
        let mut worker = Worker {
            connection: Some(first),
            ..Worker::default()
        };
        worker.pending_connections.push_back(Ok(second));
        tokio::spawn(async move {
            let r = receive(&mut peer).await;
            respond(
                &mut peer,
                r.id,
                ResponseOutcome::Err {
                    error: ProtocolError::new(ErrorKind::Forbidden),
                },
            )
            .await;
        });
        let call = tools::parse(
            "unclassified",
            json!({
                "start_date":"2026-01-01",
                "end_date":"2026-01-02",
                "group_by":"website",
            }),
        )
        .expect("args");
        assert!(worker.execute(&call).await.is_err());
        assert!(worker.handles.resolve("doc-1").is_err());
    }
    #[tokio::test(flavor = "current_thread")]
    async fn forbidden_retries_read_once() {
        let (first, mut first_peer) = memory(McpPrivacy::Aggregate);
        let (second, mut second_peer) = memory(McpPrivacy::Detailed);
        let mut worker = Worker {
            connection: Some(first),
            ..Worker::default()
        };
        worker.pending_connections.push_back(Ok(second));
        tokio::spawn(async move {
            let r = receive(&mut first_peer).await;
            respond(
                &mut first_peer,
                r.id,
                ResponseOutcome::Err {
                    error: ProtocolError::new(ErrorKind::Forbidden),
                },
            )
            .await;
        });
        tokio::spawn(async move {
            let r = receive(&mut second_peer).await;
            assert_eq!(r.op, Op::CoreStatus);
            respond(
                &mut second_peer,
                r.id,
                ResponseOutcome::Ok {
                    body: json!({
                        "recording":true,
                        "stop_reason":null,
                        "database":"ok",
                        "browser_streams":[],
                        "instance_id":"test",
                        "core_version":"0.3.0",
                    }),
                },
            )
            .await;
        });
        let call = tools::parse("get_status", json!({})).expect("args");
        let result = worker.execute(&call).await.expect("retry");
        assert_eq!(
            result.structured_content.expect("data")["privacy"],
            "detailed"
        );
    }
    #[tokio::test(flavor = "current_thread")]
    async fn detailed_call_refreshes_cached_aggregate_privacy() {
        let (first, _first_peer) = memory(McpPrivacy::Aggregate);
        let (second, mut peer) = memory(McpPrivacy::Detailed);
        let mut worker = Worker {
            connection: Some(first),
            pending_connections: VecDeque::from([Ok(second)]),
            ..Worker::default()
        };
        let peer_task = tokio::spawn(async move {
            let request = receive(&mut peer).await;
            assert_eq!(request.op, Op::RulesTextExport);
            respond(
                &mut peer,
                request.id,
                ResponseOutcome::Ok {
                    body: json!({"text":"rule text","versions":"test"}),
                },
            )
            .await;
        });
        let call = tools::parse("get_rule_set", json!({"key":"user.rules","format":"text"}))
            .expect("args");
        let result = worker.execute(&call).await.expect("refreshed privacy");
        assert_eq!(
            result.structured_content.expect("data")["privacy"],
            json!("detailed")
        );
        assert!(worker.pending_connections.is_empty());
        peer_task.await.expect("peer task");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn detailed_call_refreshes_privacy_at_most_once() {
        let (first, _first_peer) = memory(McpPrivacy::Aggregate);
        let (second, _second_peer) = memory(McpPrivacy::Aggregate);
        let (third, _third_peer) = memory(McpPrivacy::Detailed);
        let mut worker = Worker {
            connection: Some(first),
            pending_connections: VecDeque::from([Ok(second), Ok(third)]),
            ..Worker::default()
        };
        let call = tools::parse("get_rule_set", json!({"key":"user.rules","format":"text"}))
            .expect("args");
        assert!(worker.execute(&call).await.is_err());
        assert_eq!(worker.pending_connections.len(), 1);
        assert_eq!(
            worker.connection.as_ref().expect("connection").privacy,
            McpPrivacy::Aggregate
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn privacy_refresh_does_not_retry_a_second_forbidden() {
        let (first, _first_peer) = memory(McpPrivacy::Aggregate);
        let (second, mut peer) = memory(McpPrivacy::Detailed);
        let (third, _third_peer) = memory(McpPrivacy::Detailed);
        let mut worker = Worker {
            connection: Some(first),
            pending_connections: VecDeque::from([Ok(second), Ok(third)]),
            ..Worker::default()
        };
        let peer_task = tokio::spawn(async move {
            let request = receive(&mut peer).await;
            respond(
                &mut peer,
                request.id,
                ResponseOutcome::Err {
                    error: ProtocolError::new(ErrorKind::Forbidden),
                },
            )
            .await;
        });
        let call = tools::parse("get_rule_set", json!({"key":"user.rules","format":"text"}))
            .expect("args");
        assert_eq!(
            worker.execute(&call).await.expect("tool error").is_error,
            Some(true)
        );
        assert_eq!(worker.pending_connections.len(), 1);
        assert!(worker.connection.is_none());
        peer_task.await.expect("peer task");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn queue_overflow_returns_busy() {
        let (tx, _rx) = mpsc::channel(QUEUE_CAPACITY);
        let client = CoreClient { tx };
        for _ in 0..QUEUE_CAPACITY {
            let (reply, _rx) = oneshot::channel();
            client
                .tx
                .try_send(Request {
                    call: tools::parse("get_status", json!({})).expect("args"),
                    reply,
                })
                .expect("queue");
        }
        let result = client
            .call(tools::parse("get_status", json!({})).expect("args"))
            .await
            .expect("tool result");
        assert_eq!(result.is_error, Some(true));
        assert!(
            serde_json::to_string(&result)
                .expect("json")
                .contains("busy")
        );
    }
    #[tokio::test(flavor = "current_thread")]
    async fn forbidden_handshake_after_reconnect_returns_disabled_tool_error() {
        let (first, mut peer) = memory(McpPrivacy::Detailed);
        let mut worker = Worker {
            connection: Some(first),
            ..Worker::default()
        };
        worker
            .pending_connections
            .push_back(Err(Failure::Forbidden));
        let peer_task = tokio::spawn(async move {
            let request = receive(&mut peer).await;
            respond(
                &mut peer,
                request.id,
                ResponseOutcome::Err {
                    error: ProtocolError::new(ErrorKind::Forbidden),
                },
            )
            .await;
        });
        let result = worker
            .execute(&tools::parse("get_status", json!({})).expect("args"))
            .await
            .expect("tool result");
        assert_eq!(result.is_error, Some(true));
        assert!(
            serde_json::to_string(&result)
                .expect("json")
                .contains("MCP 未在 Quartz 设置中启用")
        );
        assert!(worker.connection.is_none());
        peer_task.await.expect("peer task");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn selfreg_uses_core_logical_day_boundaries() {
        let cases = [
            (
                "2026-01-01",
                "2026-01-01T08:00:00Z",
                "2025-12-26T08:00:00Z",
                24,
            ),
            (
                "2026-03-08",
                "2026-03-08T08:00:00Z",
                "2026-03-02T08:00:00Z",
                23,
            ),
            (
                "2026-11-01",
                "2026-11-01T07:00:00Z",
                "2026-10-26T07:00:00Z",
                25,
            ),
            (
                "2026-03-08",
                "2026-03-08T08:30:00Z",
                "2026-03-02T08:30:00Z",
                23,
            ),
            (
                "2026-11-01",
                "2026-11-01T07:30:00Z",
                "2026-10-26T07:30:00Z",
                25,
            ),
        ];
        for (date, start, reference_start, hour_count) in cases {
            let start = start
                .parse::<jiff::Timestamp>()
                .expect("start")
                .as_millisecond();
            let reference_start = reference_start
                .parse::<jiff::Timestamp>()
                .expect("reference start")
                .as_millisecond();
            let end = start + hour_count * 3_600_000;
            let logical_day = json!({"date":date,"start_utc_ms":start,"end_utc_ms":end});
            let zone = jiff::tz::TimeZone::get("America/Los_Angeles").expect("zone");
            let hours: Vec<Value> = (0..hour_count).map(|i| {
                let at = start + i * 3_600_000;
                json!({
                    "start_utc_ms":at,
                    "end_utc_ms":at + 3_600_000,
                    "local_start":jiff::Timestamp::from_millisecond(at).expect("hour").to_zoned_datetime(zone.clone()).to_string(),
                    "categories":[{"category":{"kind":"unclassified"},"duration_ms":0}],
                })
            }).collect();
            let (connection, mut peer) = memory(McpPrivacy::Aggregate);
            let mut worker = Worker {
                connection: Some(connection),
                ..Worker::default()
            };
            let peer_task = tokio::spawn(async move {
                let request = receive(&mut peer).await;
                assert_eq!(request.op, Op::QueryDay);
                assert_eq!(request.body, json!({"local_date":date}));
                respond(&mut peer,request.id,ResponseOutcome::Ok {body:json!({
                    "reference_range":{"start_utc_ms":reference_start,"end_utc_ms":end},
                    "metrics":{"active_ms":0,"focus_ratio":0.0,"distract_ratio":0.0,"unclassified_ms":0,"longest_focus_ms":0,"switches_per_hour":0.0},
                    "hours":hours,
                    "applications":[],
                    "versions":"test",
                })}).await;
                let request = receive(&mut peer).await;
                assert_eq!(request.op, Op::PolicyReview);
                assert_eq!(request.body, json!({"logical_day":logical_day}));
                respond(
                    &mut peer,
                    request.id,
                    ResponseOutcome::Ok {
                        body: json!({
                            "logical_day":logical_day,
                            "policies":[],
                            "version":1,
                            "history_complete":true,
                        }),
                    },
                )
                .await;
            });
            let result = worker
                .execute(&tools::parse("policy_review", json!({"date":date})).expect("args"))
                .await
                .expect("review");
            assert_eq!(result.is_error, Some(false));
            peer_task.await.expect("peer task");
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn write_tool_returns_write_disabled_and_refreshes_once() {
        let (first, _first_peer) = memory_with_write(McpPrivacy::Aggregate, false);
        let (second, _second_peer) = memory_with_write(McpPrivacy::Aggregate, false);
        let mut worker = Worker {
            connection: Some(first),
            pending_connections: VecDeque::from([Ok(second)]),
            ..Worker::default()
        };
        let call = tools::parse("create_rule_set", json!({"key":"user.mcp_test","text":""}))
            .expect("args");
        let result = worker.execute(&call).await.expect("tool error");
        assert_eq!(result.is_error, Some(true));
        assert!(
            serde_json::to_string(&result)
                .expect("json")
                .contains("write_disabled")
        );
        assert!(worker.pending_connections.is_empty());
    }

    #[tokio::test]
    async fn lost_policy_reply_returns_an_id_that_recreates_the_same_request() {
        let (connection, mut peer) = memory_with_write(McpPrivacy::Aggregate, true);
        let mut worker = Worker {
            connection: Some(connection),
            ..Worker::default()
        };
        let mut args = json!({
            "name":"早睡", "description":"按时休息", "kind":"passive",
            "evaluation":{"kind":"manual"}
        });
        let call = tools::parse("create_policy", args.clone()).expect("create");
        let lost = tokio::spawn(async move { receive(&mut peer).await.body });
        let result = worker.execute(&call).await.expect("transport error");
        let first = lost.await.expect("first request");
        let data = result.structured_content.expect("error");
        assert_eq!(data["error"]["code"], "write_outcome_unknown");
        assert_eq!(data["error"]["request_uuid"], first["request_uuid"]);
        args["request_uuid"] = data["error"]["request_uuid"].clone();
        let retry = tools::parse("create_policy", args.clone()).expect("retry");
        assert_eq!(retry.body, first);
        assert_eq!(first["request_uuid"], first["definition"]["id"]);
        let (connection, mut peer) = memory_with_write(McpPrivacy::Aggregate, true);
        worker.connection = Some(connection);
        let replay = tokio::spawn(async move {
            let request = receive(&mut peer).await;
            assert_eq!(request.body, first);
            respond(
                &mut peer,
                request.id,
                ResponseOutcome::Ok {
                    body: json!({
                        "request_uuid":first["request_uuid"],"event_ids":[1],"state_version":1
                    }),
                },
            )
            .await;
        });
        let result = worker.execute(&retry).await.expect("original receipt");
        replay.await.expect("retry request");
        assert_eq!(
            result.structured_content.expect("success")["summary"]["object_id"],
            args["request_uuid"]
        );
        args["request_uuid"] = json!("invalid");
        assert!(tools::parse("create_policy", args).is_err());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn create_policy_sends_valid_wire_request_and_respects_session_write_limit() {
        let (conn, mut peer) = memory_with_write(McpPrivacy::Aggregate, true);
        let mut worker = Worker {
            connection: Some(conn),
            ..Worker::default()
        };
        let cases = [
            json!({
                "name":"早睡",
                "description":"23 点后不看视频",
                "kind":"passive",
                "evaluation":{"kind":"manual"}
            }),
            json!({
                "name":"控制娱乐",
                "description":"每日娱乐不超过 30 分钟",
                "kind":"semi_passive",
                "evaluation":{
                    "kind":"automatic",
                    "rule_name":"user.check/entertainment_limit",
                    "rule_version":1
                },
                "strengthenable":"每次收紧 5 分钟"
            }),
            json!({
                "name":"避免连续刷视频",
                "description":"单次连续不超过 20 分钟",
                "kind":"active",
                "evaluation":{
                    "kind":"automatic_suggestion",
                    "rule_name":"user.check/video_burst",
                    "rule_version":2
                }
            }),
        ];
        let count = cases.len();
        let peer_task = tokio::spawn(async move {
            for index in 0..count {
                let create_req = receive(&mut peer).await;
                assert_eq!(create_req.op, Op::PolicyCreate);
                let decoded: quartz_schema::selfreg::PolicyCreateRequest =
                    serde_json::from_value(create_req.body.clone())
                        .expect("must match PolicyCreateRequest wire schema");
                assert_eq!(decoded.expected_version, SELFREG_CREATE_VERSION);
                respond(
                    &mut peer,
                    create_req.id,
                    ResponseOutcome::Ok {
                        body: json!({
                            "request_uuid": decoded.request_uuid,
                            "event_ids": [index as u64 + 1],
                            "state_version": index as u64 + 8,
                        }),
                    },
                )
                .await;
            }
        });
        for (index, args) in cases.iter().enumerate() {
            let call = tools::parse("create_policy", args.clone()).expect("args");
            let result = worker.execute(&call).await.expect("created");
            assert_eq!(result.is_error, Some(false));
            let data = result.structured_content.expect("data");
            assert_eq!(data["summary"]["lit"], false);
            assert_eq!(data["summary"]["state_version"], index as u64 + 8);
            assert!(data["summary"]["object_id"].is_string());
        }
        assert_eq!(worker.write_count, count);
        peer_task.await.expect("peer task");

        // Reaching MAX_SESSION_WRITES blocks further writes without hitting core.
        worker.write_count = MAX_SESSION_WRITES;
        let call = tools::parse("create_policy", cases[0].clone()).expect("args");
        let limited = worker.execute(&call).await.expect("limit error");
        assert_eq!(limited.is_error, Some(true));
        assert!(
            serde_json::to_string(&limited)
                .expect("json")
                .contains("write_limit")
        );
    }
}
