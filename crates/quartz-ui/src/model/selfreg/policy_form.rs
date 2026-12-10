//! Policy form values and protocol definitions.

use crate::format::Msg;
use quartz_schema as wire;
use std::num::NonZeroU32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Evaluation {
    Manual,
    Automatic,
    Suggestion,
}
#[derive(Debug)]
pub(crate) struct PolicyForm {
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
        // The core rejects a blank description; catch it here so the field can say why.
        if self.description.trim().is_empty() {
            return Err(Msg::SelfregFormDescriptionError);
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
