//! Paginated event history with evidence and byte budgets.
use super::{
    Evidence, FOCUS_PAGE_OVERHEAD_BYTES, MAX_FOCUS_PAGE_BYTES, NonZeroU32, SelfregRead,
    SignalSource, Snapshot, bad, ctdp, day, error, evidence, internal, limit, object, rsip,
    storage, version, wire,
};

pub(super) fn event_evidence(value: &storage::Event) -> Evidence {
    match value {
        storage::Event::Ctdp(ctdp::Event::ViolationSuspected { evidence, .. })
        | storage::Event::Rsip(rsip::Event::EvidenceRecorded { evidence, .. }) => evidence.clone(),
        _ => Evidence::None,
    }
}

pub fn history(
    store: &mut SelfregRead<'_>,
    snapshot: &Snapshot,
    request: (
        Option<wire::selfreg::ProtocolObjectId>,
        Option<wire::selfreg::SelfregEventId>,
        Option<NonZeroU32>,
    ),
    protocol: storage::HistoryProtocol,
) -> Result<wire::selfreg::SelfregHistoryResponse, quartz_protocol::ProtocolError> {
    let (id, after, size) = request;
    let relevant: Vec<_> = match protocol {
        storage::HistoryProtocol::Focus => snapshot
            .ctdp
            .chains()
            .keys()
            .chain(snapshot.ctdp.reservations().keys())
            .collect(),
        storage::HistoryProtocol::Policy => snapshot.rsip.policies().keys().collect(),
    };
    let history_complete = relevant
        .into_iter()
        .filter(|object| {
            id.as_ref()
                .is_none_or(|id| id.to_string() == object.as_str())
        })
        .all(|object| !snapshot.incomplete.contains(object));
    let after = after
        .map(|id| i64::try_from(id.0))
        .transpose()
        .map_err(bad)?;
    let rows = store
        .history_page(
            protocol,
            id.as_ref().map(ToString::to_string).as_deref(),
            after,
            limit(size) as u32 + 1,
        )
        .map_err(internal)?;
    let evidence_inputs = rows
        .iter()
        .map(|row| {
            (
                row.event.metadata().request_uuid.clone(),
                event_evidence(&row.event),
            )
        })
        .collect::<Vec<_>>();
    let availability = store
        .evidence_availability(&evidence_inputs)
        .map_err(internal)?;
    let mut events = Vec::new();
    let mut used_bytes = FOCUS_PAGE_OVERHEAD_BYTES;
    let mut more = false;
    for ((row, (_, evidence_value)), available) in
        rows.into_iter().zip(evidence_inputs).zip(availability)
    {
        if events.len() >= limit(size) {
            more = true;
            break;
        }
        let value = serde_json::to_value(&row.event).map_err(internal)?;
        let metadata = row.event.metadata();
        let (context, configuration_version, generation) = match &row.event {
            storage::Event::HistoryRedacted {
                metadata,
                generation,
                ..
            } => (
                day(&metadata.context.logical_day)?,
                metadata.configuration_version,
                *generation,
            ),
            storage::Event::Ctdp(event) => {
                let m = event.metadata();
                (
                    day(&m.context.logical_day)?,
                    m.configuration_version,
                    row.generation,
                )
            }
            storage::Event::Rsip(event) => {
                let m = event.metadata();
                (
                    day(match event {
                        rsip::Event::EvidenceRecorded { day: Some(day), .. }
                        | rsip::Event::PolicyGroupMemberFailed { day, .. }
                        | rsip::Event::PolicyStrengthReset { day, .. }
                        | rsip::Event::PolicySettled { day, .. }
                        | rsip::Event::SettlementDeferred { day, .. } => day,
                        _ => &m.common.context.logical_day,
                    })?,
                    m.common.configuration_version,
                    m.generation,
                )
            }
        };
        let source = match metadata.source {
            SignalSource::User => wire::selfreg::SelfregSignalSource::User,
            SignalSource::Hotkey => wire::selfreg::SelfregSignalSource::Hotkey,
            SignalSource::Tray => wire::selfreg::SelfregSignalSource::Tray,
            SignalSource::Cli => wire::selfreg::SelfregSignalSource::Cli,
            SignalSource::Monitor => wire::selfreg::SelfregSignalSource::Monitor,
            SignalSource::External(_) => wire::selfreg::SelfregSignalSource::External {
                source_id: row
                    .source_uuid
                    .as_ref()
                    .map(|id| id.parse())
                    .transpose()
                    .map_err(internal)?,
            },
        };
        let event = wire::selfreg::SelfregEventRecord {
            id: wire::selfreg::SelfregEventId(row.id.try_into().map_err(internal)?),
            object: object(metadata.object)?,
            kind: row.kind,
            at: metadata.at.get(),
            logical_day: context,
            configuration_version,
            generation: wire::selfreg::ChainGeneration(generation),
            source,
            evidence: evidence(available, &evidence_value, metadata.source)?,
            payload: wire::selfreg::SelfregEventPayload {
                version: storage::PAYLOAD_VERSION,
                data: value,
            },
        };
        let bytes = quartz_data::budget::JsonBytes::measure(&event).map_err(internal)? + 1;
        if used_bytes.saturating_add(bytes) > MAX_FOCUS_PAGE_BYTES {
            if events.is_empty() {
                return Err(error(quartz_protocol::ErrorKind::PageTooLarge));
            }
            more = true;
            break;
        }
        used_bytes += bytes;
        events.push(event);
    }
    let next = more.then(|| events.last().map(|event| event.id)).flatten();
    Ok(wire::selfreg::SelfregHistoryResponse {
        events,
        next,
        version: version(snapshot)?,
        history_complete,
    })
}
