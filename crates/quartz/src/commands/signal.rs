use clap::{Args, ValueEnum};
use hmac::Mac;
use quartz_core::selfreg_external::{
    auth::mac,
    crypto::{SecretKey, SecretProvider, wipe},
};
use quartz_schema as wire;
use snafu::Snafu;
use std::{
    io::{Read, Write},
    path::PathBuf,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Kind {
    Start,
    Reserve,
    Immediate,
    Report,
    PolicyEvidence,
    Heartbeat,
}
impl Kind {
    fn op(self) -> quartz_protocol::Op {
        match self {
            Self::Start => quartz_protocol::Op::SignalStart,
            Self::Reserve => quartz_protocol::Op::SignalReserve,
            Self::Immediate => quartz_protocol::Op::SignalImmediate,
            Self::Report => quartz_protocol::Op::SignalReport,
            Self::PolicyEvidence => quartz_protocol::Op::SignalPolicyEvidence,
            Self::Heartbeat => quartz_protocol::Op::SignalHeartbeat,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Suggestion {
    Satisfied,
    Unsatisfied,
}
#[derive(Debug, PartialEq, Eq, Args)]
#[command(
    after_help = "AutoHotkey: run quartz.exe signal start --source <ID> --chain <ID> --secret-file C:\\Quartz\\source.key\nTask Scheduler: use quartz.exe as the program and the same arguments; keep the key in the file.\nUse --secret-file - to read the key from stdin. No plaintext secret argument is accepted."
)]
pub(crate) struct SignalCommand {
    #[arg(value_enum)]
    pub kind: Kind,
    #[arg(long)]
    pub source: wire::selfreg::ExternalSourceId,
    #[arg(long)]
    pub secret_file: PathBuf,
    #[arg(long, conflicts_with = "policy", required_if_eq_any([("kind", "start"), ("kind", "reserve"), ("kind", "immediate"), ("kind", "report")]))]
    pub chain: Option<wire::selfreg::ProtocolObjectId>,
    #[arg(long, required_if_eq("kind", "policy-evidence"))]
    pub policy: Option<wire::selfreg::ProtocolObjectId>,
    /// Business occurrence time as Unix milliseconds; defaults to now.
    #[arg(long)]
    pub at: Option<i64>,
    #[arg(long, default_value = "{\"kind\":\"present\"}")]
    pub evidence_json: String,
    /// Reuse this UUID and the same business fields when retrying.
    #[arg(long)]
    pub request_uuid: Option<wire::selfreg::SelfregRequestUuid>,
    /// Use a known version instead of reading the current version.
    #[arg(long)]
    pub expected_version: Option<u64>,
    #[arg(long)]
    pub goal: Option<String>,
    #[arg(long)]
    pub unit_type: Option<String>,
    #[arg(long)]
    pub count: Option<std::num::NonZeroU32>,
    #[arg(long, value_enum, required_if_eq("kind", "policy-evidence"))]
    pub suggestion: Option<Suggestion>,
}
#[derive(Debug, Snafu)]
#[snafu(module)]
pub(crate) enum Error {
    #[snafu(display("could not read secret file or stdin"))]
    Read { source: std::io::Error },
    #[snafu(display("secret must contain 64 lowercase hexadecimal characters"))]
    InvalidSecret,
    #[snafu(display("invalid signal arguments or inactive target"))]
    Arguments,
    #[snafu(display("invalid structured signal evidence"))]
    Json { source: serde_json::Error },
    #[snafu(display("could not submit signal: {source}"))]
    Core { source: quartz_pipe::CallCoreError },
    #[snafu(display("could not generate signal request identity"))]
    Random {
        source: quartz_core::selfreg_external::crypto::CryptoError,
    },
    #[snafu(display("could not read current time"))]
    Clock,
    #[snafu(display("could not print signal receipt"))]
    Output { source: std::io::Error },
}
pub(crate) struct BuildContext {
    pub now_ms: i64,
    pub uuid: wire::selfreg::SelfregRequestUuid,
    pub version: wire::selfreg::SelfregVersion,
    pub target: Option<wire::selfreg::FocusActivityRef>,
}
pub(crate) fn sign(
    op: quartz_protocol::Op,
    payload: &wire::selfreg::ExternalSignal,
    now_ms: i64,
    key: &SecretKey,
) -> Result<wire::selfreg::SignedSignal, Error> {
    let body = serde_json::to_string(payload).map_err(|source| Error::Json { source })?;
    let (source_id, request_uuid) = match payload {
        wire::selfreg::ExternalSignal::Start {
            source_id,
            request_uuid,
            ..
        }
        | wire::selfreg::ExternalSignal::Reserve {
            source_id,
            request_uuid,
            ..
        }
        | wire::selfreg::ExternalSignal::Immediate {
            source_id,
            request_uuid,
            ..
        }
        | wire::selfreg::ExternalSignal::Report {
            source_id,
            request_uuid,
            ..
        }
        | wire::selfreg::ExternalSignal::PolicyEvidence {
            source_id,
            request_uuid,
            ..
        }
        | wire::selfreg::ExternalSignal::Heartbeat {
            source_id,
            request_uuid,
            ..
        } => (source_id, request_uuid),
    };
    let timestamp: wire::selfreg::SignalTimestamp = now_ms
        .div_euclid(1000)
        .to_string()
        .try_into()
        .map_err(|_| Error::Clock)?;
    let signature = quartz_domain::text::encode_hex(
        &mac(
            key,
            op.signal_path().ok_or(Error::Arguments)?,
            timestamp.as_str(),
            &body,
        )
        .finalize()
        .into_bytes(),
    );
    Ok(wire::selfreg::SignedSignal {
        source_id: source_id.clone(),
        request_uuid: request_uuid.clone(),
        body,
        timestamp,
        signature: signature.try_into().map_err(|_| Error::Arguments)?,
    })
}
pub(crate) fn read_secret(input: impl Read) -> Result<SecretKey, Error> {
    let mut bytes = Vec::new();
    let result = (|| {
        input
            .take(129)
            .read_to_end(&mut bytes)
            .map_err(|source| Error::Read { source })?;
        if bytes.len() > 128 {
            return Err(Error::InvalidSecret);
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| Error::InvalidSecret)?
            .trim();
        SecretKey::from_hex(text).map_err(|_| Error::InvalidSecret)
    })();
    wipe(&mut bytes);
    result
}
impl SignalCommand {
    pub(crate) fn build(
        &self,
        context: &BuildContext,
    ) -> Result<wire::selfreg::ExternalSignal, Error> {
        if self.kind == Kind::Heartbeat && (self.chain.is_some() || self.policy.is_some())
            || self.kind != Kind::Start && (self.goal.is_some() || self.unit_type.is_some())
            || self.kind != Kind::Reserve && self.count.is_some()
            || self.kind != Kind::PolicyEvidence && self.suggestion.is_some()
        {
            return Err(Error::Arguments);
        }
        let observation: wire::selfreg::ExternalObservation =
            serde_json::from_str(&self.evidence_json).map_err(|source| Error::Json { source })?;
        let object = self.chain.as_ref().or(self.policy.as_ref());
        Ok(match self.kind {
            Kind::Start => wire::selfreg::ExternalSignal::Start {
                source_id: self.source.clone(),
                request_uuid: context.uuid.clone(),
                expected_version: context.version,
                at: self.at.unwrap_or(context.now_ms),
                evidence: observation,
                object: object.cloned().ok_or(Error::Arguments)?,
                goal: self.goal.clone(),
                unit_type: self.unit_type.clone(),
            },
            Kind::Reserve => wire::selfreg::ExternalSignal::Reserve {
                source_id: self.source.clone(),
                request_uuid: context.uuid.clone(),
                expected_version: context.version,
                at: self.at.unwrap_or(context.now_ms),
                evidence: observation,
                object: object.cloned().ok_or(Error::Arguments)?,
                count: self.count,
                stage: None,
            },
            Kind::Immediate => {
                let Some(wire::selfreg::FocusActivityRef::Reservation {
                    generation, stage, ..
                }) = &context.target
                else {
                    return Err(Error::Arguments);
                };
                wire::selfreg::ExternalSignal::Immediate {
                    source_id: self.source.clone(),
                    request_uuid: context.uuid.clone(),
                    expected_version: context.version,
                    at: self.at.unwrap_or(context.now_ms),
                    evidence: observation,
                    object: object.cloned().ok_or(Error::Arguments)?,
                    generation: *generation,
                    stage: *stage,
                }
            }
            Kind::Report => wire::selfreg::ExternalSignal::Report {
                source_id: self.source.clone(),
                request_uuid: context.uuid.clone(),
                expected_version: context.version,
                at: self.at.unwrap_or(context.now_ms),
                evidence: observation,
                object: object.cloned().ok_or(Error::Arguments)?,
                target: context.target.as_ref().ok_or(Error::Arguments)?.clone(),
            },
            Kind::PolicyEvidence => wire::selfreg::ExternalSignal::PolicyEvidence {
                source_id: self.source.clone(),
                request_uuid: context.uuid.clone(),
                expected_version: context.version,
                at: self.at.unwrap_or(context.now_ms),
                evidence: observation,
                object: object.cloned().ok_or(Error::Arguments)?,
                logical_day: None,
                anchor: None,
                suggestion: match self.suggestion.ok_or(Error::Arguments)? {
                    Suggestion::Satisfied => wire::selfreg::ExternalPolicySuggestion::Satisfied,
                    Suggestion::Unsatisfied => wire::selfreg::ExternalPolicySuggestion::Unsatisfied,
                },
            },
            Kind::Heartbeat => wire::selfreg::ExternalSignal::Heartbeat {
                source_id: self.source.clone(),
                request_uuid: context.uuid.clone(),
                expected_version: context.version,
                at: self.at.unwrap_or(context.now_ms),
                evidence: observation,
                object: None,
            },
        })
    }
    pub(crate) fn run(self) -> Result<(), Error> {
        let key = if self.secret_file == std::path::Path::new("-") {
            read_secret(std::io::stdin().lock())?
        } else {
            read_secret(
                std::fs::File::open(&self.secret_file).map_err(|source| Error::Read { source })?,
            )?
        };
        let mut version = self.expected_version.map(wire::selfreg::SelfregVersion);
        let mut target = None;
        if version.is_none() || matches!(self.kind, Kind::Report | Kind::Immediate) {
            let mut client =
                quartz_pipe::CoreClient::connect().map_err(|source| Error::Core { source })?;
            if let Some(object) = &self.chain {
                let view = client
                    .call(&wire::selfreg::FocusGetRequest {
                        object: object.clone(),
                    })
                    .map_err(|source| Error::Core { source })?;
                version = version.or(Some(view.version));
                target = activity(&view.state);
            } else {
                let view = client
                    .call(&wire::selfreg::FocusChainsRequest {
                        archived: None,
                        after: None,
                        limit: std::num::NonZeroU32::new(1),
                    })
                    .map_err(|source| Error::Core { source })?;
                version = version.or(Some(view.version));
            }
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::Clock)?
            .as_millis()
            .try_into()
            .map_err(|_| Error::Clock)?;
        let uuid = match &self.request_uuid {
            Some(id) => id.clone(),
            None => random_uuid()?,
        };
        let payload = self.build(&BuildContext {
            now_ms,
            uuid,
            version: version.ok_or(Error::Arguments)?,
            target,
        })?;
        let envelope = sign(self.kind.op(), &payload, now_ms, &key)?;
        let mut client = quartz_pipe::CoreClient::open(
            async {
                quartz_pipe::PipeClient::connect()
                    .await
                    .map(quartz_pipe::PipeClient::into_inner)
                    .map_err(|source| quartz_pipe::CallCoreError::Open { source })
            },
            Some(quartz_protocol::HelloRole::External),
        )
        .map_err(|source| Error::Core { source })?;
        let result = match self.kind {
            Kind::Start => serde_json::to_value(
                client
                    .call(&wire::selfreg::SignalStartRequest(envelope))
                    .map_err(|source| Error::Core { source })?,
            ),
            Kind::Reserve => serde_json::to_value(
                client
                    .call(&wire::selfreg::SignalReserveRequest(envelope))
                    .map_err(|source| Error::Core { source })?,
            ),
            Kind::Immediate => serde_json::to_value(
                client
                    .call(&wire::selfreg::SignalImmediateRequest(envelope))
                    .map_err(|source| Error::Core { source })?,
            ),
            Kind::Report => serde_json::to_value(
                client
                    .call(&wire::selfreg::SignalReportRequest(envelope))
                    .map_err(|source| Error::Core { source })?,
            ),
            Kind::PolicyEvidence => serde_json::to_value(
                client
                    .call(&wire::selfreg::SignalPolicyEvidenceRequest(envelope))
                    .map_err(|source| Error::Core { source })?,
            ),
            Kind::Heartbeat => serde_json::to_value(
                client
                    .call(&wire::selfreg::SignalHeartbeatRequest(envelope))
                    .map_err(|source| Error::Core { source })?,
            ),
        }
        .map_err(|source| Error::Json { source })?;
        let mut out = std::io::stdout().lock();
        serde_json::to_writer(&mut out, &result).map_err(|source| Error::Json { source })?;
        writeln!(out).map_err(|source| Error::Output { source })
    }
}
fn random_uuid() -> Result<wire::selfreg::SelfregRequestUuid, Error> {
    let key = crate::platform::windows::dpapi::WindowsSecrets
        .generate()
        .map_err(|source| Error::Random { source })?;
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&key.bytes()[..16]);
    Ok(wire::selfreg::SelfregRequestUuid(
        wire::Uuid::from_random_bytes(bytes),
    ))
}
fn activity(state: &wire::selfreg::FocusObjectState) -> Option<wire::selfreg::FocusActivityRef> {
    let object = match &state.definition {
        wire::selfreg::FocusDefinitionView::Chain { definition } => &definition.id,
        wire::selfreg::FocusDefinitionView::Reservation { definition } => &definition.id,
    };
    let task = |task: &wire::selfreg::FocusTaskState| wire::selfreg::FocusActivityRef::Task {
        object: object.clone(),
        generation: state.generation,
        session_uuid: task.session_uuid.clone(),
    };
    let reservation =
        |r: &wire::selfreg::FocusReservationState| wire::selfreg::FocusActivityRef::Reservation {
            object: object.clone(),
            generation: r.generation,
            stage: r.stage,
        };
    match &state.phase {
        wire::selfreg::FocusPhase::Running { task: t } => Some(task(t)),
        wire::selfreg::FocusPhase::Waiting { reservation: r } => Some(reservation(r)),
        wire::selfreg::FocusPhase::AwaitingJudgment { active } => Some(match active {
            wire::selfreg::FocusActivity::Task { task: t } => task(t),
            wire::selfreg::FocusActivity::Reservation { reservation: r } => reservation(r),
        }),
        wire::selfreg::FocusPhase::Ready => None,
    }
}

#[cfg(test)]
mod tests;
