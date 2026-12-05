use super::{Client, FrameStatus, Worker};
use crate::failure::Failure;
use crate::link::{
    Command, ConnectionState, InitialConnection, LinkEvent, SendUiEventError, StartCoreError,
};
use crate::request::RequestCoreError;
use quartz_pipe::{CallCoreError, PipeClient};
use quartz_protocol::{HelloRole, JsonValue};
use quartz_schema::{UiHello, topic::Subscribe};

impl Worker {
    pub(super) async fn run_inner(&mut self) -> Result<(), SendUiEventError> {
        let mut client = match self.initial {
            InitialConnection::Connect => {
                self.emit(LinkEvent::Connection(ConnectionState::Connecting))
                    .await?;
                match self.connect().await {
                    Ok(client) => Some(client),
                    Err(error) => {
                        self.report_failure(Failure::from_connection(&error))
                            .await?;
                        None
                    }
                }
            }
            InitialConnection::AwaitAction => None,
        };
        loop {
            if let Some(mut connection) = client.take() {
                if let Err(error) = self.connected(&mut connection).await {
                    tracing::debug!(%error, "UI pipe transport ended");
                    self.fail_pending();
                    self.emit(LinkEvent::Disconnected).await?;
                }
                return Ok(());
            }
            let Some(command) = self.commands.recv().await else {
                return Ok(());
            };
            client = self.handle_idle_command(command).await?;
        }
    }
    async fn connect(&mut self) -> Result<Client, CallCoreError> {
        #[cfg(test)]
        if let Some(error) = self.initial_failure.take() {
            return Err(error);
        }
        #[cfg(test)]
        let pipe = PipeClient::open_named(
            self.name
                .as_ref()
                .expect("link tests require an isolated endpoint"),
        )
        .await;
        #[cfg(not(test))]
        let pipe = PipeClient::connect().await;
        let mut client = Client::new(
            pipe.map_err(|source| CallCoreError::Open { source })?
                .into_inner(),
        );
        let hello = client
            .handshake(HelloRole::Ui {
                ui: UiHello {
                    state: self.hello_state,
                },
            })
            .await?;
        client
            .call(&Subscribe {
                topics: self.topics.clone(),
            })
            .await?;
        if self.frame == FrameStatus::Drawn {
            self.first_frame(&mut client).await?;
        }
        if self
            .emit(LinkEvent::Connection(ConnectionState::Connected {
                instance_id: hello.instance_id,
                core_version: hello.core_version,
            }))
            .await
            .is_err()
        {
            self.commands.close();
        }
        Ok(client)
    }
    async fn handle_idle_command(
        &mut self,
        command: Command,
    ) -> Result<Option<Client>, SendUiEventError> {
        match command {
            Command::SelectDetails { reply, .. } => {
                if reply.send(Err(RequestCoreError::Disconnected)).is_err() {
                    tracing::debug!("detail selection cancelled");
                }
                Ok(None)
            }
            Command::LoadDay { generation, .. } => {
                self.emit(LinkEvent::DayLoaded {
                    generation,
                    result: Err(RequestCoreError::Disconnected.into()),
                })
                .await?;
                Ok(None)
            }
            Command::Retry { reply } => {
                self.emit(LinkEvent::Connection(ConnectionState::Connecting))
                    .await?;
                match self.connect().await {
                    Ok(client) => {
                        Self::reply_retry(reply, Ok(()));
                        Ok(Some(client))
                    }
                    Err(error) => {
                        self.report_failure(Failure::from_connection(&error))
                            .await?;
                        Self::reply_retry(reply, Err(RequestCoreError::Call { source: error }));
                        Ok(None)
                    }
                }
            }
            Command::StartCore { reply } => {
                self.emit(LinkEvent::Connection(ConnectionState::Connecting))
                    .await?;
                match self.start_core().await {
                    Ok(client) => {
                        Self::reply_start(reply, Ok(()));
                        Ok(Some(client))
                    }
                    Err(error) => {
                        self.report_failure(Failure::from_start(&error)).await?;
                        Self::reply_start(reply, Err(error));
                        Ok(None)
                    }
                }
            }
            Command::Request { reply, .. } => {
                Self::reply_request(reply, Err(RequestCoreError::Disconnected));
                Ok(None)
            }
            Command::Hidden => {
                self.day.set_hidden();
                self.frame = FrameStatus::Awaiting;
                tracing::warn!("discarded hidden notification while UI is disconnected");
                Ok(None)
            }
            Command::FirstFrame => {
                self.frame = FrameStatus::Drawn;
                Ok(None)
            }
            Command::Topics {
                change,
                topics,
                reply,
            } => {
                self.update_topics(change, topics);
                Self::reply_request(reply, Ok(JsonValue::Object(Default::default())));
                Ok(None)
            }
        }
    }
    async fn start_core(&mut self) -> Result<Client, StartCoreError> {
        let waiter = self
            .prepare_wait()
            .map_err(|source| StartCoreError::Connect { source })?;
        #[cfg(test)]
        match self.launcher.take() {
            Some(launched) => {
                launched.send(()).map_err(|_| StartCoreError::Closed)?;
            }
            None => return Err(StartCoreError::Closed),
        }
        #[cfg(not(test))]
        let mut child = StartCoreError::launch()?;
        let readiness = waiter
            .wait()
            .await
            .map_err(|source| StartCoreError::Connect {
                source: CallCoreError::Wait { source },
            });
        #[cfg(not(test))]
        if readiness.is_err()
            && let Some(status) = child
                .try_wait()
                .map_err(|source| StartCoreError::Launch { source })?
        {
            return Err(StartCoreError::Exited {
                code: status.code(),
            });
        }
        readiness?;
        let connection = self
            .connect()
            .await
            .map_err(|source| StartCoreError::Connect { source });
        #[cfg(not(test))]
        if connection.is_err()
            && let Some(status) = child
                .try_wait()
                .map_err(|source| StartCoreError::Launch { source })?
        {
            return Err(StartCoreError::Exited {
                code: status.code(),
            });
        }
        connection
    }
    fn prepare_wait(&self) -> Result<quartz_pipe::CoreReadyWaiter, CallCoreError> {
        #[cfg(test)]
        let name = self
            .name
            .as_ref()
            .expect("link tests require an isolated endpoint")
            .clone();
        #[cfg(not(test))]
        let name = quartz_pipe::ProcessIdentity::current()
            .map_err(|source| CallCoreError::Open {
                source: quartz_pipe::OpenCorePipeError::ServerIdentity { source },
            })?
            .pipe_name();
        quartz_pipe::CoreReadyWaiter::new(&name).map_err(|source| CallCoreError::Wait { source })
    }
}
