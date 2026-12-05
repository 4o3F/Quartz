//! The database thread publishes digests for the dates registered by I/O.
use crossbeam_channel::{Receiver, Sender};
use quartz_data::query::RunQueryError;
use quartz_data::query::versions::VersionState;
use quartz_data::store::Store;
use quartz_domain::rules::registry::SnapshotCell;
use quartz_protocol::{ErrorKind, ProtocolError};
use quartz_schema::{query::DayChanged, topic::LocalDate};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::{oneshot, watch};

/// Version requests are bounded independently of capture writes and query jobs.
const VERSION_CHANNEL_CAPACITY: usize = 8;
#[derive(Debug, Clone)]
pub struct PublishedVersions {
    pub days: BTreeMap<LocalDate, DayChanged>,
    pub day_start_offset: quartz_data::query::calendar::DayStartOffset,
    pub time_zone: jiff::tz::TimeZone,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum VersionSubscriber {
    Registry,
    Tray,
}
#[derive(Debug)]
pub struct SubscribeCommand {
    subscriber: VersionSubscriber,
    dates: BTreeSet<LocalDate>,
    reply: oneshot::Sender<Result<PublishedVersions, ProtocolError>>,
}
#[derive(Debug)]
pub enum VersionCommand {
    Subscribe(SubscribeCommand),
    Refresh,
}
#[derive(Clone)]
pub struct VersionPort {
    requests: Sender<VersionCommand>,
    refresh_queued: Arc<AtomicBool>,
    pub updates: watch::Receiver<PublishedVersions>,
}
impl std::fmt::Debug for VersionPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VersionPort").finish_non_exhaustive()
    }
}
impl VersionPort {
    /// Coalesces nonblocking refresh notifications after system time-zone changes.
    pub fn refresh(&self) {
        if !self.refresh_queued.swap(true, Ordering::AcqRel)
            && let Err(error) = self.requests.try_send(VersionCommand::Refresh)
        {
            self.refresh_queued.store(false, Ordering::Release);
            tracing::warn!(%error, "could not request version refresh");
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub async fn set_days(
        &self,
        dates: BTreeSet<LocalDate>,
    ) -> Result<PublishedVersions, ProtocolError> {
        self.subscribe(VersionSubscriber::Registry, dates).await
    }
    pub async fn set_summary_day(
        &self,
        date: LocalDate,
    ) -> Result<PublishedVersions, ProtocolError> {
        self.subscribe(VersionSubscriber::Tray, BTreeSet::from([date]))
            .await
    }
    pub fn submit_days(
        &self,
        dates: BTreeSet<LocalDate>,
    ) -> Result<oneshot::Receiver<Result<PublishedVersions, ProtocolError>>, ProtocolError> {
        self.submit(VersionSubscriber::Registry, dates)
    }
    async fn subscribe(
        &self,
        subscriber: VersionSubscriber,
        dates: BTreeSet<LocalDate>,
    ) -> Result<PublishedVersions, ProtocolError> {
        self.submit(subscriber, dates)?
            .await
            .map_err(|_| ProtocolError::new(ErrorKind::Internal))?
    }
    fn submit(
        &self,
        subscriber: VersionSubscriber,
        dates: BTreeSet<LocalDate>,
    ) -> Result<oneshot::Receiver<Result<PublishedVersions, ProtocolError>>, ProtocolError> {
        let (reply, received) = oneshot::channel();
        self.requests
            .try_send(VersionCommand::Subscribe(SubscribeCommand {
                subscriber,
                dates,
                reply,
            }))
            .map_err(|error| {
                ProtocolError::new(match error {
                    crossbeam_channel::TrySendError::Full(_) => ErrorKind::Busy,
                    crossbeam_channel::TrySendError::Disconnected(_) => ErrorKind::Internal,
                })
            })?;
        Ok(received)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PublicationState {
    Current,
    Retry,
}
#[derive(Debug)]
pub struct VersionPublisher {
    subscriptions: BTreeMap<VersionSubscriber, BTreeSet<LocalDate>>,
    state: VersionState,
    snapshots: SnapshotCell,
    publication: PublicationState,
    refresh_queued: Arc<AtomicBool>,
    pub requests: Receiver<VersionCommand>,
    published: watch::Sender<PublishedVersions>,
}
impl VersionPublisher {
    pub fn open(
        store: &mut Store,
        snapshots: SnapshotCell,
    ) -> Result<VersionChannel, RunQueryError> {
        let state =
            VersionState::from_stored(store.version_state()?, snapshots.load().hashes().clone())?;
        let day_start_offset = state.settings.day_start_offset;
        let time_zone = state.time_zone.clone();
        let (requests, received) = crossbeam_channel::bounded(VERSION_CHANNEL_CAPACITY);
        let (published, updates) = watch::channel(PublishedVersions {
            days: BTreeMap::new(),
            day_start_offset,
            time_zone,
        });
        let refresh_queued = Arc::new(AtomicBool::new(false));
        let publisher = Self {
            subscriptions: BTreeMap::new(),
            state,
            snapshots,
            publication: PublicationState::Current,
            refresh_queued: Arc::clone(&refresh_queued),
            requests: received,
            published,
        };
        let port = VersionPort {
            requests,
            refresh_queued,
            updates,
        };
        Ok(VersionChannel { publisher, port })
    }
    pub fn receive(
        &mut self,
        store: &mut Store,
        command: VersionCommand,
    ) -> Result<Option<quartz_data::query::calendar::DayStartOffset>, RunQueryError> {
        match command {
            VersionCommand::Subscribe(command) => {
                self.receive_days(
                    command,
                    RunQueryError::system_time_zone(jiff::tz::TimeZone::try_system),
                    VersionState::day_in_zone,
                );
                Ok(None)
            }
            VersionCommand::Refresh => {
                self.refresh_queued.store(false, Ordering::Release);
                self.publish(store)
            }
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn receive_in_zone(
        &mut self,
        store: &mut Store,
        command: VersionCommand,
        time_zone: jiff::tz::TimeZone,
    ) -> Result<Option<quartz_data::query::calendar::DayStartOffset>, RunQueryError> {
        match command {
            VersionCommand::Subscribe(command) => {
                self.receive_days(command, Ok(time_zone), VersionState::day_in_zone);
                Ok(None)
            }
            VersionCommand::Refresh => {
                self.refresh_queued.store(false, Ordering::Release);
                self.publish_days_in_zone(store, time_zone, VersionState::day)
            }
        }
    }
    fn receive_days(
        &mut self,
        command: SubscribeCommand,
        zone: Result<jiff::tz::TimeZone, RunQueryError>,
        day: impl Fn(&VersionState, LocalDate, &jiff::tz::TimeZone) -> Result<DayChanged, RunQueryError>,
    ) {
        let mut subscriptions = self.subscriptions.clone();
        subscriptions.insert(command.subscriber, command.dates);
        let dates: BTreeSet<_> = subscriptions.values().flatten().copied().collect();
        let result = zone
            .and_then(|zone| {
                let mut days = BTreeMap::new();
                for date in dates {
                    days.insert(date, day(&self.state, date, &zone)?);
                }
                self.subscriptions = subscriptions;
                self.state.time_zone = zone;
                let published = PublishedVersions {
                    days,
                    day_start_offset: self.state.settings.day_start_offset,
                    time_zone: self.state.time_zone.clone(),
                };
                self.published.send_replace(published.clone());
                self.publication = PublicationState::Current;
                Ok(published)
            })
            .map_err(|error| super::data_error::query_error(&error));
        let _ = command.reply.send(result);
    }
    pub fn publish(
        &mut self,
        store: &mut Store,
    ) -> Result<Option<quartz_data::query::calendar::DayStartOffset>, RunQueryError> {
        self.publish_days(store, VersionState::day)
    }
    fn publish_days(
        &mut self,
        store: &mut Store,
        day: impl Fn(&VersionState, LocalDate) -> Result<DayChanged, RunQueryError>,
    ) -> Result<Option<quartz_data::query::calendar::DayStartOffset>, RunQueryError> {
        let time_zone = RunQueryError::system_time_zone(jiff::tz::TimeZone::try_system)?;
        self.publish_days_in_zone(store, time_zone, day)
    }
    fn publish_days_in_zone(
        &mut self,
        store: &mut Store,
        time_zone: jiff::tz::TimeZone,
        day: impl Fn(&VersionState, LocalDate) -> Result<DayChanged, RunQueryError>,
    ) -> Result<Option<quartz_data::query::calendar::DayStartOffset>, RunQueryError> {
        let hashes = self.snapshots.load().hashes().clone();
        let settings = store.query_settings()?;
        let changes = store.take_committed_versions();
        if self.publication == PublicationState::Current
            && changes.facts.is_empty()
            && changes.metadata_version.is_none()
            && self.state.settings.metadata_version == settings.metadata_version
            && self.state.rule_hashes == hashes
            && self.state.time_zone == time_zone
            && self.state.settings.stats_policy_version == settings.stats_policy_version
            && self.state.settings.day_start_offset == settings.day_start_offset
        {
            return Ok(None);
        }
        let offset = settings.day_start_offset;
        let changed_offset = (offset != self.state.settings.day_start_offset).then_some(offset);
        self.state.settings.day_start_offset = offset;
        for fact in changes.facts {
            self.state.days.insert(fact.key, fact.version);
        }
        self.state.settings.metadata_version = changes
            .metadata_version
            .unwrap_or(settings.metadata_version);
        self.state.rule_hashes = hashes;
        self.state.time_zone = time_zone;
        self.state.settings.stats_policy_version = settings.stats_policy_version;
        self.publication = PublicationState::Retry;
        let dates: Vec<_> = self.published.borrow().days.keys().copied().collect();
        let mut days = BTreeMap::new();
        for date in dates {
            match day(&self.state, date) {
                Ok(changed) => {
                    days.insert(date, changed);
                }
                Err(error) => {
                    tracing::warn!(?error, "could not refresh day subscriptions");
                    return Ok(changed_offset);
                }
            }
        }
        self.published.send_replace(PublishedVersions {
            days,
            day_start_offset: self.state.settings.day_start_offset,
            time_zone: self.state.time_zone.clone(),
        });
        self.publication = PublicationState::Current;
        Ok(changed_offset)
    }
}
#[derive(Debug)]
pub struct VersionChannel {
    pub publisher: VersionPublisher,
    pub port: VersionPort,
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_data::store::{
        UtcDay, VersionKey, VersionSource, test_support::query::QueryFixture,
    };
    use quartz_domain::rules::registry::RuleRegistry;

    #[test]
    fn web_versions_refresh_only_intersecting_subscription_digests() {
        let mut fixture = QueryFixture::new(0);
        let snapshots = RuleRegistry::from_state(Default::default())
            .expect("rules")
            .snapshots();
        let VersionChannel {
            mut publisher,
            mut port,
        } = VersionPublisher::open(&mut fixture.store, snapshots).expect("publisher");
        publisher
            .publish(&mut fixture.store)
            .expect("initial effects");
        let affected: LocalDate = "2025-01-02".parse().expect("date");
        let unrelated: LocalDate = "2025-01-20".parse().expect("date");
        let first = set_days(
            &mut publisher,
            &mut fixture.store,
            BTreeSet::from([affected, unrelated]),
        );
        let metadata = publisher.state.settings.metadata_version;
        port.updates.borrow_and_update();
        fixture.bump_web_version();
        publisher
            .publish(&mut fixture.store)
            .expect("web publication");
        assert!(port.updates.has_changed().expect("watch"));
        let after = port.updates.borrow();
        assert_ne!(
            first.days.get(&affected).expect("subscribed day").versions,
            after.days.get(&affected).expect("subscribed day").versions
        );
        assert_eq!(
            first.days.get(&unrelated).expect("subscribed day").versions,
            after.days.get(&unrelated).expect("subscribed day").versions
        );
        assert_eq!(publisher.state.settings.metadata_version, metadata);
    }

    #[test]
    fn successful_subscription_clears_retry_without_republishing_unchanged_inputs() {
        let mut fixture = QueryFixture::new(0);
        let snapshots = RuleRegistry::from_state(Default::default())
            .expect("rules")
            .snapshots();
        let VersionChannel {
            mut publisher,
            mut port,
        } = VersionPublisher::open(&mut fixture.store, snapshots).expect("publisher");
        let date = "2025-01-02".parse().expect("date");
        let first = set_days(&mut publisher, &mut fixture.store, BTreeSet::from([date]));
        fixture.bump_fact_version();
        publisher
            .publish_days(&mut fixture.store, |_, _| Err(RunQueryError::InvalidRange))
            .expect("failed projection retains retry");
        let fresh = set_days(&mut publisher, &mut fixture.store, BTreeSet::from([date]));
        assert_ne!(
            fresh.days.get(&date).expect("subscribed day").versions,
            first.days.get(&date).expect("subscribed day").versions
        );
        port.updates.borrow_and_update();
        let projected = std::cell::Cell::new(0);
        publisher
            .publish_days(&mut fixture.store, |state, date| {
                projected.set(projected.get() + 1);
                state.day(date)
            })
            .expect("unchanged publication");
        assert_eq!(
            projected.get(),
            0,
            "subscription already published every date"
        );
        assert!(!port.updates.has_changed().expect("watch open"));
    }
    #[test]
    fn failed_candidate_subscription_preserves_installed_dates_and_timezone() {
        let mut fixture = QueryFixture::new(0);
        let snapshots = RuleRegistry::from_state(Default::default())
            .expect("rules")
            .snapshots();
        let VersionChannel {
            mut publisher,
            port,
        } = VersionPublisher::open(&mut fixture.store, snapshots).expect("publisher");
        let date: LocalDate = "2025-01-02".parse().expect("date");
        let first = set_days(&mut publisher, &mut fixture.store, BTreeSet::from([date]));
        let subscriptions = publisher.subscriptions.clone();
        let zone = publisher.state.time_zone.clone();
        let (reply, received) = oneshot::channel();
        publisher.receive_days(
            SubscribeCommand {
                subscriber: VersionSubscriber::Registry,
                dates: BTreeSet::from([date.tomorrow().expect("tomorrow")]),
                reply,
            },
            Ok(jiff::tz::TimeZone::UTC),
            |_, _, _| Err(RunQueryError::InvalidRange),
        );
        assert!(received.blocking_recv().expect("reply").is_err());
        assert_eq!(publisher.subscriptions, subscriptions);
        assert_eq!(publisher.state.time_zone, zone);
        assert_eq!(port.updates.borrow().days, first.days);
    }
    #[test]
    fn subscription_digest_uses_one_captured_timezone_for_calendar_and_hash() {
        let mut fixture = QueryFixture::new(0);
        let snapshots = RuleRegistry::from_state(Default::default())
            .expect("rules")
            .snapshots();
        let VersionChannel { mut publisher, .. } =
            VersionPublisher::open(&mut fixture.store, snapshots).expect("publisher");
        let date: LocalDate = "2025-01-02".parse().expect("date");
        for zone in [
            jiff::tz::TimeZone::UTC,
            jiff::tz::TimeZone::get("Asia/Shanghai").expect("zone"),
            jiff::tz::TimeZone::get("America/Los_Angeles").expect("zone"),
        ] {
            publisher.state.time_zone = zone.clone();
            let mut first_date = date;
            for _ in 1..quartz_schema::query::ENTITY_DETAIL_DAYS {
                first_date = first_date.yesterday().expect("prior date");
            }
            let offset = publisher.state.settings.day_start_offset;
            let mut range = quartz_data::query::calendar::DayCalendar::range_in_zone(
                date,
                offset,
                zone.clone(),
            )
            .expect("ending day");
            range.start = quartz_data::query::calendar::DayCalendar::range_in_zone(
                first_date,
                offset,
                zone.clone(),
            )
            .expect("starting day")
            .start;
            assert_eq!(
                publisher.state.day(date).expect("day").versions,
                publisher.state.digest(range).expect("digest")
            );
            let (reply, received) = oneshot::channel();
            publisher.receive_days(
                SubscribeCommand {
                    subscriber: VersionSubscriber::Registry,
                    dates: BTreeSet::from([date]),
                    reply,
                },
                Ok(zone.clone()),
                VersionState::day_in_zone,
            );
            let subscribed = received
                .blocking_recv()
                .expect("reply")
                .expect("subscription");
            assert_eq!(
                subscribed.days.get(&date).expect("subscribed day").versions,
                publisher.state.digest(range).expect("digest")
            );
            assert_eq!(publisher.state.time_zone, zone);
        }
    }
    #[test]
    fn failed_calendar_projection_keeps_subscriptions_and_delivers_committed_offset() {
        let mut fixture = QueryFixture::new(4);
        let snapshots = RuleRegistry::from_state(Default::default())
            .expect("rules")
            .snapshots();
        let VersionChannel {
            mut publisher,
            port,
        } = VersionPublisher::open(&mut fixture.store, snapshots).expect("publisher");
        let date = "2025-01-02".parse().expect("date");
        let first = set_days(&mut publisher, &mut fixture.store, BTreeSet::from([date]));
        fixture
            .store
            .test_day_offset_write(240)
            .expect("committed offset");
        let offset = publisher
            .publish_days(&mut fixture.store, |_, _| {
                Err(jiff::tz::TimeZone::get("Invalid/InjectedFailure")
                    .expect_err("injected zone failure")
                    .into())
            })
            .expect("calendar failure does not stop database publication");
        assert_eq!(
            offset,
            Some(quartz_data::query::calendar::DayStartOffset::try_from(240).expect("offset"))
        );
        assert_eq!(
            port.updates
                .borrow()
                .days
                .get(&date)
                .expect("subscribed day"),
            first.days.get(&date).expect("subscribed day"),
            "keep the previous subscription snapshot"
        );
        publisher
            .publish(&mut fixture.store)
            .expect("retry without another input change");
        assert_ne!(
            port.updates
                .borrow()
                .days
                .get(&date)
                .expect("subscribed day")
                .versions,
            first.days.get(&date).expect("subscribed day").versions
        );
    }

    fn set_days(
        publisher: &mut VersionPublisher,
        store: &mut Store,
        dates: BTreeSet<LocalDate>,
    ) -> PublishedVersions {
        let (reply, received) = oneshot::channel();
        publisher
            .receive(
                store,
                VersionCommand::Subscribe(SubscribeCommand {
                    subscriber: VersionSubscriber::Registry,
                    dates,
                    reply,
                }),
            )
            .expect("subscribe command");
        received
            .blocking_recv()
            .expect("version reply")
            .expect("valid dates")
    }
    #[test]
    fn publication_tracks_subscribed_days_and_invalidates_after_commits() {
        let mut fixture = QueryFixture::new(4);
        let snapshots = RuleRegistry::from_state(Default::default())
            .expect("rules")
            .snapshots();
        let VersionChannel {
            mut publisher,
            port,
        } = VersionPublisher::open(&mut fixture.store, snapshots).expect("publisher");
        // Historical versions stay on the database thread even when I/O watches a single date.
        const HISTORICAL_DAYS: i64 = 1000;
        for day in 0..HISTORICAL_DAYS {
            publisher.state.days.insert(
                VersionKey {
                    source: VersionSource(1),
                    day: UtcDay(day),
                },
                1,
            );
        }
        assert!(port.updates.borrow().days.is_empty());
        let date = "2025-01-02".parse().expect("date");
        let first = set_days(&mut publisher, &mut fixture.store, BTreeSet::from([date]));
        assert_eq!(first.days.len(), 1);
        assert_eq!(port.updates.borrow().days.len(), 1);
        fixture.bump_fact_version();
        publisher
            .publish(&mut fixture.store)
            .expect("publish versions");
        let fact = port
            .updates
            .borrow()
            .days
            .get(&date)
            .expect("subscribed day")
            .clone();
        assert_ne!(
            first.days.get(&date).expect("subscribed day").versions,
            fact.versions
        );
        fixture.bump_metadata();
        publisher
            .publish(&mut fixture.store)
            .expect("publish versions");
        assert_ne!(
            fact.versions,
            port.updates
                .borrow()
                .days
                .get(&date)
                .expect("subscribed day")
                .versions
        );
        set_days(&mut publisher, &mut fixture.store, BTreeSet::new());
        assert!(port.updates.borrow().days.is_empty());
        fixture.bump_fact_version();
        publisher
            .publish(&mut fixture.store)
            .expect("publish versions");
        assert!(port.updates.borrow().days.is_empty());
    }
    #[test]
    fn tray_and_registry_subscriptions_preserve_each_others_dates() {
        let mut fixture = QueryFixture::new(4);
        let snapshots = RuleRegistry::from_state(Default::default())
            .expect("rules")
            .snapshots();
        let VersionChannel {
            mut publisher,
            port,
        } = VersionPublisher::open(&mut fixture.store, snapshots).expect("publisher");
        let today: LocalDate = "2025-01-02".parse().expect("today");
        let history = today.yesterday().expect("yesterday");
        let (reply, received) = oneshot::channel();
        publisher
            .receive(
                &mut fixture.store,
                VersionCommand::Subscribe(SubscribeCommand {
                    subscriber: VersionSubscriber::Tray,
                    dates: BTreeSet::from([today]),
                    reply,
                }),
            )
            .expect("tray subscribe");
        received
            .blocking_recv()
            .expect("tray subscription")
            .expect("valid date");
        set_days(
            &mut publisher,
            &mut fixture.store,
            BTreeSet::from([history]),
        );
        assert_eq!(
            port.updates
                .borrow()
                .days
                .keys()
                .copied()
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([history, today])
        );
        set_days(&mut publisher, &mut fixture.store, BTreeSet::new());
        assert_eq!(
            port.updates
                .borrow()
                .days
                .keys()
                .copied()
                .collect::<Vec<_>>(),
            vec![today]
        );
        let before = port
            .updates
            .borrow()
            .days
            .get(&today)
            .expect("subscribed day")
            .clone();
        fixture.bump_fact_version();
        publisher
            .publish(&mut fixture.store)
            .expect("publish versions");
        assert_ne!(
            port.updates
                .borrow()
                .days
                .get(&today)
                .expect("subscribed day")
                .versions,
            before.versions
        );
    }
    #[test]
    fn classification_install_and_upgrade_invalidate_subscribed_days() {
        use quartz_data::rules::registry::RegistryShell;
        use quartz_domain::{
            capture::UtcInstant,
            rules::{self, ParseContext, RuleOrigin, RuleSet, registry::RegistryCommand},
        };
        let mut fixture = QueryFixture::new(4);
        let now = UtcInstant::try_from(0).expect("UTC");
        let mut shell = RegistryShell::open(&mut fixture.store, now).expect("installed builtins");
        let VersionChannel {
            mut publisher,
            port,
        } = VersionPublisher::open(&mut fixture.store, shell.snapshots()).expect("publisher");
        publisher
            .publish(&mut fixture.store)
            .expect("publish versions");
        let date = "2025-01-02".parse().expect("date");
        let first = set_days(&mut publisher, &mut fixture.store, BTreeSet::from([date]));
        let changed =
            rules::BUILTIN_CLASSIFICATION.replace("builtin:development", "builtin:learning");
        let set = RuleSet::parse(
            "builtin.toml",
            &changed,
            ParseContext {
                origin: RuleOrigin::Builtin,
                references: shell.core().state().references(),
            },
        )
        .expect("changed builtin");
        shell
            .run(
                &mut fixture.store,
                now,
                RegistryCommand::InstallBuiltin {
                    set,
                    revision: rules::BUILTIN_CLASSIFICATION_REVISION
                        .checked_add(1)
                        .expect("next revision"),
                },
            )
            .expect("builtin upgrade");
        publisher
            .publish(&mut fixture.store)
            .expect("publish versions");
        assert_ne!(
            first.days.get(&date).expect("subscribed day").versions,
            port.updates
                .borrow()
                .days
                .get(&date)
                .expect("subscribed day")
                .versions
        );
        let upgraded = port
            .updates
            .borrow()
            .days
            .get(&date)
            .expect("subscribed day")
            .versions
            .clone();
        publisher
            .publish(&mut fixture.store)
            .expect("publish versions");
        assert_eq!(
            upgraded,
            port.updates
                .borrow()
                .days
                .get(&date)
                .expect("subscribed day")
                .versions
        );
    }

    #[test]
    fn timezone_refresh_republishes_subscribed_days_and_updates_published_zone() {
        let mut fixture = QueryFixture::new(0);
        let snapshots = RuleRegistry::from_state(Default::default())
            .expect("rules")
            .snapshots();
        let VersionChannel {
            mut publisher,
            mut port,
        } = VersionPublisher::open(&mut fixture.store, snapshots).expect("publisher");
        let date: LocalDate = "2025-01-02".parse().expect("date");
        let (reply, received) = oneshot::channel();
        publisher
            .receive_in_zone(
                &mut fixture.store,
                VersionCommand::Subscribe(SubscribeCommand {
                    subscriber: VersionSubscriber::Registry,
                    dates: BTreeSet::from([date]),
                    reply,
                }),
                jiff::tz::TimeZone::UTC,
            )
            .expect("subscribe UTC");
        let initial = received.blocking_recv().expect("reply").expect("UTC");
        port.updates.borrow_and_update();
        port.refresh();
        port.refresh();
        let command = publisher.requests.try_recv().expect("refresh command");
        assert!(
            publisher.requests.try_recv().is_err(),
            "concurrent refreshes coalesce"
        );
        let tokyo = jiff::tz::TimeZone::get("Asia/Tokyo").expect("tokyo");
        publisher
            .receive_in_zone(&mut fixture.store, command, tokyo.clone())
            .expect("refresh Tokyo");
        assert!(port.updates.has_changed().expect("watch open"));
        let updated = port.updates.borrow_and_update().clone();
        assert_eq!(updated.time_zone, tokyo);
        assert_ne!(
            updated.days.get(&date).expect("subscribed day").versions,
            initial.days.get(&date).expect("subscribed day").versions
        );
        port.refresh();
        let repeat = publisher.requests.try_recv().expect("repeat refresh");
        publisher
            .receive_in_zone(&mut fixture.store, repeat, tokyo)
            .expect("unchanged zone");
        assert!(!port.updates.has_changed().expect("watch open"));
    }

    #[test]
    fn extraction_rule_change_republishes_subscribed_days() {
        use quartz_data::rules::registry::RegistryShell;
        use quartz_domain::{capture::UtcInstant, rules::registry::RegistryCommand};
        let mut fixture = QueryFixture::new(0);
        let now = UtcInstant::try_from(0).expect("UTC");
        let mut shell = RegistryShell::open(&mut fixture.store, now).expect("registry");
        let VersionChannel {
            mut publisher,
            port,
        } = VersionPublisher::open(&mut fixture.store, shell.snapshots()).expect("publisher");
        let date: LocalDate = "2025-01-02".parse().expect("date");
        let before = set_days(&mut publisher, &mut fixture.store, BTreeSet::from([date]));
        shell
            .run(
                &mut fixture.store,
                now,
                RegistryCommand::Apply {
                    key: "user.local.extraction".parse().expect("key"),
                    file: "overlay.toml".into(),
                    text: r"format='quartz-rules/1'
[set]
key='user.local.extraction'
kind='extraction'
name='Extraction'
parent='builtin.extraction'
[[rule]]
id='notes'
label='Notes'
app=[{field='app.exe_name',op='equals',value='notes.exe'}]
pattern='\ANote: (?P<document>[^\r\n]+)\z'
"
                    .into(),
                    base_version: 0,
                },
            )
            .expect("save extraction rule");
        publisher
            .publish(&mut fixture.store)
            .expect("publish extraction change");
        assert_ne!(
            before.days.get(&date).expect("subscribed day").versions,
            port.updates
                .borrow()
                .days
                .get(&date)
                .expect("subscribed day")
                .versions
        );
    }

    #[test]
    fn date_scoped_fact_and_annotation_changes_leave_unaffected_dates_unchanged() {
        let mut fixture = QueryFixture::new(1);
        let snapshots = RuleRegistry::from_state(Default::default())
            .expect("rules")
            .snapshots();
        let VersionChannel {
            mut publisher,
            port,
        } = VersionPublisher::open(&mut fixture.store, snapshots).expect("publisher");
        let prior: LocalDate = "2025-01-01".parse().expect("prior");
        let affected: LocalDate = "2025-01-02".parse().expect("affected");
        let next: LocalDate = "2025-01-03".parse().expect("next");
        let unaffected: LocalDate = "2025-01-20".parse().expect("unaffected");
        let (reply, received) = oneshot::channel();
        publisher
            .receive_in_zone(
                &mut fixture.store,
                VersionCommand::Subscribe(SubscribeCommand {
                    subscriber: VersionSubscriber::Registry,
                    dates: BTreeSet::from([prior, affected, next, unaffected]),
                    reply,
                }),
                jiff::tz::TimeZone::UTC,
            )
            .expect("subscribe");
        let initial = received.blocking_recv().expect("reply").expect("dates");
        fixture.bump_fact_version();
        publisher
            .publish_days_in_zone(
                &mut fixture.store,
                jiff::tz::TimeZone::UTC,
                VersionState::day,
            )
            .expect("publish fact");
        let after_fact = port.updates.borrow().days.clone();
        assert_ne!(
            after_fact.get(&affected).expect("subscribed day").versions,
            initial
                .days
                .get(&affected)
                .expect("subscribed day")
                .versions
        );
        assert_eq!(
            after_fact
                .get(&unaffected)
                .expect("subscribed day")
                .versions,
            initial
                .days
                .get(&unaffected)
                .expect("subscribed day")
                .versions
        );
        let midnight = "2025-01-03T00:00:00Z"
            .parse::<jiff::Timestamp>()
            .expect("midnight")
            .as_millisecond();
        fixture
            .store
            .create_annotations(
                crate::persistence::dispatch::input::StoreInput::from(
                    quartz_schema::annotations::AnnotationsCreateRequest {
                        entities: vec![quartz_schema::annotations::CreateAnnotation {
                            uuid: quartz_schema::annotations::AnnotationId(
                                "00000000-0000-4000-8000-000000000099"
                                    .parse()
                                    .expect("uuid"),
                            ),
                            kind: quartz_schema::annotations::AnnotationKind::Note,
                            values: quartz_schema::annotations::AnnotationValues {
                                start_utc_ms: midnight - 1000,
                                end_utc_ms: midnight + 1000,
                                category: None,
                                label_preset: Some(
                                    quartz_schema::annotations::AnnotationLabelPreset::Rest,
                                ),
                                label: None,
                                note: None,
                            },
                        }],
                    },
                )
                .0,
                quartz_domain::capture::UtcInstant::try_from(midnight).expect("UTC"),
            )
            .expect("midnight annotation");
        publisher
            .publish_days_in_zone(
                &mut fixture.store,
                jiff::tz::TimeZone::UTC,
                VersionState::day,
            )
            .expect("publish annotation");
        let after_ann = port.updates.borrow().days.clone();
        assert_ne!(
            after_ann.get(&affected).expect("subscribed day").versions,
            after_fact.get(&affected).expect("subscribed day").versions
        );
        assert_ne!(
            after_ann.get(&next).expect("subscribed day").versions,
            after_fact.get(&next).expect("subscribed day").versions
        );
        assert_eq!(
            after_ann.get(&prior).expect("subscribed day").versions,
            after_fact.get(&prior).expect("subscribed day").versions
        );
        assert_eq!(
            after_ann.get(&unaffected).expect("subscribed day").versions,
            after_fact
                .get(&unaffected)
                .expect("subscribed day")
                .versions
        );
    }
}
