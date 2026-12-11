//! Bounded I/O and main-thread admission to the database writer.

pub(crate) mod input;
use input::StoreInput;

use super::{
    data::DataRequest,
    diagnostics::{AutostartFailure, WriteFailure},
};
use crate::persistence::diagnostics::WriteFailureExt;
use crossbeam_channel::{Receiver, Sender, bounded};
use quartz_data::store::{
    CategoryMutation, CategoryWriteResponse, ExecuteAnnotationWritesError, Store,
};
use quartz_domain::capture::UtcInstant;
use quartz_protocol::{ErrorKind, ProtocolError};
use tokio::sync::oneshot;

/// Wire body selected by the write operation.
#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum WriteResponse {
    Rules(quartz_schema::rules::RuleSetsWriteResponse),
    Annotations(quartz_schema::annotations::AnnotationsResponse),
    Category(quartz_schema::categories::CategoryResponse),
    Settings(quartz_schema::settings::SettingsResponse),
    DataBackup(quartz_schema::data::BackupEntry),
    DataCompact(quartz_schema::data::DataCompactResponse),
    DataDeleteRange(quartz_schema::data::DataDeleteRangeResponse),
    BrowserStreamRegistered(quartz_data::store::BrowserStreamRowId),
    Accepted(quartz_schema::status::AcceptedBody),
}

#[derive(Debug, snafu::Snafu)]
pub(crate) enum CompleteWriteError {
    #[snafu(display("database writer is busy"))]
    Busy,
    #[snafu(display("could not notify main thread of committed settings"))]
    NotifySettings {
        source: crate::persistence::ports::QueueUiError,
    },
}

impl CompleteWriteError {
    pub(crate) fn into_protocol_error(self) -> ProtocolError {
        ProtocolError::new(match self {
            Self::Busy => ErrorKind::Busy,
            Self::NotifySettings { .. } => ErrorKind::Internal,
        })
    }
}

/// Version and stored-fact changes selected before the request is consumed.
#[derive(Clone, Copy)]
pub(crate) enum WriteEffects {
    None,
    Versions,
    RewriteFacts,
}

impl WriteEffects {
    fn for_request(request: &WriteRequest) -> Self {
        match request {
            WriteRequest::RegisterBrowserStream(_) => Self::None,
            WriteRequest::SettingsSet(update) => {
                if update.title_retention.is_some_and(|retention| {
                    retention != quartz_schema::settings::TitleRetention::Forever
                }) {
                    Self::RewriteFacts
                } else {
                    Self::Versions
                }
            }
            WriteRequest::Rules(_) | WriteRequest::Categories(_) => Self::Versions,
            WriteRequest::Annotations(_) | WriteRequest::PurgeExpiredTitles => Self::RewriteFacts,
            WriteRequest::Data(request) => match request {
                DataRequest::Backup => Self::None,
                DataRequest::Compact => Self::Versions,
                DataRequest::DeleteRange(_) | DataRequest::DeleteSubject(_) => Self::RewriteFacts,
            },
            #[cfg(any(test, feature = "test-support"))]
            WriteRequest::BumpMetadata { .. } => Self::Versions,
        }
    }
}

pub(crate) struct CommittedWrite {
    pub(crate) response: WriteResponse,
    pub(crate) commit: WriteCommit,
}

#[derive(Clone, Copy)]
pub(crate) struct WriteCommit {
    pub(crate) effects: WriteEffects,
    pub(crate) change: WriteChange,
}

#[derive(Clone, Copy)]
pub(crate) enum WriteChange {
    Other,
    DataDeleted,
    RulesChanged,
    SettingsChanged { hotkeys_changed: bool },
}

impl WriteRequest {
    fn commit(&self) -> WriteCommit {
        let change = match self {
            Self::Data(DataRequest::DeleteRange(_) | DataRequest::DeleteSubject(_)) => {
                WriteChange::DataDeleted
            }
            Self::Rules(_) => WriteChange::RulesChanged,
            Self::SettingsSet(update) => WriteChange::SettingsChanged {
                hotkeys_changed: update.selfreg.is_some(),
            },
            _ => WriteChange::Other,
        };
        WriteCommit {
            effects: WriteEffects::for_request(self),
            change,
        }
    }

    #[cfg(test)]
    pub(crate) fn execute(
        self,
        store: &mut Store,
        now: UtcInstant,
        settings: Option<&PreparedSettings>,
        registry: &mut quartz_data::rules::registry::RegistryShell,
    ) -> Result<WriteResponse, ProtocolError> {
        self.execute_with_hotkeys(store, now, settings, registry, &Vec::new)
    }

    pub(crate) fn execute_committed(
        self,
        store: &mut Store,
        now: UtcInstant,
        settings: Option<&PreparedSettings>,
        registry: &mut quartz_data::rules::registry::RegistryShell,
        hotkey_status: &dyn Fn() -> Vec<quartz_schema::settings::HotkeyRegistration>,
    ) -> Result<CommittedWrite, ProtocolError> {
        let commit = self.commit();
        self.execute_with_hotkeys(store, now, settings, registry, hotkey_status)
            .map(|response| CommittedWrite { response, commit })
    }

    fn execute_with_hotkeys(
        self,
        store: &mut Store,
        now: UtcInstant,
        settings: Option<&PreparedSettings>,
        registry: &mut quartz_data::rules::registry::RegistryShell,
        hotkey_status: &dyn Fn() -> Vec<quartz_schema::settings::HotkeyRegistration>,
    ) -> Result<WriteResponse, ProtocolError> {
        let result = match self {
            Self::Rules(request) => {
                return request
                    .0
                    .execute(
                        registry,
                        store,
                        now,
                        quartz_protocol::MAX_RULE_RESPONSE_BYTES,
                    )
                    .map(WriteResponse::Rules)
                    .map_err(crate::persistence::data_error::data_error);
            }
            Self::Categories(request) => {
                return request
                    .execute(store)
                    .map(|response| match response {
                        CategoryWriteResponse::Category(response) => {
                            WriteResponse::Category(response)
                        }
                        CategoryWriteResponse::Accepted => {
                            WriteResponse::Accepted(quartz_schema::status::AcceptedBody)
                        }
                    })
                    .map_err(super::data_error::data_error);
            }
            Self::Data(request) => return request.execute(store, now, registry),
            Self::PurgeExpiredTitles => {
                return super::data::purge_expired_titles_for_store(store, now)
                    .map(|_| WriteResponse::Accepted(quartz_schema::status::AcceptedBody))
                    .map_err(|error| WriteFailure::run_title_purge(&error).into_protocol_error());
            }
            Self::RegisterBrowserStream(hello) => {
                return store
                    .upsert_browser_stream(hello.browser, &hello.profile_instance_id, now)
                    .map(WriteResponse::BrowserStreamRegistered)
                    .map_err(|error| {
                        let quartz_data::store::UpsertBrowserStreamError::Database { source } =
                            error;
                        WriteFailure::database(&source).into_protocol_error()
                    });
            }
            Self::SettingsSet(update) => {
                let ports = settings.ok_or_else(|| ProtocolError::new(ErrorKind::Internal))?;
                let autostart = ports.autostart;
                let updated = store
                    .update_settings(settings_patch(update))
                    .map_err(|error| WriteFailure::setting(&error).into_protocol_error())?;
                ports.mcp.send_replace(updated.mcp);
                if updated.retention_changed == quartz_data::store::RetentionChange::Changed
                    && updated.title_retention != quartz_schema::settings::TitleRetention::Forever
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
                let selfreg = store
                    .selfreg_settings()
                    .map_err(|error| WriteFailure::setting(&error).into_protocol_error())?;
                return Ok(WriteResponse::Settings(
                    quartz_schema::settings::SettingsResponse {
                        mcp: updated.mcp,
                        selfreg: Some(quartz_schema::settings::SelfregSettings {
                            hotkey_status: hotkey_status(),
                            ..selfreg
                        }),
                        ui: updated.ui,
                        effective: updated.ui.resolve(ports.system),
                        autostart,
                        title_retention: updated.title_retention,
                    },
                ));
            }
            Self::Annotations(AnnotationWrite::Create(request)) => store
                .create_annotations(StoreInput::from(request).0, now)
                .map(WriteResponse::Annotations),
            Self::Annotations(AnnotationWrite::Update(request)) => store
                .update_annotations(StoreInput::from(request).0, now)
                .map(WriteResponse::Annotations),
            Self::Annotations(AnnotationWrite::Delete(request)) => store
                .delete_annotations(StoreInput::from(request).0)
                .map(|()| WriteResponse::Accepted(quartz_schema::status::AcceptedBody)),
            #[cfg(any(test, feature = "test-support"))]
            Self::BumpMetadata { outcome } => {
                return store
                    .test_metadata_write(outcome)
                    .map(|()| WriteResponse::Accepted(quartz_schema::status::AcceptedBody))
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

pub struct RuleWrite(quartz_data::rules::write::RuleMutation);
impl From<quartz_data::rules::write::RuleMutation> for RuleWrite {
    fn from(value: quartz_data::rules::write::RuleMutation) -> Self {
        Self(value)
    }
}
impl RuleWrite {
    fn op(&self) -> quartz_protocol::Op {
        use quartz_data::rules::write::RuleMutation;
        use quartz_protocol::Op;
        match &self.0 {
            RuleMutation::Edit(_) => Op::RuleSetsEdit,
            RuleMutation::Import(_) | RuleMutation::CreateMcp(_) => Op::RulesTextImport,
            RuleMutation::SetEnabled(_) => Op::RuleSetsSetEnabled,
            RuleMutation::Delete(_) => Op::RuleSetsDelete,
        }
    }
}
impl std::fmt::Debug for RuleWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuleMutation")
            .field("operation", &self.op().name().unwrap_or_default())
            .finish_non_exhaustive()
    }
}

/// User writes executed serially by the database loop after capture commits.
#[derive(Debug)]
pub enum WriteRequest {
    Rules(RuleWrite),
    SettingsSet(quartz_schema::settings::SettingsSetRequest),
    Annotations(AnnotationWrite),
    Categories(CategoryMutation),
    Data(DataRequest),
    RegisterBrowserStream(quartz_schema::browser::BrowserHello),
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
                retention != quartz_schema::settings::TitleRetention::Forever
            }),
            _ => false,
        }
    }
}
/// Annotation transaction selected by the three typed IPC operations.
#[derive(Debug)]
pub enum AnnotationWrite {
    Create(quartz_schema::annotations::AnnotationsCreateRequest),
    Update(quartz_schema::annotations::AnnotationsUpdateRequest),
    Delete(quartz_schema::annotations::AnnotationsDeleteRequest),
}
#[cfg(any(test, feature = "test-support"))]
pub use quartz_data::store::TestCommit;
#[derive(Clone)]
pub struct CompletionWake(std::sync::Arc<dyn Fn(bool) + Send + Sync>);
impl std::fmt::Debug for CompletionWake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompletionWake").finish_non_exhaustive()
    }
}
impl CompletionWake {
    /// Reports the write result after its reply has been sent, including shutdown rejections.
    pub fn wake(&self, succeeded: bool) {
        (self.0)(succeeded);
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
    pub mcp: tokio::sync::watch::Sender<quartz_schema::settings::McpSettings>,
    pub system: quartz_schema::settings::EffectiveUiSettings,
    pub notify: crate::persistence::ports::UiPort,
    pub autostart: quartz_schema::settings::AutostartEnabled,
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
    pub mcp: tokio::sync::watch::Sender<quartz_schema::settings::McpSettings>,
    pub system: quartz_schema::settings::EffectiveUiSettings,
    pub notify: crate::persistence::ports::UiPort,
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
    completion: Option<CompletionWake>,
    sender: Sender<WriteCommand>,
    admission: std::sync::Arc<std::sync::Mutex<()>>,
    settings: Option<SettingsPorts>,
    purge_queued: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
#[derive(Debug)]
pub struct WriteChannel {
    pub port: WritePort,
    pub(crate) receiver: Receiver<WriteCommand>,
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
        wake: std::sync::Arc<dyn Fn(bool) + Send + Sync>,
    ) -> Self {
        self.completion = Some(CompletionWake(wake));
        self
    }
    pub fn with_settings(
        mut self,
        system: quartz_schema::settings::EffectiveUiSettings,
        notify: crate::persistence::ports::UiPort,
        autostart: std::sync::Arc<dyn crate::core::autostart::AutostartPort>,
        mcp: tokio::sync::watch::Sender<quartz_schema::settings::McpSettings>,
    ) -> Self {
        self.settings = Some(SettingsPorts {
            mcp,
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
    /// Admission never blocks. Callers either await the reply off the main thread or handle the
    /// result through the completion notification (01 §6).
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
        let settings = if let WriteRequest::SettingsSet(update) = &request {
            let ports = self
                .settings
                .as_ref()
                .ok_or_else(|| ProtocolError::new(ErrorKind::Internal))?;
            // Preserve registry-before-database ordering, including requests without an autostart update.
            let autostart = match update.autostart {
                Some(desired) => ports.autostart.set(desired),
                None => ports.autostart.state(),
            }
            .map_err(|error| AutostartFailure::from(&error).into_protocol_error())?;
            Some(PreparedSettings {
                mcp: ports.mcp.clone(),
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

/// Projects the wire request onto values owned by SQLite storage.
fn settings_patch(
    request: quartz_schema::settings::SettingsSetRequest,
) -> quartz_data::store::SettingsPatch {
    StoreInput::from(request).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_completion_errors_preserve_wire_fields() {
        for (error, expected) in [
            (
                CompleteWriteError::Busy,
                serde_json::json!({"code": "busy"}),
            ),
            (
                CompleteWriteError::NotifySettings {
                    source: super::super::ports::QueueUiError,
                },
                serde_json::json!({"code": "internal"}),
            ),
        ] {
            assert_eq!(
                serde_json::to_value(error.into_protocol_error()).expect("write error JSON"),
                expected
            );
        }
    }

    #[test]
    fn rule_write_debug_preserves_operation_context_and_redacts_text() {
        for (op, name, body) in [
            (
                quartz_protocol::Op::RuleSetsEdit,
                "rule_sets.edit",
                serde_json::json!({"key":"user.private-marker","base_version":0,"text":"private rule text"}),
            ),
            (
                quartz_protocol::Op::RulesTextImport,
                "rules_text.import",
                serde_json::json!({"key":"user.private-marker","base_version":0,"text":"private rule text"}),
            ),
            (
                quartz_protocol::Op::RuleSetsSetEnabled,
                "rule_sets.set_enabled",
                serde_json::json!({"key":"user.private-marker","base_version":1,"enabled":false}),
            ),
            (
                quartz_protocol::Op::RuleSetsDelete,
                "rule_sets.delete",
                serde_json::json!({"key":"user.private-marker","base_version":1}),
            ),
        ] {
            let request = crate::ipc::test_support::write(op, body).expect("rule write");
            assert_eq!(
                format!("{request:?}"),
                format!("Rules(RuleMutation {{ operation: {name:?}, .. }})")
            );
        }
    }

    #[test]
    fn settings_patch_preserves_nested_updates_and_explicit_clears() {
        let request = serde_json::from_value(serde_json::json!({
            "autostart": true,
            "mcp": {"enabled": true, "privacy": "detailed"},
            "language": "en",
            "selfreg": {
                "enabled": false,
                "hotkey_chain": null,
                "hotkeys": {"start": null, "reserve": {"modifiers": 3, "key": 112}}
            }
        }))
        .expect("settings request");
        let patch = settings_patch(request);
        assert_eq!(
            patch.mcp,
            Some(quartz_data::store::settings_commands::McpPatch {
                enabled: Some(true),
                privacy: Some(quartz_schema::settings::McpPrivacy::Detailed),
                allow_write: None,
            })
        );
        assert_eq!(
            patch.language,
            Some(quartz_schema::settings::UiLanguageSetting::En)
        );
        assert!(patch.title_retention.is_none());
        let selfreg = patch.selfreg.expect("stored self-control preferences");
        assert_eq!(selfreg.enabled, Some(false));
        assert_eq!(selfreg.hotkey_chain, Some(None));
        let hotkeys = selfreg.hotkeys.expect("partial hotkey update");
        assert_eq!(hotkeys.start, Some(None));
        assert_eq!(
            hotkeys
                .reserve
                .expect("reserve update")
                .expect("binding")
                .key,
            112
        );
        assert!(hotkeys.immediate.is_none());
    }

    fn settings_port(
        channel: &WriteChannel,
    ) -> (WritePort, crate::core::autostart::test_support::FakeRunKey) {
        let (autostart, registry) =
            crate::core::autostart::test_support::in_memory_autostart(r"C:\Quartz\quartz.exe");
        (
            channel.port.clone().with_settings(
                quartz_schema::settings::EffectiveUiSettings {
                    resident: Default::default(),
                    prewarm: Default::default(),
                    ui_language: quartz_schema::state::UiLanguage::English,
                    locale: None,
                },
                std::sync::Arc::new(|_| Ok(())),
                autostart,
                tokio::sync::watch::channel(Default::default()).0,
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
        let data = quartz_data::DataDirectory::new(directory.path());
        let mut store = Store::open(&data).expect("store");
        store.seed_categories().expect("categories");
        let mut registry_shell = quartz_data::rules::registry::RegistryShell::open(
            &mut store,
            UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("rules");
        let before = store.ui_settings().expect("settings");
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
        assert_eq!(store.ui_settings().expect("unchanged settings"), before);
    }
    #[test]
    fn dispatch_reads_use_query_channel_when_write_queue_is_full() {
        use crate::persistence::query_dispatch::{QueryChannel, QueryCommand};
        use quartz_data::query::read::ReadResponse;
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
        let mut store =
            Store::open(&quartz_data::DataDirectory::new(directory.path())).expect("store");
        store.seed_categories().expect("categories");
        let registry = quartz_data::rules::registry::RegistryShell::open(
            &mut store,
            UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("rules");
        let mut queries = QueryChannel::new();
        queries.port = crate::persistence::settings::query_port(
            queries.port,
            quartz_schema::settings::EffectiveUiSettings {
                resident: Default::default(),
                prewarm: Default::default(),
                ui_language: quartz_schema::state::UiLanguage::English,
                locale: None,
            },
            crate::core::autostart::test_support::in_memory_autostart(r"C:\Quartz\quartz.exe").0,
        );
        for (op, body) in [
            (quartz_protocol::Op::SettingsGet, serde_json::json!({})),
            (quartz_protocol::Op::CategoriesList, serde_json::json!({})),
            (quartz_protocol::Op::DataInfo, serde_json::json!({})),
            (
                quartz_protocol::Op::RulesTextValidate,
                serde_json::json!({"key":"user.dispatch","base_version":0,"text":"invalid TOML"}),
            ),
        ] {
            let mut reply = queries
                .port
                .submit_read(crate::ipc::test_support::read(op, body).expect("typed read"))
                .expect("read admitted independently");
            let command = queries.receiver.try_recv().expect("query channel");
            let QueryCommand::Read {
                request,
                settings,
                reply: sender,
            } = command
            else {
                panic!("read command")
            };
            let _ = sender.send(
                request
                    .execute(
                        crate::QUERY_LIMITS,
                        &mut store,
                        &registry,
                        settings.map(|inputs| inputs.into_context(Vec::new())),
                    )
                    .map_err(crate::persistence::data_error::data_error),
            );
            let response = reply
                .try_recv()
                .expect("completed read")
                .expect("read result");
            match response {
                ReadResponse::Settings(response) => assert!(response.selfreg.is_some()),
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
        let mut store =
            Store::open(&quartz_data::DataDirectory::new(directory.path())).expect("store");
        store.seed_categories().expect("categories");
        let mut registry = quartz_data::rules::registry::RegistryShell::open(
            &mut store,
            UtcInstant::try_from(0).expect("UTC"),
        )
        .expect("registry");
        let request=crate::ipc::test_support::write(quartz_protocol::Op::RuleSetsEdit,serde_json::json!({"key":"user.dispatch","base_version":0,"text":"format='quartz-rules/1'\n[set]\nkey='user.dispatch'\nkind='classification'\nname='Test'\n"})).expect("request");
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
