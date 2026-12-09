//! Role authorization from the operation metadata in 04 §5.

use serde::{Deserialize, Serialize};
use snafu::Snafu;

use crate::Op;

/// Connection role declared by a validated hello handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Interactive UI and its privileged management operations.
    Ui,
    /// Command-line reads and explicitly permitted focus actions.
    Cli,
    /// Native Messaging host forwarding browser extension state.
    Browser,
    External,
    /// MCP clients with explicitly permitted reads and rule validation.
    Mcp,
}

impl Role {
    /// Checks the role's request permission without performing I/O.
    ///
    /// Unknown operations must be answered with `unknown_op` before authorization.
    ///
    /// # Errors
    /// Returns the role and operation when access is not granted by 04 §5.
    pub fn authorize(self, op: Op) -> Result<(), AuthorizeOpError> {
        let allowed = op.roles().contains(&self);
        if allowed {
            Ok(())
        } else {
            Err(AuthorizeOpError { role: self, op })
        }
    }
}
/// A request is outside the declared role's permitted operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("role {role:?} cannot request {op:?}"))]
pub struct AuthorizeOpError {
    /// Role that attempted the operation.
    pub role: Role,
    /// Denied operation.
    pub op: Op,
}

impl Role {
    /// Checks subscription and unsubscription permission for a validated topic.
    ///
    /// # Errors
    /// Returns the role and topic when the role cannot manage subscriptions.
    pub fn authorize_topic(
        self,
        topic: &quartz_schema::topic::Topic,
    ) -> Result<(), AuthorizeTopicError> {
        if self == Self::Ui {
            Ok(())
        } else {
            Err(AuthorizeTopicError {
                role: self,
                topic: topic.clone(),
            })
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Snafu)]
#[snafu(display("role {role:?} cannot subscribe to {topic}"))]
pub struct AuthorizeTopicError {
    pub role: Role,
    pub topic: quartz_schema::topic::Topic,
}

#[cfg(test)]
mod tests {
    use super::*;
    use strum::VariantArray;

    #[test]
    fn every_role_and_operation_matches_the_permission_fixture() {
        // Columns: UI, CLI, browser, external, MCP.
        let expected: Vec<(String, [bool; 5])> =
            serde_json::from_str(include_str!("../tests/fixtures/operation-permissions.json"))
                .expect("permission fixture");
        assert_eq!(expected.len(), Op::VARIANTS.len());
        for (&op, (name, grants)) in Op::VARIANTS.iter().zip(expected) {
            let wire_name = if op == Op::Unknown {
                "<unknown>".to_owned()
            } else {
                serde_json::from_value::<String>(serde_json::to_value(op).expect("operation"))
                    .expect("name")
            };
            assert_eq!(wire_name, name);
            for (role, allowed) in [
                Role::Ui,
                Role::Cli,
                Role::Browser,
                Role::External,
                Role::Mcp,
            ]
            .into_iter()
            .zip(grants)
            {
                assert_eq!(role.authorize(op).is_ok(), allowed, "{role:?} {name}");
            }
        }
    }

    #[test]
    fn only_ui_may_subscribe_to_any_topic() {
        use quartz_schema::topic::Topic;
        for topic in [
            Topic::State,
            Topic::Selfreg,
            Topic::Control,
            Topic::Day("2026-12-03".parse().expect("date")),
        ] {
            for role in [
                Role::Ui,
                Role::Cli,
                Role::Browser,
                Role::External,
                Role::Mcp,
            ] {
                assert_eq!(
                    role.authorize_topic(&topic).is_ok(),
                    role == Role::Ui,
                    "{role:?} {topic}"
                );
            }
        }
    }
}
