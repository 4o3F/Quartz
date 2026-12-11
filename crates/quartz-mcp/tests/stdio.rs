use std::{
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use quartz_mcp::QuartzMcp;
use rmcp::ServiceExt;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf};

struct Session {
    reader: BufReader<ReadHalf<DuplexStream>>,
    writer: WriteHalf<DuplexStream>,
    service: tokio::task::JoinHandle<()>,
    next: u64,
    messages: Vec<Value>,
}
impl Session {
    async fn start() -> Self {
        let (client, server) = tokio::io::duplex(256 * 1024);
        let (read, write) = tokio::io::split(client);
        let (server_read, server_write) = tokio::io::split(server);
        let service = tokio::spawn(async move {
            if let Ok(service) = QuartzMcp::new().serve((server_read, server_write)).await {
                service.waiting().await.expect("service shutdown");
            }
        });
        let mut s = Self {
            reader: BufReader::new(read),
            writer: write,
            service,
            next: 0,
            messages: vec![],
        };
        let init = s
            .request(
                "initialize",
                json!({
                    "protocolVersion":"2025-11-25",
                    "capabilities":{},
                    "clientInfo":{"name":"quartz-mcp-test","version":"1"},
                }),
            )
            .await;
        assert!(init.get("error").is_none(), "{init}");
        // Clients inject server instructions into the model context; they are how a caller learns
        // that the self-regulation skill exists as a resource.
        let instructions = init["result"]["instructions"]
            .as_str()
            .expect("instructions");
        assert!(
            instructions.contains("quartz://docs/selfreg-skill"),
            "{instructions}"
        );
        s.send(json!({
            "jsonrpc":"2.0",
            "method":"notifications/initialized",
        }))
        .await;
        s
    }
    async fn send(&mut self, value: Value) {
        let mut bytes = serde_json::to_vec(&value).expect("message");
        bytes.push(b'\n');
        self.writer.write_all(&bytes).await.expect("send");
        self.writer.flush().await.expect("flush");
    }
    async fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(json!({
            "jsonrpc":"2.0",
            "id":id,
            "method":method,
            "params":params,
        }))
        .await;
        loop {
            let mut line = String::new();
            let n = tokio::time::timeout(Duration::from_secs(5), self.reader.read_line(&mut line))
                .await
                .expect("response deadline")
                .expect("read");
            assert!(n > 0, "unexpected EOF");
            let value: Value =
                serde_json::from_str(&line).expect("stdout must contain JSON-RPC only");
            assert_eq!(value["jsonrpc"], "2.0");
            self.messages.push(value.clone());
            if value.get("id") == Some(&json!(id)) {
                return value;
            }
        }
    }
    async fn close(mut self) {
        self.writer.shutdown().await.expect("EOF");
        tokio::time::timeout(Duration::from_secs(8), self.service)
            .await
            .expect("shutdown deadline")
            .expect("service task");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn initialize_lists_tools_resources_prompts() {
    let mut session = Session::start().await;
    let tools = session.request("tools/list", json!({})).await;
    assert_eq!(
        tools["result"]["tools"].as_array().expect("tools").len(),
        19
    );
    for tool in tools["result"]["tools"].as_array().expect("tools") {
        let name = tool["name"].as_str().expect("tool name");
        let is_write = matches!(name, "create_rule_set" | "create_policy");
        assert_eq!(tool["annotations"]["readOnlyHint"], !is_write, "{name}");
        assert_eq!(tool["annotations"]["destructiveHint"], false, "{name}");
    }
    let resources = session.request("resources/list", json!({})).await;
    assert_eq!(
        resources["result"]["resources"]
            .as_array()
            .expect("resources")
            .len(),
        6
    );
    let prompts = session.request("prompts/list", json!({})).await;
    assert_eq!(
        prompts["result"]["prompts"]
            .as_array()
            .expect("prompts")
            .len(),
        3
    );
    for uri in [
        "quartz://docs/rule-format",
        "quartz://docs/rsip-method",
        "quartz://docs/data-guide",
        "quartz://docs/selfreg-skill",
        "quartz://docs/selfreg-method",
        "quartz://docs/policy-design",
    ] {
        let response = session.request("resources/read", json!({"uri":uri})).await;
        assert!(response["result"]["contents"][0]["text"].as_str().is_some());
    }
    let response = session
        .request(
            "prompts/get",
            json!({
                "name":"draft_policy",
                "arguments":{"goal":"每天阅读"},
            }),
        )
        .await;
    assert!(
        response["result"]["messages"][0]["content"]["text"]
            .as_str()
            .expect("prompt")
            .contains("validate_rules")
    );
    session.close().await;
}

#[tokio::test(flavor = "current_thread")]
async fn stdout_contains_only_mcp_messages() {
    let mut session = Session::start().await;
    session.request("tools/list", json!({})).await;
    session.request("resources/list", json!({})).await;
    session.request("prompts/list", json!({})).await;
    for message in &session.messages {
        assert_eq!(message["jsonrpc"], "2.0");
        assert!(
            message.get("result").is_some()
                || message.get("error").is_some()
                || message.get("method").is_some()
        );
    }
    session.close().await;
}

#[tokio::test(flavor = "current_thread")]
async fn core_unavailable_returns_tool_error() {
    let mut session = Session::start().await;
    let response = session
        .request(
            "tools/call",
            json!({
                "name":"get_status",
                "arguments":{},
            }),
        )
        .await;
    #[cfg(not(windows))]
    assert_eq!(response["result"]["isError"], true);
    #[cfg(windows)]
    assert!(
        response["result"].is_object(),
        "tool result must be returned even without a running core"
    );
    session.close().await;
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn wait_with_deadline(child: &mut Child) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if child.try_wait().expect("process status").is_some() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "stdin EOF must terminate the process"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
#[test]
fn stdin_eof_exits_within_deadline() {
    let mut child = ChildGuard(
        Command::new(env!("CARGO_BIN_EXE_quartz-mcp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn MCP"),
    );
    drop(child.0.stdin.take());
    wait_with_deadline(&mut child.0);
}

#[cfg(windows)]
#[test]
fn process_stdout_contains_only_mcp_messages() {
    use std::io::{Read, Write};
    let mut child = ChildGuard(
        Command::new(env!("CARGO_BIN_EXE_quartz-mcp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn MCP"),
    );
    let mut input = child.0.stdin.take().expect("stdin");
    input.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\",\"capabilities\":{},\"clientInfo\":{\"name\":\"test\",\"version\":\"1\"}}}\n").expect("initialize");
    drop(input);
    wait_with_deadline(&mut child.0);
    let mut text = String::new();
    child
        .0
        .stdout
        .take()
        .expect("stdout")
        .read_to_string(&mut text)
        .expect("read stdout");
    assert!(!text.is_empty());
    for line in text.lines() {
        let value: Value = serde_json::from_str(line).expect("MCP messages only");
        assert_eq!(value["jsonrpc"], "2.0");
    }
}

#[cfg(windows)]
#[test]
fn stdin_eof_exits_with_blocked_stdout() {
    use std::io::Write;
    let mut child = ChildGuard(
        Command::new(env!("CARGO_BIN_EXE_quartz-mcp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn MCP"),
    );
    let mut input = child.0.stdin.take().expect("stdin");
    let initialize = json!({
        "jsonrpc":"2.0",
        "id":1,
        "method":"initialize",
        "params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}},
    });
    writeln!(input, "{initialize}").expect("initialize");
    writeln!(
        input,
        "{}",
        json!({
            "jsonrpc":"2.0",
            "method":"notifications/initialized",
        })
    )
    .expect("initialized");
    for id in 2..=12 {
        writeln!(
            input,
            "{}",
            json!({
                "jsonrpc":"2.0",
                "id":id,
                "method":"resources/read",
                "params":{"uri":"quartz://docs/rule-format"},
            })
        )
        .expect("request");
    }
    drop(input);
    wait_with_deadline(&mut child.0);
}
