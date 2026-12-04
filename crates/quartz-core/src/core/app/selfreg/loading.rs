//! Transactional observations required before deciding a request.
use super::{
    CaptureFactKind, Command, Error, LoadedRequest, LoadedState, Request, Selfreg, calls, focus,
};
use quartz_data::store::selfreg as storage;
use quartz_domain::selfreg::ctdp;

impl Selfreg {
    pub(super) fn load_request(
        &self,
        connection: &mut storage::SelfregTx<'_>,
        request: &Request,
    ) -> Result<LoadedRequest, Error> {
        if !connection.enabled()? {
            return Err(Error::Disabled);
        }
        if let Command::External(verified) = &request.command {
            verified
                .validate(connection)
                .map_err(|source| Error::External { source })?;
        }
        let external_source = connection.external_source_id(&request.command.identity().1)?;
        // Replays do not require a loaded cache or fresh command dependencies.
        if let Some(stored) = connection.request(&request.uuid)? {
            return Ok(LoadedRequest::Replay(stored));
        }
        let current = self.snapshot()?;
        let persisted_version = connection.last_event_id()?;
        let redactions = connection.redaction_ranges()?;
        let focus = match &request.command {
            Command::Focus(request) => Some(focus::Loaded::load(self, connection, request)),
            _ => None,
        };
        let monitor_evidence = match &request.command {
            Command::Monitor(candidate) => Some(match candidate.kind {
                CaptureFactKind::Interval => connection.capture_evidence(
                    candidate.barrier.run,
                    candidate.first,
                    candidate.last,
                ),
                CaptureFactKind::Availability => match candidate.committed_ids {
                    Some((first, last)) => {
                        connection.availability_evidence(candidate.barrier.run, first, last)
                    }
                    None => Ok(None),
                },
            }),
            _ => None,
        };
        let rule_object = match &request.command {
            Command::AllowWithRule {
                command:
                    ctdp::UserCommand {
                        action: ctdp::UserAction::JudgeAllow { target, .. },
                        ..
                    },
                ..
            } => Some(connection.chain_id(&target.object)),
            Command::Focus(request) => match request.as_ref() {
                calls::focus::WriteRequest::JudgeAllow(r)
                    if matches!(
                        &r.precedent,
                        quartz_protocol::selfreg::PrecedentChoice::New {
                            machine_condition: Some(_),
                            ..
                        }
                    ) =>
                {
                    Some(connection.chain_id(&r.suspect.object.0.clone().into()))
                }
                _ => None,
            },
            _ => None,
        };
        Ok(LoadedRequest::Fresh(Box::new(LoadedState {
            current,
            persisted_version,
            redactions,
            focus,
            monitor_evidence,
            rule_object,
            external_source,
        })))
    }
}
