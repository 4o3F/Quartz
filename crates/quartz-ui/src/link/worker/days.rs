use crate::link::{Link, LinkEvent};
use crate::request::{DayGeneration, RequestCoreError};
use quartz_pipe::CallCoreError;
use quartz_protocol::{JsonValue, Op, client_request::CoreRequest};
use quartz_schema::{
    UiState,
    topic::{LocalDate, Subscribe, Topic},
};
use tokio::sync::mpsc;

use super::requests::{Completion, Submission};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QueryVisibility {
    Visible,
    Hidden,
}
#[derive(Clone)]
pub(super) struct DayIntent {
    pub(super) request: crate::link::DayRequest,
    pub(super) generation: crate::request::DayGeneration,
    pub(super) mode: crate::link::DayLoad,
}

pub(super) struct DaySubscriptions {
    visibility: QueryVisibility,
    loader: Option<crate::link::day::DayLoader>,
    intent: Option<DayIntent>,
    subscription: Option<DayGeneration>,
}

impl DaySubscriptions {
    pub(super) fn new() -> Self {
        Self {
            visibility: QueryVisibility::Visible,
            loader: None,
            intent: None,
            subscription: None,
        }
    }
    pub(super) fn set_hello_state(&mut self, state: UiState) {
        self.visibility = if state == UiState::Prewarming {
            QueryVisibility::Hidden
        } else {
            QueryVisibility::Visible
        };
    }
    pub(super) fn show(&mut self) {
        self.visibility = QueryVisibility::Visible;
    }
    pub(super) fn set_hidden(&mut self) {
        self.visibility = QueryVisibility::Hidden;
    }
    pub(super) fn hide(&mut self) {
        self.set_hidden();
        self.loader = None;
        self.intent = None;
        self.subscription = None;
    }
    pub(super) fn select(&mut self, intent: DayIntent) -> bool {
        if self.visibility == QueryVisibility::Hidden {
            return false;
        }
        if self
            .intent
            .as_ref()
            .is_some_and(|current| current.generation > intent.generation)
        {
            return false;
        }
        if self
            .intent
            .as_ref()
            .is_some_and(|current| current.request.date != intent.request.date)
        {
            self.loader = None;
        }
        self.intent = Some(intent);
        true
    }
    pub(super) async fn load(
        &mut self,
        topics: &mut Vec<Topic>,
        link: &Link,
        events: &mpsc::Sender<LinkEvent>,
    ) -> Result<Option<Submission>, CallCoreError> {
        let intent = self.intent.clone().expect("load intent");
        let date = intent.request.date;
        if topics.contains(&Topic::Day(date)) {
            if self.subscription.is_none() {
                self.send_day(intent, link, events).await;
            }
            Ok(None)
        } else {
            let body = Subscribe {
                topics: vec![Topic::Day(date)],
            }
            .body()
            .map_err(|source| CallCoreError::EncodeBody { source })?;
            // Remember the intent before its response, so hide also removes in-flight subscriptions.
            topics.push(Topic::Day(date));
            self.subscription = Some(intent.generation);
            Ok(Some(Submission {
                op: Op::Subscribe,
                body,
                completion: Completion::DaySubscribed {
                    generation: intent.generation,
                },
            }))
        }
    }
    pub(super) async fn subscribed(
        &mut self,
        generation: DayGeneration,
        result: Result<JsonValue, RequestCoreError>,
        topics: &mut Vec<Topic>,
        link: &Link,
        events: &mpsc::Sender<LinkEvent>,
    ) {
        if self.subscription == Some(generation) {
            self.subscription = None;
            if let Some(intent) = self.intent.clone() {
                match result {
                    Ok(_) => self.send_day(intent, link, events).await,
                    Err(source) => {
                        topics.retain(|topic| *topic != Topic::Day(intent.request.date));
                        let _ = events
                            .send(LinkEvent::DayLoaded {
                                generation: intent.generation,
                                result: Err(source.into()),
                            })
                            .await;
                    }
                }
            }
        }
    }
    pub(super) fn invalidate(&self) {
        if let Some(loader) = &self.loader {
            loader.invalidate();
        }
    }
    pub(super) fn changed(&self, date: LocalDate) {
        if let Some(loader) = &self.loader {
            loader.changed(date);
        }
    }
    pub(super) async fn send_day(
        &mut self,
        intent: DayIntent,
        link: &Link,
        events: &mpsc::Sender<LinkEvent>,
    ) {
        let DayIntent {
            request,
            generation,
            mode,
        } = intent;
        let loader = self.loader.get_or_insert_with(|| {
            crate::link::day::DayLoader::start(link.clone(), events.clone())
        });
        if let Err(source) = loader.send(crate::link::day::DayCommand::Load {
            request,
            generation,
            mode,
        }) {
            let _ = events
                .send(LinkEvent::DayLoaded {
                    generation,
                    result: Err(source.into()),
                })
                .await;
        }
    }
}
