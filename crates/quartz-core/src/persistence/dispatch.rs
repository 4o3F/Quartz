//! Bounded I/O and main-thread admission to the database writer.

use super::{categories::CategoryRequest, data::DataRequest, diagnostics::WriteFailure};
use crate::persistence::diagnostics::WriteFailureExt;
use crate::store::{Store, annotations::ExecuteAnnotationWritesError};
use crossbeam_channel::{Receiver, Sender, bounded};
use quartz_domain::capture::UtcInstant;
use quartz_protocol::{ErrorKind, ProtocolError};
use tokio::sync::oneshot;

/// Wire body selected by the write operation.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum WriteResponse {
    Rules(quartz_protocol::rules::RuleSetsWriteResponse),
    Annotations(quartz_protocol::annotations::AnnotationsResponse),
    Category(quartz_protocol::categories::CategoryResponse),
    Settings(quartz_protocol::settings::SettingsResponse),
    DataBackup(quartz_protocol::data::BackupEntry),
    DataCompact(quartz_protocol::data::DataCompactResponse),
    DataDeleteRange(quartz_protocol::data::DataDeleteRangeResponse),
    BrowserStreamRegistered(crate::store::browser::BrowserStreamRowId),
    Accepted(quartz_protocol::status::AcceptedBody),
}
impl WriteRequest {
    pub fn decode(
        op: quartz_protocol::Op,
        body: serde_json::Value,
    ) -> Result<Self, serde_json::Error> {
        use crate::rules::write::RuleMutation;
        let request = match op {
            quartz_protocol::Op::RulesTextImport => serde_json::from_value(body)
                .map(RuleMutation::Import)
                .map(Self::Rules),
            quartz_protocol::Op::RuleSetsEdit => serde_json::from_value(body)
                .map(RuleMutation::Edit)
                .map(Self::Rules),
            quartz_protocol::Op::RuleSetsSetEnabled => serde_json::from_value(body)
                .map(RuleMutation::SetEnabled)
                .map(Self::Rules),
            quartz_protocol::Op::RuleSetsDelete => serde_json::from_value(body)
                .map(RuleMutation::Delete)
                .map(Self::Rules),
            quartz_protocol::Op::CategoriesCreate => serde_json::from_value(body)
                .map(CategoryRequest::Create)
                .map(Self::Categories),
            quartz_protocol::Op::CategoriesUpdate => serde_json::from_value(body)
                .map(CategoryRequest::Update)
                .map(Self::Categories),
            quartz_protocol::Op::CategoriesReorder => serde_json::from_value(body)
                .map(CategoryRequest::Reorder)
                .map(Self::Categories),
            quartz_protocol::Op::CategoriesArchive => serde_json::from_value(body)
                .map(CategoryRequest::Archive)
                .map(Self::Categories),
            quartz_protocol::Op::AnnotationsCreate => serde_json::from_value(body)
                .map(AnnotationWrite::Create)
                .map(Self::Annotations),
            quartz_protocol::Op::AnnotationsUpdate => serde_json::from_value(body)
                .map(AnnotationWrite::Update)
                .map(Self::Annotations),
            quartz_protocol::Op::AnnotationsDelete => serde_json::from_value(body)
                .map(AnnotationWrite::Delete)
                .map(Self::Annotations),
            quartz_protocol::Op::SettingsGet => {
                serde_json::from_value::<quartz_protocol::settings::SettingsGetRequest>(body)
                    .map(|_| Self::SettingsGet)
            }
            quartz_protocol::Op::SettingsSet => serde_json::from_value(body).map(Self::SettingsSet),
            quartz_protocol::Op::DataBackup => {
                serde_json::from_value::<quartz_protocol::data::DataBackupRequest>(body)
                    .map(|_| Self::Data(DataRequest::Backup))
            }
            quartz_protocol::Op::DataCompact => {
                serde_json::from_value::<quartz_protocol::data::DataCompactRequest>(body)
                    .map(|_| Self::Data(DataRequest::Compact))
            }
            quartz_protocol::Op::DataDeleteSubject => serde_json::from_value(body)
                .map(DataRequest::DeleteSubject)
                .map(Self::Data),
            quartz_protocol::Op::DataDeleteRange => serde_json::from_value(body)
                .map(DataRequest::DeleteRange)
                .map(Self::Data),
            _ => unreachable!("write decoding follows implemented operation dispatch"),
        }?;
        Ok(request)
    }
    pub fn execute(
        self,
        store: &mut Store,
        now: UtcInstant,
        settings: Option<&PreparedSettings>,
        registry: &mut crate::rules::registry::RegistryShell,
    ) -> Result<WriteResponse, ProtocolError> {
        let result = match self {
            Self::Rules(request) => {
                return request
                    .execute(registry, store, now)
                    .map(WriteResponse::Rules);
            }
            Self::Categories(request) => return request.execute(store),
            Self::Data(request) => return request.execute(store, now, registry),
            Self::PurgeExpiredTitles => {
                return super::data::purge_expired_titles_for_store(store, now)
                    .map(|_| WriteResponse::Accepted(quartz_protocol::status::AcceptedBody))
                    .map_err(|error| WriteFailure::run_title_purge(&error).into_protocol_error());
            }
            Self::RegisterBrowserStream(hello) => {
                return store
                    .upsert_browser_stream(hello.browser, &hello.profile_instance_id, now)
                    .map(WriteResponse::BrowserStreamRegistered)
                    .map_err(|error| {
                        let crate::store::browser::UpsertBrowserStreamError::Database { source } =
                            error;
                        WriteFailure::database(&source).into_protocol_error()
                    });
            }
            Self::SettingsGet | Self::SettingsSet(_) => {
                let ports = settings.ok_or_else(|| ProtocolError::new(ErrorKind::Internal))?;
                match self {
                    Self::SettingsSet(update) => {
                        let autostart = ports.autostart;
                        let updated = store
                            .update_settings(update)
                            .map_err(|error| WriteFailure::setting(&error).into_protocol_error())?;
                        if updated.retention_changed
                            == crate::store::settings::RetentionChange::Changed
                            && updated.title_retention
                                != quartz_protocol::settings::TitleRetention::Forever
                        {
                            // The setting is committed; a failed purge is retried at the next
                            // startup or logical-day rollover instead of reporting a failed set.
                            if let Err(error) = super::data::purge_expired_titles_for_retention(
                                store,
                                updated.title_retention,
                                now,
                            ) {
                                tracing::error!(%error, "title retention purge after setting change failed");
                            }
                        }
                        return Ok(WriteResponse::Settings(
                            quartz_protocol::settings::SettingsResponse {
                                selfreg: Some(store.selfreg_settings().map_err(|error| {
                                    WriteFailure::setting(&error).into_protocol_error()
                                })?),
                                ui: updated.ui,
                                effective: updated.ui.resolve(ports.system),
                                autostart,
                                title_retention: updated.title_retention,
                            },
                        ));
                    }
                    Self::SettingsGet => {
                        let autostart = ports.autostart;
                        let stored = store
                            .app_settings()
                            .map_err(|error| WriteFailure::setting(&error).into_protocol_error())?;
                        return Ok(WriteResponse::Settings(
                            quartz_protocol::settings::SettingsResponse {
                                selfreg: Some(store.selfreg_settings().map_err(|error| {
                                    WriteFailure::setting(&error).into_protocol_error()
                                })?),
                                ui: stored.ui,
                                effective: stored.ui.resolve(ports.system),
                                autostart,
                                title_retention: stored.title_retention,
                            },
                        ));
                    }
                    _ => unreachable!("settings dispatch"),
                }
            }
            Self::Annotations(AnnotationWrite::Create(request)) => store
                .create_annotations(request, now)
                .map(WriteResponse::Annotations),
            Self::Annotations(AnnotationWrite::Update(request)) => store
                .update_annotations(request, now)
                .map(WriteResponse::Annotations),
            Self::Annotations(AnnotationWrite::Delete(request)) => store
                .delete_annotations(request)
                .map(|()| WriteResponse::Accepted(quartz_protocol::status::AcceptedBody)),
            #[cfg(any(test, feature = "test-support"))]
            Self::BumpMetadata { outcome } => {
                return store
                    .test_metadata_write(outcome)
                    .map(|()| WriteResponse::Accepted(quartz_protocol::status::AcceptedBody))
                    .map_err(|_| ProtocolError::new(ErrorKind::Internal));
            }
        };
        result.map_err(annotation_write_error)
    }
}

fn annotation_write_error(error: ExecuteAnnotationWritesError) -> ProtocolError {
    let kind = match error {
        ExecuteAnnotationWritesError::InvalidRange => ErrorKind::InvalidRange,
        ExecuteAnnotationWritesError::MissingAnnotation => ErrorKind::AnnotationNotFound,
        ExecuteAnnotationWritesError::InvalidFields
        | ExecuteAnnotationWritesError::InvalidCategory
        | ExecuteAnnotationWritesError::ChangeKind
        | ExecuteAnnotationWritesError::DuplicateIdentity => ErrorKind::BadRequest,
        ExecuteAnnotationWritesError::Database { source } => {
            return WriteFailure::database(&source).into_protocol_error();
        }
        ExecuteAnnotationWritesError::Version { source } => {
            return WriteFailure::version(&source).into_protocol_error();
        }
        ExecuteAnnotationWritesError::InvalidStoredAnnotation => {
            return WriteFailure::StoredAnnotation.into_protocol_error();
        }
        ExecuteAnnotationWritesError::Identity { .. } => {
            return WriteFailure::Identity.into_protocol_error();
        }
    };
    ProtocolError::new(kind)
}

/// Limits pending user writes independently of capture persistence and queries.
pub const WRITE_CHANNEL_CAPACITY: usize = 8;

/// User writes executed serially by the database loop after capture commits.
#[derive(Debug)]
pub enum WriteRequest {
    Rules(crate::rules::write::RuleMutation),
    SettingsGet,
    SettingsSet(quartz_protocol::settings::SettingsSetRequest),
    Annotations(AnnotationWrite),
    Categories(CategoryRequest),
    Data(DataRequest),
    RegisterBrowserStream(quartz_protocol::browser::BrowserHello),
    PurgeExpiredTitles,
    #[cfg(any(test, feature = "test-support"))]
    BumpMetadata {
        outcome: TestCommit,
    },
}
impl WriteRequest {
    /// Returns true for operations that require an idle WAL reader (VACUUM / WAL truncation).
    pub(crate) fn requires_idle_reader(&self) -> bool {
        match self {
            Self::Data(request) => request.requires_idle_reader(),
            Self::PurgeExpiredTitles => true,
            Self::SettingsSet(request) => request.title_retention.is_some_and(|retention| {
                retention != quartz_protocol::settings::TitleRetention::Forever
            }),
            _ => false,
        }
    }
}
/// Annotation transaction selected by the three typed IPC operations.
#[derive(Debug)]
pub enum AnnotationWrite {
    Create(quartz_protocol::annotations::AnnotationsCreateRequest),
    Update(quartz_protocol::annotations::AnnotationsUpdateRequest),
    Delete(quartz_protocol::annotations::AnnotationsDeleteRequest),
}
#[cfg(any(test, feature = "test-support"))]
pub use crate::store::versions::TestCommit;
#[derive(Clone)]
pub struct CompletionWake(std::sync::Arc<dyn Fn() + Send + Sync>);
impl std::fmt::Debug for CompletionWake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompletionWake").finish_non_exhaustive()
    }
}
impl CompletionWake {
    pub fn wake(&self) {
        (self.0)();
    }
}
#[derive(Debug)]
pub struct WriteCommand {
    pub completion: Option<CompletionWake>,
    pub request: WriteRequest,
    pub reply: oneshot::Sender<Result<WriteResponse, ProtocolError>>,
    pub settings: Option<PreparedSettings>,
}
/// Database settings context containing the already completed platform result.
#[derive(Clone)]
pub struct PreparedSettings {
    pub system: quartz_protocol::settings::EffectiveUiSettings,
    pub notify: crate::ipc::UiPort,
    pub autostart: quartz_protocol::settings::AutostartEnabled,
}
impl std::fmt::Debug for PreparedSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedSettings")
            .field("system", &self.system)
            .field("autostart", &self.autostart)
            .finish_non_exhaustive()
    }
}
#[derive(Clone)]
pub struct SettingsPorts {
    pub system: quartz_protocol::settings::EffectiveUiSettings,
    pub notify: crate::ipc::UiPort,
    pub autostart: std::sync::Arc<dyn crate::core::autostart::AutostartPort>,
}
impl std::fmt::Debug for SettingsPorts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsPorts")
            .field("system", &self.system)
            .finish_non_exhaustive()
    }
}
#[derive(Debug, Clone)]
pub struct WritePort {
    pub selfreg: Option<crate::core::app::SelfregPort>,
    completion: Option<CompletionWake>,
    sender: Sender<WriteCommand>,
    admission: std::sync::Arc<std::sync::Mutex<()>>,
    settings: Option<SettingsPorts>,
    purge_queued: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
#[derive(Debug)]
pub struct WriteChannel {
    pub port: WritePort,
    pub receiver: Receiver<WriteCommand>,
    pub title_purge_queued: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Default for WriteChannel {
    fn default() -> Self {
        Self::new()
    }
}

impl WriteChannel {
    pub fn new() -> Self {
        let (sender, receiver) = bounded(WRITE_CHANNEL_CAPACITY);
        let purge_queued = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        Self {
            port: WritePort {
                selfreg: None,
                completion: None,
                sender,
                admission: Default::default(),
                settings: None,
                purge_queued: std::sync::Arc::clone(&purge_queued),
            },
            receiver,
            title_purge_queued: purge_queued,
        }
    }
}
impl WritePort {
    pub fn with_selfreg(mut self, port: crate::core::app::SelfregPort) -> Self {
        self.selfreg = Some(port);
        self
    }
    /// Coalesces nonblocking title-retention purge requests triggered by logical-day rollover.
    pub fn request_title_purge(&self) {
        use std::sync::atomic::Ordering;
        if self.purge_queued.swap(true, Ordering::AcqRel) {
            return;
        }
        let Ok(_admission) = self.admission.try_lock() else {
            self.purge_queued.store(false, Ordering::Release);
            return;
        };
        let (reply, _received) = oneshot::channel();
        if let Err(error) = self.sender.try_send(WriteCommand {
            completion: None,
            request: WriteRequest::PurgeExpiredTitles,
            reply,
            settings: None,
        }) {
            self.purge_queued.store(false, Ordering::Release);
            tracing::warn!(%error, "could not queue title retention purge");
        }
    }
    pub(crate) fn with_completion_wake(
        mut self,
        wake: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        self.completion = Some(CompletionWake(wake));
        self
    }
    pub fn with_settings(
        mut self,
        system: quartz_protocol::settings::EffectiveUiSettings,
        notify: crate::ipc::UiPort,
        autostart: std::sync::Arc<dyn crate::core::autostart::AutostartPort>,
    ) -> Self {
        self.settings = Some(SettingsPorts {
            system,
            notify,
            autostart,
        });
        self
    }
    #[cfg(any(test, feature = "test-support"))]
    pub async fn call(&self, request: WriteRequest) -> Result<WriteResponse, ProtocolError> {
        self.submit(request)?
            .await
            .map_err(|_| ProtocolError::new(ErrorKind::Internal))?
    }
    /// Admission never blocks. The main thread must not wait for the reply (01 §6): it keeps the
    /// returned receiver and polls it with `try_recv` after a wakeup.
    pub fn submit(
        &self,
        request: WriteRequest,
    ) -> Result<oneshot::Receiver<Result<WriteResponse, ProtocolError>>, ProtocolError> {
        // Serialize producers so a full queue is rejected before platform side effects.
        let _admission = match self.admission.try_lock() {
            Ok(admission) => admission,
            Err(std::sync::TryLockError::WouldBlock) => {
                return Err(ProtocolError::new(ErrorKind::Busy));
            }
            Err(std::sync::TryLockError::Poisoned(_)) => panic!("write admission lock poisoned"),
        };
        if self.sender.is_full() {
            return Err(ProtocolError::new(ErrorKind::Busy));
        }
        let settings = if matches!(
            &request,
            WriteRequest::SettingsGet | WriteRequest::SettingsSet(_)
        ) {
            let ports = self
                .settings
                .as_ref()
                .ok_or_else(|| ProtocolError::new(ErrorKind::Internal))?;
            // Preserve registry-before-database ordering, including requests without an autostart update.
            let desired = match &request {
                WriteRequest::SettingsSet(update) => update.autostart,
                _ => None,
            };
            let autostart = match desired {
                Some(desired) => ports.autostart.set(desired),
                None => ports.autostart.state(),
            }
            .map_err(|error| WriteFailure::autostart(&error).into_protocol_error())?;
            Some(PreparedSettings {
                system: ports.system,
                notify: ports.notify.clone(),
                autostart,
            })
        } else {
            None
        };
        let (reply, received) = oneshot::channel();
        self.sender
            .try_send(WriteCommand {
                completion: self.completion.clone(),
                request,
                reply,
                settings,
            })
            .map_err(|error| {
                ProtocolError::new(match error {
                    crossbeam_channel::TrySendError::Full(_) => ErrorKind::Busy,
                    crossbeam_channel::TrySendError::Disconnected(_) => ErrorKind::Internal,
                })
            })?;
        Ok(received)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn settings_port(
        channel: &WriteChannel,
    ) -> (WritePort, crate::core::autostart::test_support::FakeRunKey) {
        let (autostart, registry) =
            crate::core::autostart::test_support::in_memory_autostart(r"C:\Quartz\quartz.exe");
        (
            channel.port.clone().with_settings(
                quartz_protocol::settings::EffectiveUiSettings {
                    resident: Default::default(),
                    prewarm: Default::default(),
                    ui_language: quartz_protocol::state::UiLanguage::English,
                    locale: None,
                },
                std::sync::Arc::new(|_| Ok(())),
                autostart,
            ),
            registry,
        )
    }
    #[test]
    fn settings_set_full_writer_is_rejected_before_registry_changes() {
        let channel = WriteChannel::new();
        let (port, registry) = settings_port(&channel);
        let mut replies = Vec::new();
        for _ in 0..WRITE_CHANNEL_CAPACITY {
            replies.push(
                port.submit(WriteRequest::BumpMetadata {
                    outcome: TestCommit::Commit,
                })
                .expect("fill writer"),
            );
        }
        let request =
            serde_json::from_value(serde_json::json!({"autostart":true})).expect("settings");
        assert_eq!(
            port.submit(WriteRequest::SettingsSet(request))
                .expect_err("full writer")
                .kind,
            ErrorKind::Busy
        );
        assert!(
            registry.raw().is_none(),
            "rejected settings must not change the registry"
        );
    }
    #[test]
    fn settings_set_registry_failure_does_not_enqueue_database_write() {
        let channel = WriteChannel::new();
        let (port, registry) = settings_port(&channel);
        registry.set_fault(crate::core::autostart::test_support::FakeRegistryFault::FailWrite);
        let request =
            serde_json::from_value(serde_json::json!({"autostart":true,"language":"zh-CN"}))
                .expect("settings");
        assert_eq!(
            port.submit(WriteRequest::SettingsSet(request))
                .expect_err("registry failure")
                .kind,
            ErrorKind::Internal
        );
        assert!(channel.receiver.is_empty());
    }
    #[test]
    fn settings_set_registry_precedes_database_and_is_retained_on_database_failure() {
        let directory = tempfile::tempdir().expect("database directory");
        let data = crate::data_directory::DataDirectory::new(directory.path());
        let mut store = Store::open(&data).expect("store");
        store.seed_categories().expect("categories");
        let mut registry_shell = crate::rules::registry::RegistryShell::open(
            &mut store,
            UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("rules");
        let before = store.app_settings().expect("settings").ui;
        quartz_data::store::test_support::reject_settings_writes(&mut store)
            .expect("reject settings writes");
        let channel = WriteChannel::new();
        let (port, registry) = settings_port(&channel);
        let request =
            serde_json::from_value(serde_json::json!({"autostart":true,"language":"zh-CN"}))
                .expect("settings");
        let _reply = port
            .submit(WriteRequest::SettingsSet(request))
            .expect("platform succeeds");
        assert_eq!(
            registry.raw().as_deref(),
            Some(r#""C:\Quartz\quartz.exe" --autostart"#),
            "registry updated before database executes"
        );
        let command = channel.receiver.try_recv().expect("database command");
        assert!(
            command
                .request
                .execute(
                    &mut store,
                    UtcInstant::try_from(0).expect("UTC"),
                    command.settings.as_ref(),
                    &mut registry_shell
                )
                .is_err()
        );
        assert!(
            registry.raw().is_some(),
            "database failure preserves the completed registry write"
        );
        assert_eq!(store.app_settings().expect("unchanged settings").ui, before);
    }
    #[test]
    fn dispatch_reads_use_query_channel_when_write_queue_is_full() {
        use crate::query::{
            dispatch::{QueryChannel, QueryCommand},
            read::{ReadRequest, ReadResponse},
        };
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
        let directory = tempfile::tempdir().expect("database directory");
        let mut store = Store::open(&crate::data_directory::DataDirectory::new(directory.path()))
            .expect("store");
        store.seed_categories().expect("categories");
        let registry = crate::rules::registry::RegistryShell::open(
            &mut store,
            UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("rules");
        let queries = QueryChannel::new();
        let mut runner = crate::query::runner::QueryRunner::default();
        for (op, body) in [
            (quartz_protocol::Op::CategoriesList, serde_json::json!({})),
            (quartz_protocol::Op::DataInfo, serde_json::json!({})),
            (
                quartz_protocol::Op::RulesTextValidate,
                serde_json::json!({"key":"user.dispatch","base_version":0,"text":"invalid TOML"}),
            ),
        ] {
            let mut reply = queries
                .port
                .submit_read(ReadRequest::decode(op, body).expect("typed read"))
                .expect("read admitted independently");
            let command = queries.receiver.try_recv().expect("query channel");
            assert!(matches!(command, QueryCommand::Read { .. }));
            runner
                .start(&mut store, command, &registry, || {
                    Ok(quartz_protocol::state::Weekday::Monday)
                })
                .expect("read execution");
            let response = reply
                .try_recv()
                .expect("completed read")
                .expect("read result");
            match response {
                ReadResponse::Categories(response) => assert!(!response.entities.is_empty()),
                ReadResponse::DataInfo(response) => assert!(response.database_bytes > 0),
                ReadResponse::RuleValidation(response) => assert!(!response.valid),
            }
        }
        assert_eq!(writes.receiver.len(), WRITE_CHANNEL_CAPACITY);
    }
    #[test]
    fn rule_requests_execute_through_registry_without_actor_special_cases() {
        let directory = tempfile::tempdir().expect("isolated rules");
        let mut store = Store::open(&crate::data_directory::DataDirectory::new(directory.path()))
            .expect("store");
        store.seed_categories().expect("categories");
        let mut registry = crate::rules::registry::RegistryShell::open(
            &mut store,
            UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("registry");
        let request=WriteRequest::decode(quartz_protocol::Op::RuleSetsEdit,serde_json::json!({"key":"user.dispatch","base_version":0,"text":"format='quartz-rules/1'\n[set]\nkey='user.dispatch'\nkind='classification'\nname='Test'\n"})).expect("request");
        request
            .execute(
                &mut store,
                UtcInstant::try_from(0).expect("UTC"),
                None,
                &mut registry,
            )
            .expect("registry dispatch");
    }
    #[test]
    fn full_write_channel_reports_busy_without_waiting() {
        let channel = WriteChannel::new();
        let mut replies = Vec::new();
        for _ in 0..WRITE_CHANNEL_CAPACITY {
            replies.push(
                channel
                    .port
                    .submit(WriteRequest::BumpMetadata {
                        outcome: TestCommit::Commit,
                    })
                    .expect("admitted"),
            );
        }
        assert_eq!(
            channel
                .port
                .submit(WriteRequest::BumpMetadata {
                    outcome: TestCommit::Commit
                })
                .expect_err("full channel")
                .kind,
            ErrorKind::Busy
        );
        assert_eq!(channel.receiver.len(), WRITE_CHANNEL_CAPACITY);
    }
    #[test]
    fn disconnected_writer_reports_internal() {
        let channel = WriteChannel::new();
        drop(channel.receiver);
        assert_eq!(
            channel
                .port
                .submit(WriteRequest::BumpMetadata {
                    outcome: TestCommit::Commit
                })
                .expect_err("closed writer")
                .kind,
            ErrorKind::Internal
        );
    }
    #[test]
    fn title_purge_requests_coalesce_without_blocking() {
        let channel = WriteChannel::new();
        channel.port.request_title_purge();
        channel.port.request_title_purge();
        assert_eq!(channel.receiver.len(), 1);
        let command = channel.receiver.try_recv().expect("queued purge");
        assert!(matches!(command.request, WriteRequest::PurgeExpiredTitles));
        assert!(command.request.requires_idle_reader());
    }
    #[test]
    fn annotation_write_error_maps_missing_annotation_to_annotation_not_found() {
        assert_eq!(
            annotation_write_error(ExecuteAnnotationWritesError::MissingAnnotation).kind,
            ErrorKind::AnnotationNotFound
        );
        assert_eq!(
            annotation_write_error(ExecuteAnnotationWritesError::InvalidRange).kind,
            ErrorKind::InvalidRange
        );
        assert_eq!(
            annotation_write_error(ExecuteAnnotationWritesError::ChangeKind).kind,
            ErrorKind::BadRequest
        );
    }
}
