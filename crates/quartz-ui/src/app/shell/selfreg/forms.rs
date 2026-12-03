use crate::format::Msg;
use crate::model::selfreg::chains::ChainForm;
use quartz_protocol as wire;
use std::num::NonZeroU32;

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
