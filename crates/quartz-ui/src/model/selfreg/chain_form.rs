//! Focus-chain form values and protocol definitions.

use crate::format::Msg;
use quartz_i18n::duration::input;
use quartz_protocol as wire;
use std::{
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TaskMode {
    Fixed,
    Open,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReservationMode {
    None,
    Single,
    Two,
}
#[derive(Debug)]
pub(crate) struct ChainForm {
    pub id: wire::selfreg::ProtocolObjectId,
    pub existing: bool,
    pub reservation_id: wire::selfreg::ProtocolObjectId,
    pub reservation_existing: bool,
    pub name: String,
    pub marker: String,
    pub duration: String,
    pub unit_type: String,
    pub arities: String,
    pub task: TaskMode,
    pub observability: wire::selfreg::FocusObservability,
    pub reservation: ReservationMode,
    pub stage_one: String,
    pub stage_two: String,
    pub per_count: String,
    pub original: Option<wire::selfreg::FocusChainDefinition>,
    pub reservation_original: Option<wire::selfreg::FocusReservationDefinition>,
}
impl ChainForm {
    pub fn new(
        id: wire::selfreg::ProtocolObjectId,
        reservation_id: wire::selfreg::ProtocolObjectId,
    ) -> Self {
        Self {
            id,
            existing: false,
            reservation_id,
            reservation_existing: false,
            name: String::new(),
            marker: String::new(),
            duration: "60".into(),
            unit_type: String::new(),
            arities: "3,3,3".into(),
            task: TaskMode::Fixed,
            observability: wire::selfreg::FocusObservability::OnComputer,
            reservation: ReservationMode::None,
            stage_one: "15".into(),
            stage_two: String::new(),
            per_count: String::new(),
            original: None,
            reservation_original: None,
        }
    }
    pub fn edit(
        definition: wire::selfreg::FocusChainDefinition,
        reservation: Option<wire::selfreg::FocusReservationDefinition>,
        new_reservation_id: wire::selfreg::ProtocolObjectId,
    ) -> Self {
        let mut form = Self::new(definition.id.clone(), new_reservation_id);
        form.existing = true;
        form.name = definition.name.clone();
        form.marker = definition.marker.clone();
        form.unit_type = definition.default_unit_type.clone().unwrap_or_default();
        form.observability = definition.observability;
        match definition.task {
            wire::selfreg::FocusTaskSpec::Fixed { duration_ms } => {
                form.task = TaskMode::Fixed;
                form.duration = input(Duration::from_millis(duration_ms.get()));
            }
            wire::selfreg::FocusTaskSpec::Open {} => form.task = TaskMode::Open,
        }
        form.arities = definition
            .hierarchy
            .as_ref()
            .map(|h| {
                h.arities
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_default();
        if let Some(reservation) = reservation {
            form.reservation_original = Some(reservation.clone());
            form.reservation_id = reservation.id;
            form.reservation_existing = true;
            form.reservation = if reservation.stages.len() > 1 {
                ReservationMode::Two
            } else {
                ReservationMode::Single
            };
            form.stage_one = reservation
                .stages
                .first()
                .and_then(|s| s.within_ms)
                .map(|v| input(Duration::from_millis(v.get())))
                .unwrap_or_default();
            form.stage_two = reservation
                .stages
                .get(1)
                .and_then(|s| s.within_ms)
                .map(|v| input(Duration::from_millis(v.get())))
                .unwrap_or_default();
            form.per_count = reservation
                .per_count_ms
                .map(|v| input(Duration::from_millis(v.get())))
                .unwrap_or_default();
        }
        form.original = Some(definition);
        form
    }
    pub fn dirty(&self) -> bool {
        let chain_dirty = self.original.as_ref() != self.definition().ok().as_ref();
        let reservation_dirty = match self.reservation {
            ReservationMode::None => self.reservation_original.is_some(),
            _ => self
                .reservation_definition()
                .map_or(true, |d| Some(&d) != self.reservation_original.as_ref()),
        };
        chain_dirty || reservation_dirty
    }
    pub fn definition(&self) -> Result<wire::selfreg::FocusChainDefinition, Msg> {
        if self.name.trim().is_empty() {
            return Err(Msg::SelfregFormNameError);
        }
        if self.marker.trim().is_empty() {
            return Err(Msg::SelfregFormMarkerError);
        }
        let task = match self.task {
            TaskMode::Fixed => wire::selfreg::FocusTaskSpec::Fixed {
                duration_ms: minutes(&self.duration).ok_or(Msg::SelfregFormDurationError)?,
            },
            TaskMode::Open => wire::selfreg::FocusTaskSpec::Open {},
        };
        let hierarchy = if self.arities.trim().is_empty() {
            None
        } else {
            let arities = self
                .arities
                .split(',')
                .map(|n| {
                    n.trim()
                        .parse::<NonZeroU32>()
                        .map_err(|_| Msg::SelfregFormAritiesError)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut hierarchy = self
                .original
                .as_ref()
                .and_then(|d| d.hierarchy.clone())
                .unwrap_or(wire::selfreg::FocusHierarchy {
                    version: 1,
                    arities: vec![],
                    requirements: vec![],
                });
            hierarchy.arities = arities;
            Some(hierarchy)
        };
        Ok(wire::selfreg::FocusChainDefinition {
            version: self.original.as_ref().map_or(1, |d| d.version),
            id: self.id.clone(),
            name: self.name.trim().into(),
            marker: self.marker.clone(),
            task,
            observability: self.observability,
            default_unit_type: nonempty(&self.unit_type),
            hierarchy,
            monitor: self
                .original
                .as_ref()
                .map(|d| d.monitor.clone())
                .unwrap_or_default(),
        })
    }
    pub fn reservation_definition(&self) -> Result<wire::selfreg::FocusReservationDefinition, Msg> {
        let mut stages = vec![];
        match self.reservation {
            ReservationMode::None => return Err(Msg::SelfregFormReservationNone),
            ReservationMode::Single => stages.push(wire::selfreg::FocusReservationStage {
                signal: wire::selfreg::FocusStageSignal::StartTask,
                within_ms: Some(minutes(&self.stage_one).ok_or(Msg::SelfregFormDurationError)?),
            }),
            ReservationMode::Two => {
                stages.push(wire::selfreg::FocusReservationStage {
                    signal: wire::selfreg::FocusStageSignal::Immediate,
                    within_ms: Some(minutes(&self.stage_one).ok_or(Msg::SelfregFormDurationError)?),
                });
                stages.push(wire::selfreg::FocusReservationStage {
                    signal: wire::selfreg::FocusStageSignal::StartTask,
                    within_ms: if self.stage_two.trim().is_empty() {
                        None
                    } else {
                        Some(minutes(&self.stage_two).ok_or(Msg::SelfregFormDurationError)?)
                    },
                });
            }
        }
        Ok(wire::selfreg::FocusReservationDefinition {
            version: 1,
            id: self.reservation_id.clone(),
            target_chain: self.id.clone(),
            stages,
            per_count_ms: if self.per_count.trim().is_empty() {
                None
            } else {
                Some(minutes(&self.per_count).ok_or(Msg::SelfregFormDurationError)?)
            },
        })
    }
}
pub(crate) fn minutes(value: &str) -> Option<NonZeroU64> {
    let value = value.trim();
    let millis = if let Some((minutes, seconds)) = value.split_once(':') {
        let m = minutes.parse::<u64>().ok()?;
        let (seconds, fraction) = seconds
            .split_once('.')
            .map_or((seconds, None), |(s, f)| (s, Some(f)));
        let s = seconds.parse::<u64>().ok()?;
        if s >= 60 {
            return None;
        }
        let fractional = match fraction {
            Some(value)
                if !value.is_empty()
                    && value.len() <= 3
                    && value.bytes().all(|b| b.is_ascii_digit()) =>
            {
                value
                    .parse::<u64>()
                    .ok()?
                    .checked_mul(10_u64.pow(3 - u32::try_from(value.len()).ok()?))?
            }
            Some(_) => return None,
            None => 0,
        };
        m.checked_mul(60_000)?
            .checked_add(s.checked_mul(1_000)?)?
            .checked_add(fractional)?
    } else {
        value.parse::<u64>().ok()?.checked_mul(60_000)?
    };
    NonZeroU64::new(millis)
}
fn nonempty(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| s.trim().to_owned())
}

impl ChainForm {
    pub(crate) fn validate_complete(&self) -> Result<(), Msg> {
        self.definition()?;
        if self.reservation != ReservationMode::None {
            self.reservation_definition()?;
        }
        Ok(())
    }

    pub(crate) fn save_request(
        &self,
        request_uuid: wire::selfreg::SelfregRequestUuid,
        expected_version: wire::selfreg::SelfregVersion,
    ) -> Result<wire::selfreg::FocusSaveChainRequest, Msg> {
        let chain = self.definition()?;
        let booking = if self.reservation == ReservationMode::None {
            None
        } else {
            Some(self.reservation_definition()?)
        };
        let archive_booking =
            (booking.is_none() && self.reservation_existing).then(|| self.reservation_id.clone());
        Ok(wire::selfreg::FocusSaveChainRequest {
            request_uuid,
            expected_version,
            chain,
            booking,
            archive_booking,
        })
    }
}
