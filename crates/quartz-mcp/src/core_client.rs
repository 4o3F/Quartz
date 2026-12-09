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
    tools::{ToolCall, invalid},
};

const QUEUE_CAPACITY: usize = 8;
const CALL_DEADLINE: Duration = Duration::from_secs(15);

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
            _ => Ok(tool_error("timeout", "Quartz 核心请求超时，请稍后重试")),
        }
    }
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
}
#[derive(Debug)]
enum Failure {
    Forbidden,
    Unavailable,
    Request,
    Arguments(ErrorData),
}
impl From<CallCoreError> for Failure {
    fn from(error: CallCoreError) -> Self {
        if matches!(
            error,
            CallCoreError::Protocol {
                kind: ErrorKind::Forbidden
            } | CallCoreError::ConnectionProtocol {
                kind: ErrorKind::Forbidden
            }
        ) {
            Self::Forbidden
        } else {
            Self::Request
        }
    }
}
#[derive(Debug, Default)]
struct Worker {
    connection: Option<Connection>,
    handles: Handles,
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
                        Ok(tool_error("timeout", "Quartz 核心请求超时，请稍后重试"))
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
            self.connection = Some(Connection {
                transport: Transport::Pipe(core),
                privacy,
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
            match self.request(call).await {
                Ok(result) => return Ok(result),
                Err(Failure::Arguments(error)) => return Err(error),
                Err(Failure::Forbidden) if attempt == 0 => {
                    self.disconnect();
                }
                Err(error) => {
                    self.disconnect();
                    return Self::failure(error);
                }
            }
        }
        Ok(tool_error("disabled", "MCP 未在 Quartz 设置中启用"))
    }
    fn failure(error: Failure) -> Result<CallToolResult, ErrorData> {
        match error {
            Failure::Arguments(error) => Err(error),
            Failure::Forbidden => Ok(tool_error("disabled", "MCP 未在 Quartz 设置中启用")),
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
            let range = day.reference_range.ok_or(Failure::Request)?;
            body["logical_day"] = json!({
                "date":date,
                "start_utc_ms":range.start_utc_ms,
                "end_utc_ms":range.end_utc_ms,
            });
        }
        let value = connection.transport.request(call.op, &body).await?;
        output::project(call, value, privacy, &mut self.handles)
            .map_err(Failure::Arguments)?
            .finish(privacy, call.budget)
            .map_err(Failure::Arguments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools;
    use quartz_protocol::{Envelope, ProtocolError, RequestId, Response, ResponseOutcome};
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
        let (local, peer) = tokio::io::duplex(8192);
        (
            Connection {
                transport: Transport::Memory(AsyncCoreClient::new(local)),
                privacy,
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
        let (connection, mut peer) = memory(McpPrivacy::Aggregate);
        let mut worker = Worker {
            connection: Some(connection),
            ..Worker::default()
        };
        let peer_task = tokio::spawn(async move {
            let request = receive(&mut peer).await;
            assert_eq!(request.op, Op::QueryDay);
            assert_eq!(request.body, json!({"local_date":"2026-03-08"}));
            respond(&mut peer,request.id,ResponseOutcome::Ok {body:json!({
                "reference_range":{"start_utc_ms":1000,"end_utc_ms":82801000},
                "metrics":{"active_ms":0,"focus_ratio":0.0,"distract_ratio":0.0,"unclassified_ms":0,"longest_focus_ms":0,"switches_per_hour":0.0},
                "hours":[],
                "applications":[],
                "versions":"test",
            })}).await;
            let request = receive(&mut peer).await;
            assert_eq!(request.op, Op::PolicyReview);
            assert_eq!(
                request.body,
                json!({"logical_day":{"date":"2026-03-08","start_utc_ms":1000,"end_utc_ms":82801000}})
            );
            respond(&mut peer,request.id,ResponseOutcome::Ok {body:json!({
                "logical_day":{"date":"2026-03-08","start_utc_ms":1000,"end_utc_ms":82801000},
                "policies":[],
                "version":1,
                "history_complete":true,
            })}).await;
        });
        let result = worker
            .execute(&tools::parse("policy_review", json!({"date":"2026-03-08"})).expect("args"))
            .await
            .expect("review");
        assert_eq!(result.is_error, Some(false));
        peer_task.await.expect("peer task");
    }
}
