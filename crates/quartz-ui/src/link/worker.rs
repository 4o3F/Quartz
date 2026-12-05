//! One-attempt connection lifecycle and request handling on the pipe thread.

mod commands;
mod days;
mod lifecycle;
mod requests;
mod selfreg;

use self::days::DaySubscriptions;
use self::requests::{Completion, Pending, Requests, Submission};
use self::selfreg::SelfregRefresh;
use super::{
    BRIDGE_CAPACITY, Command, ConnectionState, InitialConnection, LinkEvent, Reply,
    SendUiEventError, StartCoreError, TopicChange,
};
use crate::failure::Failure;
use crate::request::RequestCoreError;
use quartz_pipe::{AsyncCoreClient, CallCoreError, IncomingFrame, RESPONSE_TIMEOUT};
use quartz_protocol::{
    ControlBody, JsonValue, Op, Response, ResponseOutcome, client_request::CoreRequest,
};
use quartz_schema::{
    UiState,
    status::UiHiddenRequest,
    topic::{Subscribe, Topic, Unsubscribe},
};
use tokio::{
    net::windows::named_pipe::NamedPipeClient,
    sync::{mpsc, oneshot},
    time::Instant,
};

type Client = AsyncCoreClient<NamedPipeClient>;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameStatus {
    Awaiting,
    Drawn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HiddenNotice {
    Idle,
    Pending,
}
pub(super) struct Worker {
    commands: mpsc::Receiver<Command>,
    // Loaders never enqueue behind UI intents in the externally bounded command queue.
    loader_requests: mpsc::Receiver<Command>,
    loader_link: super::Link,
    events: mpsc::Sender<LinkEvent>,
    initial: InitialConnection,
    hello_state: UiState,
    topics: Vec<Topic>,
    frame: FrameStatus,
    hidden_notice: HiddenNotice,
    requests: Requests,
    selfreg_refresh: SelfregRefresh,
    day: DaySubscriptions,
    details: Option<super::details::DetailLoader>,
    #[cfg(test)]
    pub(super) name: Option<quartz_pipe::PipeName>,
    #[cfg(test)]
    pub(super) launcher: Option<oneshot::Sender<()>>,
    #[cfg(test)]
    pub(super) initial_failure: Option<CallCoreError>,
}
impl Worker {
    pub(super) fn new(
        commands: mpsc::Receiver<Command>,
        events: mpsc::Sender<LinkEvent>,
        initial: InitialConnection,
    ) -> Self {
        let (sender, loader_requests) = mpsc::channel(BRIDGE_CAPACITY);
        Self {
            commands,
            loader_requests,
            loader_link: super::Link { commands: sender },
            events,
            initial,
            hello_state: UiState::Starting,
            topics: vec![Topic::State],
            frame: FrameStatus::Awaiting,
            hidden_notice: HiddenNotice::Idle,
            requests: Requests::default(),
            selfreg_refresh: SelfregRefresh::Idle,
            day: DaySubscriptions::new(),
            details: None,
            #[cfg(test)]
            name: None,
            #[cfg(test)]
            launcher: None,
            #[cfg(test)]
            initial_failure: None,
        }
    }
    pub(super) fn with_hello_state(mut self, state: UiState) -> Self {
        self.hello_state = state;
        self.day.set_hello_state(state);
        self
    }
    pub(super) async fn run(mut self) {
        let closed = self.events.clone();
        tokio::select! {
            () = closed.closed() => {},
            result = self.run_inner() => { if let Err(SendUiEventError) = result { tracing::debug!("UI event receiver closed"); } },
        }
        self.fail_pending();
    }
    async fn connected(&mut self, client: &mut Client) -> Result<(), CallCoreError> {
        loop {
            while self.requests.has_wire_capacity() {
                let Some(submission) = self.requests.waiting.pop_front() else {
                    break;
                };
                self.submit(
                    client,
                    submission.op,
                    submission.body,
                    submission.completion,
                )
                .await?;
            }
            if self.requests.can_admit()
                && let Some(change) = self.selfreg_refresh.start()
            {
                let topics = vec![Topic::Selfreg];
                let (op, body) = match change {
                    TopicChange::Unsubscribe => (Op::Unsubscribe, Unsubscribe { topics }.body()),
                    TopicChange::Subscribe => (Op::Subscribe, Subscribe { topics }.body()),
                };
                let body = body.map_err(|source| CallCoreError::EncodeBody { source })?;
                self.submit(client, op, body, Completion::SelfregRefresh { change })
                    .await?;
            }
            if self.hidden_notice == HiddenNotice::Pending && self.requests.can_admit() {
                let body = (UiHiddenRequest {})
                    .body()
                    .map_err(|source| CallCoreError::EncodeBody { source })?;
                self.hidden_notice = HiddenNotice::Idle;
                self.submit(client, Op::UiHidden, body, Completion::Hidden)
                    .await?;
            }
            let deadline = self
                .requests
                .pending
                .values()
                .map(|pending| pending.deadline)
                .min();
            tokio::select! {
                command = self.commands.recv(), if self.requests.can_admit() => {
                    let Some(command) = command else { return Ok(()); };
                    self.handle_command(client, command).await?;
                }
                request = self.loader_requests.recv(), if self.requests.can_admit() => {
                    if let Some(request) = request { self.handle_command(client, request).await?; }
                }
                () = Requests::wait_cancellation(&mut self.requests.pending) => self.requests.release_cancelled(),
                incoming = client.receive() => self.handle_frame(incoming).await?,
                () = Self::wait_deadline(deadline) => self.expire_requests(client).await?,
            }
        }
    }
    async fn handle_frame(
        &mut self,
        incoming: Result<IncomingFrame, CallCoreError>,
    ) -> Result<(), CallCoreError> {
        let incoming = match incoming {
            Ok(frame) => frame,
            Err(error) if error.ends_connection() => return Err(error),
            Err(error) => {
                tracing::warn!(%error, "discarded invalid core frame");
                return Ok(());
            }
        };
        match incoming {
            IncomingFrame::Response(response) => self.handle_response(response).await?,
            IncomingFrame::Progress(progress) => {
                if let Some(pending) = self.requests.pending.get_mut(&progress.id) {
                    pending.deadline = Instant::now() + RESPONSE_TIMEOUT;
                    if let Completion::Request {
                        progress: Some(observer),
                        ..
                    } = &pending.completion
                    {
                        observer.send(progress);
                    }
                }
            }
            IncomingFrame::Event(event) => {
                let event = match event.topic {
                    Topic::Selfreg => super::selfreg::decode_snapshot(event.body),
                    Topic::State => serde_json::from_value(event.body).map(LinkEvent::State),
                    Topic::Day(_) => serde_json::from_value(event.body).map(LinkEvent::Day),
                    Topic::Control => serde_json::from_value::<ControlBody>(event.body)
                        .and_then(super::selfreg::decode_control),
                };
                match event {
                    Ok(event) => {
                        if matches!(
                            &event,
                            LinkEvent::OpenReview(_)
                                | LinkEvent::Control(
                                    quartz_protocol::ControlOp::UiShow
                                        | quartz_protocol::ControlOp::UiActivate
                                )
                        ) {
                            self.day.show();
                        }
                        if let LinkEvent::Day(changed) = &event {
                            self.day.changed(changed.date);
                        }
                        if let LinkEvent::Day(changed) = &event
                            && let Some(loader) = &self.details
                        {
                            loader.changed(changed.date);
                        }
                        if self.emit(event).await.is_err() {
                            self.commands.close();
                        }
                    }
                    Err(_) => tracing::warn!("discarded invalid core event body"),
                }
            }
        }
        Ok(())
    }
    async fn handle_response(&mut self, response: Response) -> Result<(), CallCoreError> {
        let Some(id) = response.id else {
            tracing::warn!("discarded response without request identity");
            return Ok(());
        };
        let Some(pending) = self.requests.pending.remove(&id) else {
            tracing::debug!(?id, "discarded response for retired UI request");
            return Ok(());
        };
        let result = match response.outcome {
            ResponseOutcome::Ok { body } => Ok(body),
            ResponseOutcome::Err { error } => Err(RequestCoreError::Call {
                source: CallCoreError::Protocol { kind: error.kind },
            }),
        };
        self.complete(pending.completion, result).await
    }
    async fn expire_requests(&mut self, client: &mut Client) -> Result<(), CallCoreError> {
        let now = Instant::now();
        let expired: Vec<_> = self
            .requests
            .pending
            .iter()
            .filter(|entry| entry.1.deadline <= now)
            .map(|entry| *entry.0)
            .collect();
        for id in expired {
            let pending = self
                .requests
                .pending
                .remove(&id)
                .expect("expired request is pending");
            client.retire_request(id);
            self.complete(pending.completion, Err(RequestCoreError::Timeout))
                .await?;
        }
        Ok(())
    }
    async fn wait_deadline(deadline: Option<Instant>) {
        match deadline {
            Some(deadline) => tokio::time::sleep_until(deadline).await,
            None => std::future::pending().await,
        }
    }
    async fn submit(
        &mut self,
        client: &mut Client,
        op: Op,
        body: JsonValue,
        completion: Completion,
    ) -> Result<(), CallCoreError> {
        if !self.requests.has_wire_capacity() {
            self.requests.waiting.push_back(Submission {
                op,
                body,
                completion,
            });
            return Ok(());
        }
        match client.send_request(op, body).await {
            Ok(id) => {
                self.requests.pending.insert(
                    id,
                    Pending {
                        deadline: Instant::now() + RESPONSE_TIMEOUT,
                        completion,
                    },
                );
                Ok(())
            }
            Err(error) if error.ends_connection() => {
                completion.fail(RequestCoreError::Disconnected);
                Err(error)
            }
            Err(error) => {
                self.complete(completion, Err(RequestCoreError::Call { source: error }))
                    .await?;
                Ok(())
            }
        }
    }
    fn is_version_conflict(error: &RequestCoreError) -> bool {
        matches!(
            error,
            RequestCoreError::Call {
                source: CallCoreError::Protocol {
                    kind: quartz_protocol::ErrorKind::VersionConflict { .. }
                        | quartz_protocol::ErrorKind::SelfregStale { .. }
                }
            }
        )
    }
    fn reply_request(reply: Reply, result: Result<JsonValue, RequestCoreError>) {
        if reply.send(result).is_err() {
            tracing::debug!("UI request cancelled");
        }
    }
    fn reply_retry(
        reply: oneshot::Sender<Result<(), RequestCoreError>>,
        result: Result<(), RequestCoreError>,
    ) {
        if reply.send(result).is_err() {
            tracing::debug!("UI closed before retry result");
        }
    }
    fn reply_start(
        reply: oneshot::Sender<Result<(), StartCoreError>>,
        result: Result<(), StartCoreError>,
    ) {
        if reply.send(result).is_err() {
            tracing::debug!("UI closed before core startup result");
        }
    }
    fn fail_pending(&mut self) {
        self.selfreg_refresh = SelfregRefresh::Idle;
        self.requests.fail_pending();
    }
    fn update_topics(&mut self, change: TopicChange, topics: Vec<Topic>) {
        for topic in topics {
            match change {
                TopicChange::Subscribe if !self.topics.contains(&topic) => self.topics.push(topic),
                TopicChange::Unsubscribe => self.topics.retain(|active| *active != topic),
                TopicChange::Subscribe => {}
            }
        }
    }
    async fn report_failure(&self, failure: Failure) -> Result<(), SendUiEventError> {
        self.emit(LinkEvent::Connection(ConnectionState::Failed(failure)))
            .await
    }
    async fn emit(&self, event: LinkEvent) -> Result<(), SendUiEventError> {
        self.events.send(event).await.map_err(|_| SendUiEventError)
    }
}

#[cfg(test)]
mod tests;
