//! In-memory client exercising the production connection loop.

use super::*;
use crate::ipc::AllowedRoles;
use futures_util::SinkExt;
use quartz_protocol::{HelloRole, PROTOCOL_VERSION, RequestId, ResponseOutcome, frame_codec};
use std::sync::Arc;
use tokio::io::split;
use tokio_util::codec::Framed;

#[cfg(test)]
const TEST_CLOSE_TIMEOUT: Duration = Duration::from_millis(20);
const TEST_BUFFER_BYTES: usize = 4096;

/// Real session/registry/outbox actors with in-memory pipes and no processes or windows.
#[derive(Debug)]
pub struct MemoryClient {
    pub(super) frames: Framed<tokio::io::DuplexStream, LengthDelimitedCodec>,
    task: tokio::task::JoinHandle<io::Result<()>>,
}
impl MemoryClient {
    pub async fn connect(connection: Connection, role: HelloRole) -> Self {
        Self::connect_inner(connection, role, None).await
    }
    #[cfg(test)]
    pub(super) async fn connect_with_progress_clock(
        connection: Connection,
        role: HelloRole,
        clock: Arc<dyn Fn() -> Duration + Send + Sync>,
    ) -> Self {
        Self::connect_inner(connection, role, Some(clock)).await
    }
    async fn connect_inner(
        connection: Connection,
        role: HelloRole,
        clock: Option<Arc<dyn Fn() -> Duration + Send + Sync>>,
    ) -> Self {
        let (server, client) = tokio::io::duplex(TEST_BUFFER_BYTES);
        let allowed = match role {
            HelloRole::Mcp => AllowedRoles::Mcp,
            _ => AllowedRoles::Quartz,
        };
        let task = tokio::spawn(async move {
            let (read, write) = split(server);
            let mut session = ConnectionSession::new(allowed);
            let deadline = tokio::time::Instant::now() + HELLO_TIMEOUT;
            match clock {
                Some(clock) => {
                    connection
                        .run_with_progress_clock(read, write, &mut session, deadline, clock)
                        .await
                }
                None => connection.run(read, write, &mut session, deadline).await,
            }
        });
        let mut client = Self {
            frames: Framed::new(client, frame_codec()),
            task,
        };
        let hello = quartz_protocol::Hello {
            proto: quartz_schema::ProtoRange::new(PROTOCOL_VERSION, PROTOCOL_VERSION)
                .expect("range"),
            client_version: quartz_schema::ClientVersion("memory".into()),
            role,
        };
        client
            .request(
                1,
                quartz_protocol::Op::Hello,
                serde_json::to_value(hello).expect("hello"),
            )
            .await;
        client
    }
    pub async fn send_batch<const COUNT: usize>(
        &mut self,
        requests: [quartz_protocol::Request; COUNT],
    ) {
        use tokio::io::AsyncWriteExt;
        let mut frames = Vec::new();
        for request in requests {
            let payload =
                quartz_protocol::encode_json(&Envelope::Request(request)).expect("request frame");
            frames.extend_from_slice(
                &u32::try_from(payload.len())
                    .expect("test frame length")
                    .to_le_bytes(),
            );
            frames.extend_from_slice(&payload);
        }
        self.frames
            .get_mut()
            .write_all(&frames)
            .await
            .expect("one buffered write for all frames");
    }
    pub async fn next(&mut self) -> Envelope {
        let payload = tokio::time::timeout(HELLO_TIMEOUT, self.frames.next())
            .await
            .expect("frame deadline")
            .expect("connected")
            .expect("frame");
        decode_json(&payload).expect("envelope")
    }
    pub async fn request(&mut self, id: u64, op: quartz_protocol::Op, body: serde_json::Value) {
        let payload = quartz_protocol::encode_json(&Envelope::Request(quartz_protocol::Request {
            id: RequestId(id),
            op,
            body,
        }))
        .expect("encode request");
        self.frames.send(payload.as_slice()).await.expect("send");
        let Envelope::Response(response) = self.next().await else {
            panic!("request response")
        };
        assert_eq!(response.id, Some(RequestId(id)));
        assert!(
            matches!(response.outcome, ResponseOutcome::Ok { .. }),
            "{response:?}"
        );
    }
    #[cfg(test)]
    pub(super) async fn control(&mut self, expected: quartz_protocol::ControlOp) {
        let Envelope::Event(event) = self.next().await else {
            panic!("control event")
        };
        assert_eq!(event.topic, quartz_schema::topic::Topic::Control);
        let body: quartz_protocol::ControlBody =
            serde_json::from_value(event.body).expect("control body");
        assert_eq!(body.op, expected);
    }
    #[cfg(test)]
    pub(super) async fn quiet(&mut self) {
        assert!(
            tokio::time::timeout(TEST_CLOSE_TIMEOUT, self.frames.next())
                .await
                .is_err(),
            "unselected connection must receive no control"
        );
    }
    pub async fn close(self) {
        drop(self.frames);
        self.task
            .await
            .expect("connection task")
            .expect("connection close");
    }
}
