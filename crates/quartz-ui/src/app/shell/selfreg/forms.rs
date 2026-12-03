use crate::model::selfreg::chains::ChainForm;
use crate::model::selfreg::policies::PolicyForm;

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
#[derive(Debug)]
pub(in crate::app::shell) enum Form {
    Chain(Box<ChainForm>),
    Policy(PolicyForm),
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
