use crate::format::Msg;
use quartz_protocol as wire;
use std::num::{NonZeroU32, NonZeroU64};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::app::shell) enum Field {
    Name,
    Marker,
    Duration,
    UnitType,
    Arities,
    StageOne,
    StageTwo,
    PerCount,
    Description,
    RuleName,
    RuleVersion,
    StrengthDescription,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::shell) enum TaskMode {
    Fixed,
    Open,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::shell) enum ReservationMode {
    None,
    Single,
    Two,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::shell) enum Evaluation {
    Manual,
    Automatic,
    Suggestion,
}
#[derive(Debug)]
pub(in crate::app::shell) enum Form {
    Chain(Box<ChainForm>),
    Policy(PolicyForm),
}
#[derive(Debug)]
pub(in crate::app::shell) struct ChainForm {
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
                form.duration = duration_text(duration_ms.get());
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
                .map(|v| duration_text(v.get()))
                .unwrap_or_default();
            form.stage_two = reservation
                .stages
                .get(1)
                .and_then(|s| s.within_ms)
                .map(|v| duration_text(v.get()))
                .unwrap_or_default();
            form.per_count = reservation
                .per_count_ms
                .map(|v| duration_text(v.get()))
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
#[derive(Debug)]
pub(in crate::app::shell) struct PolicyForm {
    pub id: wire::selfreg::ProtocolObjectId,
    pub existing: bool,
    pub name: String,
    pub description: String,
    pub strengthenable: bool,
    pub strength_description: String,
    pub kind: wire::selfreg::PolicyKind,
    pub evaluation: Evaluation,
    pub rule_name: String,
    pub rule_version: String,
    pub version: u32,
}
impl PolicyForm {
    pub fn new(id: wire::selfreg::ProtocolObjectId) -> Self {
        Self {
            id,
            existing: false,
            name: String::new(),
            description: String::new(),
            strengthenable: false,
            strength_description: String::new(),
            kind: wire::selfreg::PolicyKind::Passive,
            evaluation: Evaluation::Manual,
            rule_name: String::new(),
            rule_version: "1".into(),
            version: 1,
        }
    }
    pub fn edit(d: wire::selfreg::PolicyDefinition) -> Self {
        let mut form = Self::new(d.id);
        form.existing = true;
        form.name = d.name;
        form.description = d.description;
        form.strengthenable = d.strengthenable.is_some();
        form.strength_description = d.strengthenable.unwrap_or_default();
        form.kind = d.kind;
        form.version = d.version;
        match d.evaluation {
            wire::selfreg::PolicyEvaluationMode::Manual {} => {}
            wire::selfreg::PolicyEvaluationMode::Automatic { check } => {
                form.evaluation = Evaluation::Automatic;
                form.rule_name = check.full_name;
                form.rule_version = check.version.to_string();
            }
            wire::selfreg::PolicyEvaluationMode::AutomaticSuggestion { check } => {
                form.evaluation = Evaluation::Suggestion;
                form.rule_name = check.full_name;
                form.rule_version = check.version.to_string();
            }
        }
        form
    }
    pub fn definition(&self) -> Result<wire::selfreg::PolicyDefinition, Msg> {
        if self.name.trim().is_empty() {
            return Err(Msg::SelfregFormNameError);
        }
        let evaluation = if self.evaluation == Evaluation::Manual {
            wire::selfreg::PolicyEvaluationMode::Manual {}
        } else {
            let (set, rule) = self
                .rule_name
                .trim()
                .rsplit_once('/')
                .ok_or(Msg::SelfregFormRuleError)?;
            if !set.contains('.')
                || rule.is_empty()
                || self.rule_name.chars().any(char::is_whitespace)
            {
                return Err(Msg::SelfregFormRuleError);
            }
            let check = wire::selfreg::SelfregRuleReference {
                full_name: self.rule_name.trim().into(),
                version: self
                    .rule_version
                    .parse::<NonZeroU32>()
                    .map_err(|_| Msg::SelfregFormRuleError)?,
            };
            match self.evaluation {
                Evaluation::Automatic => wire::selfreg::PolicyEvaluationMode::Automatic { check },
                Evaluation::Suggestion => {
                    wire::selfreg::PolicyEvaluationMode::AutomaticSuggestion { check }
                }
                Evaluation::Manual => return Err(Msg::SelfregFormRuleError),
            }
        };
        if self.strengthenable
            && (self.strength_description.trim().is_empty()
                || self.strength_description.chars().count() > 200)
        {
            return Err(Msg::PolicyStrengthenDescriptionRequired);
        }
        Ok(wire::selfreg::PolicyDefinition {
            version: self.version,
            id: self.id.clone(),
            name: self.name.trim().into(),
            description: self.description.clone(),
            kind: self.kind,
            strengthenable: self
                .strengthenable
                .then(|| self.strength_description.trim().to_owned()),
            evaluation,
        })
    }
}
impl Form {
    pub fn field(&self, field: Field) -> &str {
        match self {
            Self::Chain(f) => match field {
                Field::Name => &f.name,
                Field::Marker => &f.marker,
                Field::Duration => &f.duration,
                Field::UnitType => &f.unit_type,
                Field::Arities => &f.arities,
                Field::StageOne => &f.stage_one,
                Field::StageTwo => &f.stage_two,
                Field::PerCount => &f.per_count,
                _ => "",
            },
            Self::Policy(f) => match field {
                Field::Name => &f.name,
                Field::Description => &f.description,
                Field::StrengthDescription => &f.strength_description,
                Field::RuleName => &f.rule_name,
                Field::RuleVersion => &f.rule_version,
                _ => "",
            },
        }
    }
    pub fn set_field(&mut self, field: Field, value: String) {
        match self {
            Self::Chain(f) => match field {
                Field::Name => f.name = value,
                Field::Marker => f.marker = value,
                Field::Duration => f.duration = value,
                Field::UnitType => f.unit_type = value,
                Field::Arities => f.arities = value,
                Field::StageOne => f.stage_one = value,
                Field::StageTwo => f.stage_two = value,
                Field::PerCount => f.per_count = value,
                _ => {}
            },
            Self::Policy(f) => match field {
                Field::Name => f.name = value,
                Field::Description => f.description = value,
                Field::StrengthDescription => f.strength_description = value,
                Field::RuleName => f.rule_name = value,
                Field::RuleVersion => f.rule_version = value,
                _ => {}
            },
        }
    }
}
pub(in crate::app::shell) fn minutes(value: &str) -> Option<NonZeroU64> {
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
fn duration_text(ms: u64) -> String {
    if ms.is_multiple_of(60_000) {
        (ms / 60_000).to_string()
    } else {
        if ms.is_multiple_of(1_000) {
            format!("{}:{:02}", ms / 60_000, (ms % 60_000) / 1_000)
        } else {
            format!(
                "{}:{:02}.{:03}",
                ms / 60_000,
                (ms % 60_000) / 1_000,
                ms % 1_000
            )
        }
    }
}
fn nonempty(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| s.trim().to_owned())
}
