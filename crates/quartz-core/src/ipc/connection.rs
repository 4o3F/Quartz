//! Framed protocol sessions over arbitrary asynchronous transport halves.
use super::{
    ConnectionSession, ProcessId, Services,
    browser::BrowserStreamKey,
    outbox::OutboxTask,
    registry::{BrowserPeer, RegistryHandle},
    session::Action,
};
use futures_util::{StreamExt, stream::FuturesUnordered};
use quartz_protocol::{
    BROWSER_MAX_FRAME_LEN, Envelope, ErrorKind, MAX_IN_FLIGHT_REQUESTS, ProtocolError, decode_json,
    frame_codec_with_max_len,
};
use std::{future::Future, io, pin::Pin, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::oneshot;
use tokio_util::{
    bytes::BytesMut,
    codec::{FramedRead, LengthDelimitedCodec, LengthDelimitedCodecError},
};

/// Bound the final error response and close grace period (04 §2 error-and-close).
const CLOSE_FLUSH_TIMEOUT: Duration = Duration::from_millis(500);
/// Require a complete first hello frame within five seconds (04 §4).
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
#[derive(Debug, Clone, Copy)]
pub struct ConnectionTimeouts {
    pub hello: Duration,
    pub close_flush: Duration,
}
impl Default for ConnectionTimeouts {
    fn default() -> Self {
        Self {
            hello: HELLO_TIMEOUT,
            close_flush: CLOSE_FLUSH_TIMEOUT,
        }
    }
}

type PendingReplies<'connection> =
    FuturesUnordered<Pin<Box<dyn Future<Output = io::Result<()>> + Send + 'connection>>>;
type PendingTracker =
    std::sync::Arc<std::sync::Mutex<std::collections::BTreeSet<quartz_protocol::RequestId>>>;
struct PendingRegistration {
    id: quartz_protocol::RequestId,
    tracker: PendingTracker,
}
impl Drop for PendingRegistration {
    fn drop(&mut self) {
        self.tracker
            .lock()
            .expect("pending request lock")
            .remove(&self.id);
    }
}
enum PendingReply<'connection> {
    BrowserHosts(crate::core::browser_hosts::BrowserHostsStatusFuture<'connection>),
    Icon(oneshot::Receiver<quartz_schema::app_icon::AppIconResponse>),
    Selfreg(super::selfreg::PendingCall),
    Read(oneshot::Receiver<Result<quartz_data::query::read::ReadResponse, ProtocolError>>),
    Write(oneshot::Receiver<Result<crate::persistence::dispatch::WriteResponse, ProtocolError>>),
    Query(oneshot::Receiver<Result<quartz_data::query::QueryResponse, ProtocolError>>),
    Rules(crate::persistence::query_dispatch::RuleReadReply),
    Subscribe(oneshot::Receiver<Result<(), super::outbox::QueueFrameError>>),
    Unsubscribe(oneshot::Receiver<()>),
}
impl PendingReply<'_> {
    async fn receive(
        self,
        id: quartz_protocol::RequestId,
    ) -> io::Result<Option<quartz_protocol::Response>> {
        let response = match self {
            Self::BrowserHosts(received) => Some(match received.await {
                Ok(response) => Action::respond::<
                    quartz_schema::browser_hosts::BrowserHostsStatusRequest,
                >(id, response),
                Err(error) => {
                    tracing::error!(%error, "could not handle browser_hosts.status request");
                    Action::error_response(Some(id), ProtocolError::new(ErrorKind::Internal))
                }
            }),
            Self::Icon(received) => {
                Some(Action::respond::<quartz_schema::app_icon::AppIconRequest>(
                    id,
                    received
                        .await
                        .unwrap_or(quartz_schema::app_icon::AppIconResponse { png: None }),
                ))
            }
            Self::Selfreg(call) => Some(call.receive(id).await),
            Self::Read(received) => Some(
                match received
                    .await
                    .map_err(|_| ProtocolError::new(ErrorKind::Internal))
                    .and_then(|result| result)
                {
                    Ok(body) => Action::success_response(id, body),
                    Err(error) => Action::error_response(Some(id), error),
                },
            ),
            Self::Write(received) => Some(
                match received
                    .await
                    .map_err(|_| ProtocolError::new(ErrorKind::Internal))
                    .and_then(|result| result)
                {
                    Ok(body) => Action::success_response(id, body),
                    Err(error) => Action::error_response(Some(id), error),
                },
            ),
            Self::Query(received) => Some(
                match received
                    .await
                    .map_err(|_| ProtocolError::new(ErrorKind::Internal))
                    .and_then(|result| result)
                {
                    Ok(body) => Action::success_response(id, body),
                    Err(error) => Action::error_response(Some(id), error),
                },
            ),
            Self::Rules(received) => Some(match received.receive().await {
                Ok(body) => Action::success_response(id, body),
                Err(error) => Action::error_response(Some(id), error),
            }),
            Self::Subscribe(received) => {
                received
                    .await
                    .map_err(io::Error::other)?
                    .map_err(io::Error::other)?;
                None
            }
            Self::Unsubscribe(received) => {
                received.await.map_err(io::Error::other)?;
                Some(Action::respond::<quartz_schema::topic::Unsubscribe>(
                    id,
                    quartz_schema::topic::SubscribeResponse {},
                ))
            }
        };
        Ok(response)
    }
}

#[derive(Default)]
struct ProgressClockConfig {
    #[cfg(any(test, feature = "test-support"))]
    clock: Option<std::sync::Arc<dyn Fn() -> Duration + Send + Sync>>,
}

#[derive(Debug)]
pub struct Connection {
    pub services: Services,
    pub registry: RegistryHandle,
    pub timeouts: ConnectionTimeouts,
    pub peer_pid: ProcessId,
}
impl Connection {
    pub async fn run<R, W>(
        &self,
        read: R,
        write: W,
        session: &mut ConnectionSession,
        hello_deadline: tokio::time::Instant,
    ) -> io::Result<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        self.run_with_config(
            read,
            write,
            session,
            hello_deadline,
            &ProgressClockConfig::default(),
        )
        .await
    }
    #[cfg(any(test, feature = "test-support"))]
    async fn run_with_progress_clock<R, W>(
        &self,
        read: R,
        write: W,
        session: &mut ConnectionSession,
        hello_deadline: tokio::time::Instant,
        clock: std::sync::Arc<dyn Fn() -> Duration + Send + Sync>,
    ) -> io::Result<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        self.run_with_config(
            read,
            write,
            session,
            hello_deadline,
            &ProgressClockConfig { clock: Some(clock) },
        )
        .await
    }
    async fn run_with_config<R, W>(
        &self,
        read: R,
        write: W,
        session: &mut ConnectionSession,
        hello_deadline: tokio::time::Instant,
        progress_clock: &ProgressClockConfig,
    ) -> io::Result<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let mut writer = OutboxTask::spawn(write);
        let result = self
            .run_session(read, &mut writer, session, hello_deadline, progress_clock)
            .await;
        result.and(writer.stop().await)
    }
    async fn run_session<R: AsyncRead + Unpin>(
        &self,
        read: R,
        writer: &mut OutboxTask,
        session: &mut ConnectionSession,
        hello_deadline: tokio::time::Instant,
        progress_clock: &ProgressClockConfig,
    ) -> io::Result<()> {
        let mut reader = FramedRead::new(read, frame_codec_with_max_len(session.max_frame_len()));
        let outbox = writer.handle.clone();
        let mut registration = None;
        let mut browser_stream: Option<BrowserPeer> = None;
        let mut requests = PendingReplies::new();
        let tracker = PendingTracker::default();
        loop {
            let received = tokio::select! {
                () = outbox.closed() => return Ok(()),
                completed = requests.next(), if !requests.is_empty() => {
                    completed.expect("pending request exists")?;
                    continue;
                }
                received = self.next_frame(&mut reader, session, hello_deadline) => received,
            };
            let action = match received {
                None => break,
                Some(Ok(payload)) => match decode_json::<Envelope>(&payload) {
                    Ok(envelope) => {
                        session.receive(envelope, &self.services.status.borrow().status)
                    }
                    // Parse diagnostics can contain request body values; only the stable code is sent.
                    Err(_) => session.fail(ErrorKind::BadRequest),
                },
                Some(Err(error))
                    if error
                        .get_ref()
                        .and_then(|source| source.downcast_ref::<LengthDelimitedCodecError>())
                        .is_some() =>
                {
                    session.fail(ErrorKind::FrameTooLarge)
                }
                Some(Err(error))
                    if error.kind() == io::ErrorKind::Other && !reader.read_buffer().is_empty() =>
                {
                    // tokio-util 0.7.20 codec/decoder.rs::decode_eof uses Other for a buffered EOF tail.
                    tracing::debug!(%error, "dropped half frame at pipe EOF");
                    break;
                }
                Some(Err(error)) => return Err(error),
            };
            if registration.is_none()
                && let Some(peer) = session.peer(self.peer_pid)
            {
                registration = Some(
                    self.registry
                        .register(peer, outbox.clone())
                        .map_err(io::Error::other)?,
                );
            }
            let response = match action {
                Action::Reply(response) => Some(response),
                Action::Icon { id, request } => {
                    self.admit_request(id, &outbox, &mut requests, &tracker, || {
                        self.services
                            .icons
                            .submit(request.app_id)
                            .map(PendingReply::Icon)
                    })
                }
                Action::FirstFrame { id } => {
                    let connection = registration.as_ref().expect("first frame follows hello").id;
                    Some(
                        match (self.services.ui)(super::UiCommand::FirstFrame { connection }) {
                            Ok(()) => {
                                Action::respond::<quartz_schema::status::UiFirstFrameRequest>(
                                    id,
                                    quartz_schema::status::AcceptedBody,
                                )
                            }
                            Err(error) => {
                                tracing::warn!(%error, "could not queue UI first frame");
                                Action::error_response(
                                    Some(id),
                                    ProtocolError::new(ErrorKind::Internal),
                                )
                            }
                        },
                    )
                }

                Action::Hidden { id } => {
                    let connection = registration
                        .as_ref()
                        .expect("hidden notification follows hello")
                        .id;
                    Some(
                        match (self.services.ui)(super::UiCommand::Hidden { connection }) {
                            Ok(()) => Action::respond::<quartz_schema::status::UiHiddenRequest>(
                                id,
                                quartz_schema::status::AcceptedBody,
                            ),
                            Err(error) => {
                                tracing::warn!(%error, "could not queue UI hidden notification");
                                Action::error_response(
                                    Some(id),
                                    ProtocolError::new(ErrorKind::Internal),
                                )
                            }
                        },
                    )
                }

                Action::Timed { id, command } => Some(match self.services.timed.call(command) {
                    Ok(response) => match command {
                        super::TimedCommand::Pause(_) => Action::respond::<
                            quartz_schema::timed::TrackingPauseRequest,
                        >(id, response),
                        super::TimedCommand::Resume => Action::respond::<
                            quartz_schema::timed::TrackingResumeRequest,
                        >(id, response),
                        super::TimedCommand::KeepTiming(_) => {
                            Action::respond::<quartz_schema::timed::TrackingKeepAliveRequest>(
                                id, response,
                            )
                        }
                        super::TimedCommand::EnablePrivacy(_)
                        | super::TimedCommand::DisablePrivacy => {
                            Action::respond::<quartz_schema::timed::PrivacyModeSetRequest>(
                                id, response,
                            )
                        }
                    },
                    Err(error) => Action::error_response(Some(id), error),
                }),
                Action::Ui { id, command } => Some(match (self.services.ui)(command) {
                    Ok(()) => Action::respond::<quartz_schema::status::UiOpenRequest>(
                        id,
                        quartz_schema::status::AcceptedBody,
                    ),
                    Err(error) => {
                        tracing::warn!(%error, "could not queue IPC UI command");
                        Action::error_response(Some(id), ProtocolError::new(ErrorKind::Internal))
                    }
                }),
                Action::Preview { id, request } => {
                    let progress = Self::progress_sink(session, id, &outbox, progress_clock);
                    self.admit_request(id, &outbox, &mut requests, &tracker, || {
                        self.services
                            .queries
                            .submit_preview(request, progress)
                            .map(PendingReply::Query)
                    })
                }
                Action::Selfreg { id, call } => {
                    self.admit_request(id, &outbox, &mut requests, &tracker, || {
                        call.submit(Some(&self.services.selfreg))
                            .map(PendingReply::Selfreg)
                    })
                }
                Action::Read { id, request } => {
                    self.admit_request(id, &outbox, &mut requests, &tracker, || {
                        self.services
                            .queries
                            .submit_read(request)
                            .map(PendingReply::Read)
                    })
                }
                Action::Write { id, request } => {
                    self.admit_request(id, &outbox, &mut requests, &tracker, || {
                        self.services
                            .writes
                            .submit(request)
                            .map(PendingReply::Write)
                    })
                }
                Action::Query { id, request } => {
                    let progress = Self::progress_sink(session, id, &outbox, progress_clock);
                    self.admit_request(id, &outbox, &mut requests, &tracker, || {
                        self.services
                            .queries
                            .submit_with_progress(request, progress)
                            .map(PendingReply::Query)
                    })
                }
                Action::Rules { id, request } => {
                    self.admit_request(id, &outbox, &mut requests, &tracker, || {
                        self.services
                            .queries
                            .submit_rule_read(request)
                            .map(PendingReply::Rules)
                    })
                }
                Action::Subscribe { id, subscription } => {
                    let connection = registration.as_ref().expect("subscribe follows hello").id;
                    self.admit_request(id, &outbox, &mut requests, &tracker, || {
                        self.registry
                            .submit_subscribe(
                                connection,
                                subscription,
                                Action::respond::<quartz_schema::topic::Subscribe>(
                                    id,
                                    quartz_schema::topic::SubscribeResponse {},
                                ),
                            )
                            .map(PendingReply::Subscribe)
                            .map_err(|_| ProtocolError::new(ErrorKind::Internal))
                    })
                }
                Action::Unsubscribe { id, subscription } => {
                    let connection = registration.as_ref().expect("unsubscribe follows hello").id;
                    self.admit_request(id, &outbox, &mut requests, &tracker, || {
                        self.registry
                            .submit_unsubscribe(connection, subscription)
                            .map(PendingReply::Unsubscribe)
                            .map_err(|_| ProtocolError::new(ErrorKind::Internal))
                    })
                }
                Action::BrowserHello {
                    id,
                    hello,
                    response,
                } => {
                    reader
                        .decoder_mut()
                        .set_max_frame_length(BROWSER_MAX_FRAME_LEN);
                    let submitted = self.services.writes.submit(
                        crate::persistence::dispatch::WriteRequest::RegisterBrowserStream(
                            hello.clone(),
                        ),
                    );
                    let stream_id = match submitted {
                        Ok(reply) => {
                            let persisted = tokio::select! {
                                () = outbox.closed() => return Ok(()),
                                received = reply => received,
                            };
                            match persisted
                                .map_err(|_| ProtocolError::new(ErrorKind::Internal))
                                .and_then(|result| result)
                            {
                                Ok(
                                    crate::persistence::dispatch::WriteResponse::BrowserStreamRegistered(
                                        stream_id,
                                    ),
                                ) => Ok(stream_id),
                                Ok(_) => Err(ProtocolError::new(ErrorKind::Internal)),
                                Err(error) => Err(error),
                            }
                        }
                        Err(error) => Err(error),
                    };
                    match stream_id {
                        Ok(stream_id) => {
                            let peer = BrowserPeer {
                                stream_id,
                                key: BrowserStreamKey {
                                    browser: hello.browser,
                                    profile_instance_id: hello.profile_instance_id,
                                },
                            };
                            let registered = tokio::select! {
                                () = outbox.closed() => return Ok(()),
                                result = self.registry.register_browser(peer.clone(), outbox.clone()) => result,
                            };
                            match registered {
                                Ok(reg) => {
                                    registration = Some(reg);
                                    browser_stream = Some(peer);
                                    Some(Action::respond::<quartz_protocol::Hello>(id, response))
                                }
                                Err(error) => {
                                    tracing::warn!(%error, "could not register browser stream");
                                    session.close();
                                    Some(Action::error_response(
                                        Some(id),
                                        ProtocolError::new(ErrorKind::Internal),
                                    ))
                                }
                            }
                        }
                        Err(error) => {
                            session.close();
                            Some(Action::error_response(Some(id), error))
                        }
                    }
                }
                Action::BrowserState { id, state } => {
                    if outbox.is_closed() {
                        return Ok(());
                    }
                    let peer = browser_stream
                        .as_ref()
                        .expect("browser state follows browser hello");
                    Some(
                        match self.services.browser.send_state(
                            peer.stream_id,
                            peer.key.clone(),
                            state,
                        ) {
                            Ok(()) => {
                                Action::respond::<quartz_schema::browser::BrowserStateRequest>(
                                    id,
                                    quartz_schema::status::AcceptedBody,
                                )
                            }
                            Err(error) => Action::error_response(Some(id), error),
                        },
                    )
                }
                Action::BrowserHostsStatus { id } => {
                    self.admit_request(id, &outbox, &mut requests, &tracker, || {
                        let streams = self.services.status.borrow().status.browser_streams.clone();
                        Ok(PendingReply::BrowserHosts(
                            self.services.browser_hosts.status(streams),
                        ))
                    })
                }
            };
            if let Some(response) = response {
                outbox.response(response).map_err(io::Error::other)?;
            }
            if session.closing() {
                return self.finish_closing(writer).await;
            }
        }
        Ok(())
    }
    fn progress_sink(
        session: &ConnectionSession,
        id: quartz_protocol::RequestId,
        outbox: &super::outbox::OutboxHandle,
        progress_clock: &ProgressClockConfig,
    ) -> quartz_data::query::progress::ProgressSink {
        if session.role() != Some(quartz_protocol::Role::Ui) {
            return quartz_data::query::progress::ProgressSink::disabled();
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(clock) = &progress_clock.clock {
            return quartz_data::query::progress::ProgressSink::with_clock(
                id.0,
                outbox.clone(),
                std::sync::Arc::clone(clock),
                quartz_data::query::progress::PROGRESS_FIRST_DELAY,
                quartz_data::query::progress::PROGRESS_INTERVAL,
            );
        }
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = progress_clock;
        quartz_data::query::progress::ProgressSink::new(id.0, outbox.clone())
    }
    fn admit_request<'connection>(
        &'connection self,
        id: quartz_protocol::RequestId,
        outbox: &super::outbox::OutboxHandle,
        requests: &mut PendingReplies<'connection>,
        tracker: &PendingTracker,
        admit: impl FnOnce() -> Result<PendingReply<'connection>, ProtocolError>,
    ) -> Option<quartz_protocol::Response> {
        if tracker.lock().expect("pending request lock").contains(&id) {
            return Some(Action::error_response(
                Some(id),
                ProtocolError::new(ErrorKind::BadRequest),
            ));
        }
        if requests.len() >= MAX_IN_FLIGHT_REQUESTS {
            return Some(Action::error_response(
                Some(id),
                ProtocolError::new(ErrorKind::Busy),
            ));
        }
        // Admission occurs before reading the next frame, independently of future polling order.
        match admit() {
            Err(error) => Some(Action::error_response(Some(id), error)),
            Ok(reply) => {
                tracker.lock().expect("pending request lock").insert(id);
                let registration = PendingRegistration {
                    id,
                    tracker: tracker.clone(),
                };
                let outbox = outbox.clone();
                requests.push(Box::pin(async move {
                    let response = reply.receive(id).await?;
                    drop(registration);
                    if let Some(response) = response {
                        outbox.response(response).map_err(io::Error::other)?;
                    }
                    Ok(())
                }));
                None
            }
        }
    }
    async fn next_frame<R: AsyncRead + Unpin>(
        &self,
        reader: &mut FramedRead<R, LengthDelimitedCodec>,
        session: &ConnectionSession,
        hello_deadline: tokio::time::Instant,
    ) -> Option<io::Result<BytesMut>> {
        if session.hello_pending() {
            match tokio::time::timeout_at(hello_deadline, reader.next()).await {
                Ok(received) => received,
                Err(error) => {
                    tracing::debug!(%error, "pipe hello deadline expired; closing connection");
                    None
                }
            }
        } else {
            reader.next().await
        }
    }
    async fn finish_closing(&self, writer: &mut OutboxTask) -> io::Result<()> {
        let outcome = tokio::time::timeout(self.timeouts.close_flush, writer.finish()).await;
        match outcome {
            Ok(result) => result,
            Err(error) => {
                tracing::debug!(%error, "pipe final response deadline expired; closing connection");
                Ok(())
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{ipc::StatusPublisher, persistence::query_dispatch::test_support::TestDatabase};
    use futures_util::SinkExt;
    use quartz_protocol::{HelloRole, RequestId, ResponseOutcome};
    use std::sync::Arc;

    /// Keeps in-memory connection tests independent of production close deadlines.
    const TEST_CLOSE_TIMEOUT: Duration = Duration::from_millis(20);
    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime")
    }
    fn connection(database: &TestDatabase, status: &StatusPublisher) -> Connection {
        Connection {
            services: Services {
                selfreg: crate::core::app::SelfregPort::unavailable(),
                icons: crate::app_icons::IconPort::unavailable(),
                summary: crate::core::app::ports::summary::SummaryTask::channel(
                    std::sync::Arc::new(|| {}),
                )
                .task,
                timed: crate::ipc::TimedPolicyPort::unavailable(),
                queries: database.port.clone(),
                writes: crate::ipc::WriteChannel::new().port,
                versions: database.versions.clone(),
                status: status.subscribe(),
                browser_streams: status.browser_streams(),
                browser: crate::ipc::browser::BrowserCapturePort::noop(),
                browser_hosts: crate::core::browser_hosts::test_support::in_memory_browser_hosts(),
                ui: Arc::new(|_| Ok(())),
            },
            registry: RegistryHandle::start(
                status.subscribe(),
                database.versions.clone(),
                Arc::new(|_| Ok(())),
                status.browser_streams(),
                crate::ipc::browser::BrowserCapturePort::noop(),
            ),
            peer_pid: ProcessId::new(std::process::id()),
            timeouts: ConnectionTimeouts {
                hello: HELLO_TIMEOUT,
                close_flush: TEST_CLOSE_TIMEOUT,
            },
        }
    }
    #[tokio::test]
    async fn settings_get_uses_query_channel_while_writer_is_full() {
        use crate::persistence::dispatch::{
            TestCommit, WRITE_CHANNEL_CAPACITY, WriteChannel, WriteRequest,
        };
        use quartz_schema::settings::{AutostartEnabled, EffectiveUiSettings, SettingsResponse};
        let database = TestDatabase::start();
        let status = StatusPublisher::new(quartz_schema::InstanceId("settings-read".into()));
        let writes = WriteChannel::new();
        let mut pending = Vec::new();
        for _ in 0..WRITE_CHANNEL_CAPACITY {
            pending.push(
                writes
                    .port
                    .submit(WriteRequest::BumpMetadata {
                        outcome: TestCommit::Commit,
                    })
                    .expect("fill writer"),
            );
        }
        let system = EffectiveUiSettings {
            resident: Default::default(),
            prewarm: Default::default(),
            ui_language: quartz_schema::state::UiLanguage::English,
            locale: None,
        };
        let (autostart, run_key) =
            crate::core::autostart::test_support::in_memory_autostart(r"C:\Quartz\quartz.exe");
        autostart
            .set(AutostartEnabled::Enabled)
            .expect("enable autostart");
        let mut connection = connection(&database, &status);
        connection.services.writes = writes.port;
        connection.services.queries =
            crate::persistence::settings::query_port(database.port.clone(), system, autostart);
        let mut client = MemoryClient::connect(
            connection,
            HelloRole::Ui {
                ui: quartz_schema::UiHello {
                    state: quartz_schema::UiState::Visible,
                },
            },
        )
        .await;
        client
            .send_batch([quartz_protocol::Request {
                id: RequestId(2),
                op: quartz_protocol::Op::SettingsGet,
                body: serde_json::json!({}),
            }])
            .await;
        let response = tokio::time::timeout(HELLO_TIMEOUT, client.next())
            .await
            .expect("settings reply without writer progress");
        let Envelope::Response(response) = response else {
            panic!("settings response");
        };
        assert_eq!(response.id, Some(RequestId(2)));
        let ResponseOutcome::Ok { body } = response.outcome else {
            panic!("successful settings read");
        };
        let response: SettingsResponse = serde_json::from_value(body).expect("settings body");
        assert_eq!(response.effective, system);
        assert_eq!(response.autostart, AutostartEnabled::Enabled);
        assert!(response.selfreg.is_some());
        let read_bytes = serde_json::to_vec(&quartz_data::query::read::ReadResponse::Settings(
            response.clone(),
        ))
        .expect("read bytes");
        let write_bytes = serde_json::to_vec(
            &crate::persistence::dispatch::WriteResponse::Settings(response),
        )
        .expect("existing response bytes");
        assert_eq!(
            read_bytes, write_bytes,
            "read and write wrappers preserve SettingsResponse bytes"
        );
        assert_eq!(writes.receiver.len(), WRITE_CHANNEL_CAPACITY);
        assert!(
            run_key.raw().is_some(),
            "reading preserves autostart registration"
        );
        client.close().await;
    }

    #[tokio::test]
    async fn app_icon_round_trip_with_fake_extractor_does_not_block_queries() {
        let database = TestDatabase::start();
        let status = StatusPublisher::new(quartz_schema::InstanceId("icons".into()));
        let mut connection = connection(&database, &status);
        let png = crate::app_icons::tests::encode_rgba(1, 1, &[12, 34, 56, 128]).expect("PNG");
        let expected = png.clone();
        let (release, wait) = crossbeam_channel::bounded::<()>(1);
        connection.services.icons = crate::app_icons::IconPort::with_loader(Box::new(move |id| {
            if id.0 == 7 {
                wait.recv().expect("release fake extractor");
                Some(png.clone())
            } else {
                None
            }
        }));
        let mut client = MemoryClient::connect(
            connection,
            HelloRole::Ui {
                ui: quartz_schema::UiHello {
                    state: quartz_schema::UiState::Visible,
                },
            },
        )
        .await;
        client
            .send_batch([
                quartz_protocol::Request {
                    id: RequestId(2),
                    op: quartz_protocol::Op::AppIcon,
                    body: serde_json::json!({"app_id":7}),
                },
                quartz_protocol::Request {
                    id: RequestId(3),
                    op: quartz_protocol::Op::CoreStatus,
                    body: serde_json::json!({}),
                },
            ])
            .await;
        let Envelope::Response(response) = client.next().await else {
            panic!("status response");
        };
        assert_eq!(
            response.id,
            Some(RequestId(3)),
            "query completes while extraction is stalled"
        );
        release.send(()).expect("release");
        let Envelope::Response(response) = client.next().await else {
            panic!("icon response");
        };
        assert_eq!(response.id, Some(RequestId(2)));
        let ResponseOutcome::Ok { body } = response.outcome else {
            panic!("successful icon");
        };
        let icon: quartz_schema::app_icon::AppIconResponse =
            serde_json::from_value(body).expect("icon body");
        assert_eq!(icon.png, Some(expected));
        client
            .send_batch([quartz_protocol::Request {
                id: RequestId(4),
                op: quartz_protocol::Op::AppIcon,
                body: serde_json::json!({"app_id":8}),
            }])
            .await;
        let Envelope::Response(response) = client.next().await else {
            panic!("none response");
        };
        let ResponseOutcome::Ok { body } = response.outcome else {
            panic!("successful absence");
        };
        assert_eq!(
            serde_json::from_value::<quartz_schema::app_icon::AppIconResponse>(body)
                .expect("none body")
                .png,
            None
        );
        client.close().await;
    }

    #[tokio::test]
    async fn buffered_writes_are_admitted_in_frame_order_before_replies() {
        let database = TestDatabase::start();
        let status = StatusPublisher::new(quartz_schema::InstanceId("ordered-writes".into()));
        let writes = crate::ipc::WriteChannel::new();
        let mut connection = connection(&database, &status);
        connection.services.writes = writes.port.with_settings(
            quartz_schema::settings::EffectiveUiSettings {
                resident: Default::default(),
                prewarm: Default::default(),
                ui_language: quartz_schema::state::UiLanguage::English,
                locale: None,
            },
            std::sync::Arc::new(|_| Ok(())),
            crate::core::autostart::test_support::in_memory_autostart(r"C:\Quartz\quartz.exe").0,
        );
        let mut client = MemoryClient::connect(
            connection,
            HelloRole::Ui {
                ui: quartz_schema::UiHello {
                    state: quartz_schema::UiState::Visible,
                },
            },
        )
        .await;
        client
            .send_batch([
                quartz_protocol::Request {
                    id: RequestId(2),
                    op: quartz_protocol::Op::SettingsSet,
                    body: serde_json::json!({"resident":{"enabled":false}}),
                },
                quartz_protocol::Request {
                    id: RequestId(3),
                    op: quartz_protocol::Op::SettingsSet,
                    body: serde_json::json!({"resident":{"enabled":true}}),
                },
            ])
            .await;
        let mut admitted = Vec::new();
        for expected in [
            quartz_schema::settings::ResidentEnabled::Disabled,
            quartz_schema::settings::ResidentEnabled::Enabled,
        ] {
            let command = tokio::time::timeout(HELLO_TIMEOUT, async {
                loop {
                    if let Ok(command) = writes.receiver.try_recv() {
                        break command;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("write admitted without awaiting prior reply");
            assert!(
                matches!(&command.request, crate::persistence::dispatch::WriteRequest::SettingsSet(update) if update.resident.is_some_and(|resident| resident.enabled == Some(expected)))
            );
            admitted.push(command);
        }
        for command in admitted {
            command
                .reply
                .send(Ok(crate::persistence::dispatch::WriteResponse::Accepted(
                    quartz_schema::status::AcceptedBody,
                )))
                .expect("fake write reply");
        }
        client.close().await;
    }

    #[tokio::test]
    async fn buffered_subscribe_then_unsubscribe_leaves_no_date_subscription() {
        let database = TestDatabase::start();
        let status =
            StatusPublisher::new(quartz_schema::InstanceId("ordered-subscriptions".into()));
        let mut fixture = quartz_data::store::test_support::query::QueryFixture::new(1);
        let snapshots =
            quartz_domain::rules::registry::RuleRegistry::from_state(Default::default())
                .expect("rules")
                .snapshots();
        let mut versions = crate::persistence::version_dispatch::VersionPublisher::open(
            &mut fixture.store,
            snapshots,
        )
        .expect("versions");
        let mut connection = connection(&database, &status);
        connection.services.versions = versions.port.clone();
        connection.registry = crate::ipc::start_registry(&connection.services);
        let mut client = MemoryClient::connect(
            connection,
            HelloRole::Ui {
                ui: quartz_schema::UiHello {
                    state: quartz_schema::UiState::Visible,
                },
            },
        )
        .await;
        client
            .send_batch([
                quartz_protocol::Request {
                    id: RequestId(2),
                    op: quartz_protocol::Op::Subscribe,
                    body: serde_json::json!({"topics":["day:2025-01-02"]}),
                },
                quartz_protocol::Request {
                    id: RequestId(3),
                    op: quartz_protocol::Op::Unsubscribe,
                    body: serde_json::json!({"topics":["day:2025-01-02"]}),
                },
            ])
            .await;
        // Installation requests one date, then removal requests the empty date set.
        for _ in 0..2 {
            let command = tokio::time::timeout(HELLO_TIMEOUT, async {
                loop {
                    if let Ok(command) = versions.publisher.requests.try_recv() {
                        break command;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("ordered version subscription update");
            versions
                .publisher
                .receive(&mut fixture.store, command)
                .expect("version command");
        }
        let mut responses = std::collections::BTreeSet::new();
        while responses.len() < 2 {
            if let Envelope::Response(response) = client.next().await {
                assert!(matches!(response.outcome, ResponseOutcome::Ok { .. }));
                responses.insert(response.id);
            }
        }
        assert!(
            versions.port.updates.borrow().days.is_empty(),
            "unsubscribe must follow subscribe admission"
        );
        client.close().await;
    }

    #[tokio::test]
    async fn pending_request_limit_returns_busy_before_admission() {
        let database = TestDatabase::start();
        let status = StatusPublisher::new(quartz_schema::InstanceId("request-limit".into()));
        let connection = connection(&database, &status);
        let writer = OutboxTask::spawn(tokio::io::sink());
        let mut requests = PendingReplies::new();
        for _ in 0..MAX_IN_FLIGHT_REQUESTS {
            requests.push(Box::pin(std::future::pending()));
        }
        let response = connection
            .admit_request(
                RequestId(2),
                &writer.handle,
                &mut requests,
                &PendingTracker::default(),
                || panic!("over-limit request must not enter an application queue"),
            )
            .expect("busy response");
        assert!(
            matches!(response.outcome, ResponseOutcome::Err { error } if error.kind == ErrorKind::Busy)
        );
        assert_eq!(requests.len(), MAX_IN_FLIGHT_REQUESTS);
    }

    #[tokio::test]
    async fn pending_query_write_and_browser_hosts_do_not_delay_status_or_disconnect_cancellation()
    {
        let database = TestDatabase::start();
        let status = StatusPublisher::new(quartz_schema::InstanceId("pending-disconnect".into()));
        let queries = crate::persistence::query_dispatch::QueryChannel::new();
        let writes = crate::ipc::WriteChannel::new();
        let mut connection = connection(&database, &status);
        connection.services.queries = queries.port;
        connection.services.writes = writes.port;
        let mut client = MemoryClient::connect(
            connection,
            HelloRole::Ui {
                ui: quartz_schema::UiHello {
                    state: quartz_schema::UiState::Visible,
                },
            },
        )
        .await;
        for request in [
            quartz_protocol::Request {
                id: RequestId(2),
                op: quartz_protocol::Op::QueryDay,
                body: serde_json::json!({"local_date":"2025-01-02"}),
            },
            quartz_protocol::Request {
                id: RequestId(3),
                op: quartz_protocol::Op::CategoriesCreate,
                body: serde_json::json!({"entity":{"uuid":"8c7349cc-6d32-4ed2-8abe-941acb2dc212","name":"Pending","color":"cat.8","tendency":"neutral"}}),
            },
            quartz_protocol::Request {
                id: RequestId(5),
                op: quartz_protocol::Op::BrowserHostsStatus,
                body: serde_json::json!({}),
            },
        ] {
            let payload =
                quartz_protocol::encode_json(&Envelope::Request(request)).expect("request");
            client
                .frames
                .send(payload.as_slice())
                .await
                .expect("queue request");
        }
        let pending_query = tokio::time::timeout(HELLO_TIMEOUT, async {
            loop {
                if let Ok(command) = queries.receiver.try_recv() {
                    break command;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("query admitted");
        let pending_write = tokio::time::timeout(HELLO_TIMEOUT, async {
            loop {
                if let Ok(command) = writes.receiver.try_recv() {
                    break command;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("later write admitted without query completion");
        tokio::time::timeout(
            TEST_CLOSE_TIMEOUT,
            client.request(4, quartz_protocol::Op::CoreStatus, serde_json::json!({})),
        )
        .await
        .expect("status is independent of pending work");
        tokio::time::timeout(TEST_CLOSE_TIMEOUT, client.close())
            .await
            .expect("disconnect is observed promptly");
        let crate::persistence::query_dispatch::QueryCommand::Run(
            crate::persistence::query_dispatch::QueryWork::Query { reply, .. },
        ) = pending_query
        else {
            panic!("query command");
        };
        assert!(
            reply.is_closed(),
            "disconnect cancels read-only database work"
        );
        assert!(
            pending_write.reply.is_closed(),
            "disconnect drops the response without waiting for persistence"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn flushed_final_response_releases_connection_without_grace_delay() {
        let database = TestDatabase::start();
        let status = StatusPublisher::new(quartz_schema::InstanceId("close-test".into()));
        let mut writer = OutboxTask::spawn(tokio::io::sink());
        writer
            .handle
            .response(Action::respond::<quartz_schema::status::UiOpenRequest>(
                RequestId(1),
                quartz_schema::status::AcceptedBody,
            ))
            .expect("final response");
        let started = tokio::time::Instant::now();
        connection(&database, &status)
            .finish_closing(&mut writer)
            .await
            .expect("finish");
        assert_eq!(
            tokio::time::Instant::now(),
            started,
            "flushed frame must release the slot immediately"
        );
        writer.stop().await.expect("stop");
    }

    #[test]
    fn final_response_timeout_aborts_a_stalled_writer() {
        runtime().block_on(async {
            let database = TestDatabase::start();
            let status = StatusPublisher::new(quartz_schema::InstanceId("memory-test".into()));
            let (write, _read) = tokio::io::duplex(1);
            let mut writer = OutboxTask::spawn(write);
            writer
                .handle
                .response(quartz_protocol::Response {
                    id: Some(RequestId(1)),
                    outcome: ResponseOutcome::Ok {
                        body: serde_json::json!({}),
                    },
                })
                .expect("queue final response");
            let outbox = writer.handle.clone();
            connection(&database, &status)
                .finish_closing(&mut writer)
                .await
                .expect("bounded close");
            writer.stop().await.expect("cancel timed-out writer");
            assert!(
                outbox.is_closed(),
                "timed-out writer releases its transport"
            );
        });
    }
    use super::test_support::MemoryClient;
    #[tokio::test]
    async fn ui_hello_close_and_targeted_control_use_the_same_connection_identity() {
        use crate::ipc::{UiCommand, registry::ConnectionId};
        use quartz_protocol::ControlOp;
        use quartz_schema::{UiHello, UiState};
        let database = TestDatabase::start();
        let status = StatusPublisher::new(quartz_schema::InstanceId("ui-lifecycle".into()));
        let (send, mut commands) =
            tokio::sync::mpsc::channel(crate::core::app::ports::MAIN_COMMAND_CAPACITY);
        let mut services = connection(&database, &status).services;
        services.ui =
            Arc::new(move |command| send.try_send(command).map_err(|_| crate::ipc::QueueUiError));
        let registry = crate::ipc::start_registry(&services);
        const VERIFIED_PID: ProcessId = ProcessId::new(42);
        let make_connection = || Connection {
            services: services.clone(),
            registry: registry.clone(),
            timeouts: ConnectionTimeouts::default(),
            peer_pid: VERIFIED_PID,
        };
        let mut cli = MemoryClient::connect(make_connection(), HelloRole::Cli).await;
        assert!(
            commands.try_recv().is_err(),
            "CLI hello emits no UI registration"
        );
        for phase in [UiState::Starting, UiState::Prewarming, UiState::Visible] {
            let mut first = MemoryClient::connect(
                make_connection(),
                HelloRole::Ui {
                    ui: UiHello { state: phase },
                },
            )
            .await;
            let UiCommand::Registered {
                connection: registered,
                pid,
                state,
                ..
            } = commands.recv().await.expect("UI registration")
            else {
                panic!("registered command")
            };
            assert_eq!(pid, VERIFIED_PID, "verified transport PID is reported");
            assert_eq!(state, phase);
            let mut second = MemoryClient::connect(
                make_connection(),
                HelloRole::Ui {
                    ui: UiHello {
                        state: UiState::Visible,
                    },
                },
            )
            .await;
            let UiCommand::Registered {
                connection: other, ..
            } = commands.recv().await.expect("second registration")
            else {
                panic!("registered command")
            };
            assert_ne!(registered, other);
            for op in [ControlOp::UiShow, ControlOp::UiActivate] {
                registry
                    .target_control(registered, op)
                    .expect("target control");
                first.control(op).await;
                second.quiet().await;
                cli.quiet().await;
            }
            first
                .request(2, quartz_protocol::Op::UiFirstFrame, serde_json::json!({}))
                .await;
            assert_eq!(
                commands.recv().await,
                Some(UiCommand::FirstFrame {
                    connection: registered
                })
            );
            first
                .request(3, quartz_protocol::Op::UiHidden, serde_json::json!({}))
                .await;
            assert_eq!(
                commands.recv().await,
                Some(UiCommand::Hidden {
                    connection: registered
                })
            );
            registry
                .target_control(registered, ControlOp::UiShutdown)
                .expect("expire selected prewarm connection");
            first.control(ControlOp::UiShutdown).await;
            second.quiet().await;
            cli.quiet().await;
            registry
                .control(ControlOp::UiShutdown)
                .expect("broadcast shutdown");
            first.control(ControlOp::UiShutdown).await;
            second.control(ControlOp::UiShutdown).await;
            cli.quiet().await;
            first.close().await;
            assert_eq!(
                commands.recv().await,
                Some(UiCommand::Unregistered {
                    connection: registered
                })
            );
            registry
                .target_control(registered, ControlOp::UiActivate)
                .expect("stale target");
            registry
                .target_control(ConnectionId::for_test(u64::MAX), ControlOp::UiShow)
                .expect("unknown target");
            registry
                .target_control(other, ControlOp::UiShutdown)
                .expect("targeted prewarm shutdown");
            second.control(ControlOp::UiShutdown).await;
            cli.quiet().await;
            registry
                .control(ControlOp::UiActivate)
                .expect("reject broadcast activation");
            second.quiet().await;
            second.close().await;
            assert_eq!(
                commands.recv().await,
                Some(UiCommand::Unregistered { connection: other })
            );
        }
        cli.close().await;
        registry.outboxes().await.expect("cleanup barrier");
        assert!(
            commands.try_recv().is_err(),
            "no duplicate unregister notifications"
        );
    }

    #[tokio::test]
    async fn ui_preview_executes_on_the_database_query_worker() {
        use quartz_protocol::{Op, Request};
        let database = TestDatabase::start();
        let status = StatusPublisher::new(quartz_schema::InstanceId("preview-worker".into()));
        let mut client = MemoryClient::connect(
            connection(&database, &status),
            HelloRole::Ui {
                ui: quartz_schema::UiHello {
                    state: quartz_schema::UiState::Visible,
                },
            },
        )
        .await;
        client
            .send_batch([Request {
                id: RequestId(2),
                op: Op::RulesPreview,
                body: serde_json::json!({
                    "mutation": {
                        "op": "rules_text.import",
                        "body": {
                            "key": "user.worker",
                            "base_version": 0,
                            "text": "format='quartz-rules/1'\n[set]\nkey='user.worker'\nkind='classification'\nname='Worker'\n"
                        }
                    },
                    "start_date": "2025-01-02",
                    "end_date": "2025-01-03"
                }),
            }])
            .await;
        let Envelope::Response(response) = client.next().await else {
            panic!("preview response")
        };
        let ResponseOutcome::Ok { body } = response.outcome else {
            panic!("preview success")
        };
        let preview: quartz_schema::rules::RulesPreviewResponse =
            serde_json::from_value(body).expect("typed response");
        assert_eq!(preview.totals.after.active_ms, 4000);
        client.close().await;
    }

    #[tokio::test]
    async fn slow_multi_day_query_emits_monotonic_progress_only_for_ui_and_before_response() {
        use quartz_protocol::{Op, Request};
        use std::sync::atomic::{AtomicU64, Ordering};

        let database = TestDatabase::start();
        let status = StatusPublisher::new(quartz_schema::InstanceId("query-progress".into()));
        let range_body = serde_json::json!({
            "start_date": "2025-01-02",
            "end_date": "2025-01-06",
            "bucket": "day",
            "dimensions": ["category"],
        });

        let ui_ticks = Arc::new(AtomicU64::new(0));
        let mut ui = MemoryClient::connect_with_progress_clock(
            connection(&database, &status),
            HelloRole::Ui {
                ui: quartz_schema::UiHello {
                    state: quartz_schema::UiState::Visible,
                },
            },
            Arc::new(move || {
                let step = ui_ticks.fetch_add(1, Ordering::Relaxed) + 1;
                Duration::from_millis(step * 250)
            }),
        )
        .await;
        ui.send_batch([Request {
            id: RequestId(2),
            op: Op::QueryRange,
            body: range_body.clone(),
        }])
        .await;
        let mut progress_done = Vec::new();
        let response = loop {
            match ui.next().await {
                Envelope::Progress(progress) => {
                    assert_eq!(progress.id, RequestId(2));
                    assert_eq!(progress.total, 4);
                    assert!(progress.done <= progress.total);
                    if let Some(&previous) = progress_done.last() {
                        assert!(progress.done > previous, "progress must be monotonic");
                    }
                    progress_done.push(progress.done);
                }
                Envelope::Response(response) => break response,
                other => panic!("expected progress or response, got {other:?}"),
            }
        };
        assert_eq!(response.id, Some(RequestId(2)));
        assert!(matches!(response.outcome, ResponseOutcome::Ok { .. }));
        assert_eq!(progress_done, [1, 2, 3]);
        // Single-day queries never emit progress even on a UI connection.
        ui.request(
            3,
            Op::QueryDay,
            serde_json::json!({"local_date":"2025-01-02"}),
        )
        .await;
        ui.close().await;

        let cli_ticks = Arc::new(AtomicU64::new(0));
        let mut cli = MemoryClient::connect_with_progress_clock(
            connection(&database, &status),
            HelloRole::Cli,
            Arc::new(move || {
                let step = cli_ticks.fetch_add(1, Ordering::Relaxed) + 1;
                Duration::from_millis(step * 250)
            }),
        )
        .await;
        cli.send_batch([Request {
            id: RequestId(2),
            op: Op::QueryRange,
            body: range_body,
        }])
        .await;
        let Envelope::Response(response) = cli.next().await else {
            panic!("CLI connection must never receive progress frames")
        };
        assert_eq!(response.id, Some(RequestId(2)));
        assert!(matches!(response.outcome, ResponseOutcome::Ok { .. }));
        cli.close().await;
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(all(not(test), feature = "test-support"))]
pub use test_support as tests;
