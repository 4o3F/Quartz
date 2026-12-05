use super::days::DayIntent;
use super::requests::Completion;
use super::{Client, FrameStatus, HiddenNotice, Worker};
use crate::link::{Command, LinkEvent, TopicChange};
use crate::request::RequestCoreError;
use quartz_pipe::CallCoreError;
use quartz_protocol::{JsonValue, Op, client_request::CoreRequest};
use quartz_schema::{
    status::UiFirstFrameRequest,
    topic::{Subscribe, Topic, Unsubscribe},
};

impl Worker {
    pub(super) async fn handle_command(
        &mut self,
        client: &mut Client,
        command: Command,
    ) -> Result<(), CallCoreError> {
        match command {
            Command::SelectDetails {
                request,
                generation,
                reply,
            } => {
                let loader = self.details.get_or_insert_with(|| {
                    crate::link::details::DetailLoader::start(
                        self.loader_link.clone(),
                        self.events.clone(),
                    )
                });
                let result = loader.select(crate::link::details::DetailIntent {
                    request,
                    generation,
                });
                if reply.send(result).is_err() {
                    tracing::debug!("detail selection cancelled");
                }
            }
            Command::LoadDay {
                request,
                generation,
                mode,
            } => {
                if !self.day.select(DayIntent {
                    request,
                    generation,
                    mode,
                }) {
                    return Ok(());
                }
                let previous: Vec<_> = self
                    .topics
                    .iter()
                    .filter(|topic| matches!(topic, Topic::Day(date) if *date != request.date))
                    .cloned()
                    .collect();
                self.remove_day_topics(client, previous).await?;
                if let Some(submission) = self
                    .day
                    .load(&mut self.topics, &self.loader_link, &self.events)
                    .await?
                {
                    self.submit(
                        client,
                        submission.op,
                        submission.body,
                        submission.completion,
                    )
                    .await?;
                }
            }
            Command::Retry { reply } => Self::reply_retry(reply, Ok(())),
            Command::StartCore { reply } => Self::reply_start(reply, Ok(())),
            Command::Request {
                op,
                invalidates_day,
                body,
                reply,
                progress,
            } => {
                self.submit(
                    client,
                    op,
                    body,
                    Completion::Request {
                        invalidates_day,
                        reply: Some(reply),
                        progress,
                    },
                )
                .await?
            }
            Command::Topics {
                change,
                topics,
                reply,
            } => {
                let body = match change {
                    TopicChange::Subscribe => Subscribe {
                        topics: topics.clone(),
                    }
                    .body(),
                    TopicChange::Unsubscribe => Unsubscribe {
                        topics: topics.clone(),
                    }
                    .body(),
                };
                let body = match body {
                    Ok(body) => body,
                    Err(source) => {
                        Self::reply_request(
                            reply,
                            Err(RequestCoreError::Call {
                                source: CallCoreError::EncodeBody { source },
                            }),
                        );
                        return Ok(());
                    }
                };
                let op = match change {
                    TopicChange::Subscribe => Op::Subscribe,
                    TopicChange::Unsubscribe => Op::Unsubscribe,
                };
                self.submit(
                    client,
                    op,
                    body,
                    Completion::Topics {
                        change,
                        topics,
                        reply,
                    },
                )
                .await?;
            }
            Command::Hidden => {
                self.frame = FrameStatus::Awaiting;
                self.day.hide();
                self.details = None;
                let mut days: Vec<_> = self
                    .topics
                    .iter()
                    .filter(|topic| matches!(topic, Topic::Day(_)))
                    .cloned()
                    .collect();
                for pending in self.requests.pending.values_mut() {
                    if let Completion::Topics {
                        change: TopicChange::Subscribe,
                        topics,
                        ..
                    } = &mut pending.completion
                    {
                        for topic in topics.iter().filter(|topic| matches!(topic, Topic::Day(_))) {
                            if !days.contains(topic) {
                                days.push(topic.clone());
                            }
                        }
                        // A late acknowledgement must not restore the removed dates locally.
                        topics.retain(|topic| !matches!(topic, Topic::Day(_)));
                    }
                }
                self.remove_day_topics(client, days).await?;
                self.hidden_notice = HiddenNotice::Pending;
            }
            Command::FirstFrame => {
                self.frame = FrameStatus::Drawn;
                self.first_frame(client).await?;
            }
        }
        Ok(())
    }
    async fn remove_day_topics(
        &mut self,
        client: &mut Client,
        topics: Vec<Topic>,
    ) -> Result<(), CallCoreError> {
        if topics.is_empty() {
            return Ok(());
        }
        let body = Unsubscribe {
            topics: topics.clone(),
        }
        .body()
        .map_err(|source| CallCoreError::EncodeBody { source })?;
        self.update_topics(TopicChange::Unsubscribe, topics);
        self.submit(client, Op::Unsubscribe, body, Completion::ReconcileDays)
            .await
    }
    pub(super) async fn first_frame(&mut self, client: &mut Client) -> Result<(), CallCoreError> {
        let body = match (UiFirstFrameRequest {}).body() {
            Ok(body) => body,
            Err(source) => {
                Completion::FirstFrame.fail(RequestCoreError::Call {
                    source: CallCoreError::EncodeBody { source },
                });
                return Ok(());
            }
        };
        self.submit(client, Op::UiFirstFrame, body, Completion::FirstFrame)
            .await
    }
    pub(super) async fn complete(
        &mut self,
        completion: Completion,
        result: Result<JsonValue, RequestCoreError>,
    ) -> Result<(), CallCoreError> {
        match completion {
            Completion::Request {
                invalidates_day,
                reply,
                ..
            } => {
                if reply.is_none() && !invalidates_day {
                    return Ok(());
                }
                if result.as_ref().is_err_and(Self::is_version_conflict) {
                    self.selfreg_refresh.request();
                    let _ = self.emit(LinkEvent::SelfregConflict).await;
                }
                if result.is_ok() && invalidates_day {
                    self.day.invalidate();
                }
                if let Some(reply) = reply {
                    Self::reply_request(reply, result);
                }
            }
            Completion::Topics {
                change,
                topics,
                reply,
            } => {
                if result.is_ok() {
                    self.update_topics(change, topics);
                }
                Self::reply_request(reply, result);
            }
            Completion::DaySubscribed { generation } => {
                self.day
                    .subscribed(
                        generation,
                        result,
                        &mut self.topics,
                        &self.loader_link,
                        &self.events,
                    )
                    .await;
            }
            Completion::SelfregRefresh { change } => {
                if result.is_ok() {
                    self.update_topics(change, vec![Topic::Selfreg]);
                }
                if let Err(error) = result {
                    Completion::SelfregRefresh { change }.fail(error);
                }
                self.selfreg_refresh.finish(change);
            }
            Completion::ReconcileDays => {
                if let Err(error) = result {
                    tracing::warn!(%error, "could not remove day subscriptions; closing the pipe to release them");
                    return Err(CallCoreError::DiscardConnection);
                }
            }
            Completion::Hidden => {
                if let Err(error) = result {
                    tracing::warn!(%error, "core rejected UI hidden notification");
                }
            }
            Completion::FirstFrame => {
                if let Err(error) = result {
                    tracing::warn!(%error, "core rejected UI first-frame acknowledgement");
                }
            }
        }
        Ok(())
    }
}
