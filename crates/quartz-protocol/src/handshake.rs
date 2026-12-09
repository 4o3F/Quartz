//! Version negotiation and role-specific handshake bodies (04 §4).

#[cfg(test)]
use quartz_schema::{CoreVersion, HelloResponse, InstanceId, NegotiateProtoError, Uuid};
use serde::{Deserialize, Serialize};
use snafu::Snafu;

/// Current IPC protocol version, independent of the database schema version (04 §4).
pub const PROTOCOL_VERSION: ProtoVersion = ProtoVersion(1);

use quartz_schema::{ClientVersion, ProtoRange, ProtoVersion, UiHello};

/// A declared role and its required role-specific payload, serialized beside `role`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum HelloRole {
    /// UI clients must declare their current lifecycle state.
    Ui {
        /// Payload carried in the `ui` object.
        ui: UiHello,
    },
    /// Command-line clients have no role-specific payload.
    Cli,
    External,
    /// MCP clients have no role-specific payload.
    Mcp,
    /// Browser host clients must declare their browser family and profile identity.
    Browser {
        /// Payload carried in the `browser` object.
        browser: quartz_schema::browser::BrowserHello,
    },
}

impl HelloRole {
    /// Returns the permission role declared by this handshake.
    #[must_use]
    pub const fn role(&self) -> crate::Role {
        match self {
            Self::Ui { .. } => crate::Role::Ui,
            Self::Cli => crate::Role::Cli,
            Self::External => crate::Role::External,
            Self::Mcp => crate::Role::Mcp,
            Self::Browser { .. } => crate::Role::Browser,
        }
    }
}

/// First core request body, with role data at the same level as protocol and version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "HelloWire")]
pub struct Hello {
    /// Client's supported core protocol range.
    pub proto: ProtoRange,
    /// Version of the connecting program.
    pub client_version: ClientVersion,
    /// Declared role and its associated payload.
    #[serde(flatten)]
    pub role: HelloRole,
}

#[derive(Debug, Default)]
enum HelloJsonField {
    #[default]
    Missing,
    Present(serde_json::Value),
}

impl<'de> serde::Deserialize<'de> for HelloJsonField {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        serde_json::Value::deserialize(deserializer).map(Self::Present)
    }
}

#[derive(Deserialize)]
struct HelloWire {
    proto: ProtoRange,
    client_version: ClientVersion,
    role: crate::Role,
    #[serde(default)]
    ui: Option<UiHello>,
    #[serde(default)]
    browser: HelloJsonField,
}

/// A `hello` body does not match its declared role's required fields.
#[derive(Debug, Snafu)]
pub enum ParseHelloError {
    /// `role: "ui"` requires the `ui` payload.
    #[snafu(display("ui role requires ui hello payload"))]
    MissingUiPayload,
    /// `role: "browser"` requires the `browser` payload.
    #[snafu(display("browser role requires browser hello payload"))]
    MissingBrowserPayload,
    /// `browser` payload is only valid for `role: "browser"`.
    #[snafu(display("browser hello payload is only valid for browser role"))]
    UnexpectedBrowserPayload,
    /// `browser` payload failed schema validation.
    #[snafu(display("invalid browser hello payload: {source}"))]
    InvalidBrowserPayload {
        /// Original JSON schema failure.
        source: serde_json::Error,
    },
}

impl TryFrom<HelloWire> for Hello {
    type Error = ParseHelloError;

    fn try_from(value: HelloWire) -> Result<Self, Self::Error> {
        let role = match value.role {
            crate::Role::Ui => {
                if matches!(value.browser, HelloJsonField::Present(_)) {
                    return Err(ParseHelloError::UnexpectedBrowserPayload);
                }
                let ui = value.ui.ok_or(ParseHelloError::MissingUiPayload)?;
                HelloRole::Ui { ui }
            }
            crate::Role::Cli | crate::Role::External | crate::Role::Mcp => {
                if matches!(value.browser, HelloJsonField::Present(_)) {
                    return Err(ParseHelloError::UnexpectedBrowserPayload);
                }
                if value.role == crate::Role::External {
                    HelloRole::External
                } else if value.role == crate::Role::Mcp {
                    HelloRole::Mcp
                } else {
                    HelloRole::Cli
                }
            }
            crate::Role::Browser => {
                let HelloJsonField::Present(raw) = value.browser else {
                    return Err(ParseHelloError::MissingBrowserPayload);
                };
                let browser = serde_json::from_value(raw)
                    .map_err(|source| ParseHelloError::InvalidBrowserPayload { source })?;
                HelloRole::Browser { browser }
            }
        };
        Ok(Self {
            proto: value.proto,
            client_version: value.client_version,
            role,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_hello_round_trips_without_role_payload() {
        let wire = serde_json::json!({
            "proto": {"min": 1, "max": 1},
            "client_version": "0.1.0",
            "role": "mcp"
        });
        let hello: Hello = serde_json::from_value(wire.clone()).expect("MCP hello");
        assert_eq!(hello.role, HelloRole::Mcp);
        assert_eq!(hello.role.role(), crate::Role::Mcp);
        assert_eq!(
            serde_json::to_value(&hello).expect("encode MCP hello"),
            wire
        );
        assert_eq!(
            serde_json::to_value(crate::Role::Mcp).expect("encode MCP role"),
            serde_json::json!("mcp")
        );
        for browser in [serde_json::Value::Null, serde_json::json!({})] {
            let mut invalid = wire.clone();
            invalid["browser"] = browser;
            assert!(serde_json::from_value::<Hello>(invalid).is_err());
        }
    }

    #[test]
    fn doc_ui_and_core_hello_examples_parse() {
        let hello: Hello = serde_json::from_value(serde_json::json!({
            "proto":{"min":1,"max":1}, "role":"ui", "client_version":"0.1.0",
            "ui":{"state":"prewarming", "future":true}, "future":true
        }))
        .expect("04 UI hello");
        assert_eq!(hello.role.role(), crate::Role::Ui);
        assert_eq!(hello.proto.min(), PROTOCOL_VERSION);
        assert_eq!(
            serde_json::to_value(&hello).expect("serialize")["ui"]["state"],
            "prewarming"
        );
        let response: HelloResponse = serde_json::from_value(serde_json::json!({
            "proto":1,"core_version":"0.1.0","instance_id":"8c1e...","future":true
        }))
        .expect("04 response");
        assert_eq!(response.proto, PROTOCOL_VERSION);
        assert_eq!(response.core_version, CoreVersion("0.1.0".into()));
        assert_eq!(response.instance_id, InstanceId("8c1e...".into()));
        assert!(
            serde_json::from_str::<Hello>(
                r#"{"proto":{"min":1,"max":1},"client_version":"1","role":"ui"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn browser_hello_is_required_for_browser_role_and_rejected_for_other_roles() {
        let profile_id = "a286737e-3855-43cb-98ee-c366344372d0";
        for (wire_browser, expected) in [
            ("chrome", quartz_schema::browser::BrowserKind::Chrome),
            ("edge", quartz_schema::browser::BrowserKind::Edge),
            ("firefox", quartz_schema::browser::BrowserKind::Firefox),
        ] {
            let wire = serde_json::json!({
                "proto": {"min": 1, "max": 1},
                "client_version": "0.1.0",
                "role": "browser",
                "browser": {
                    "browser": wire_browser,
                    "profile_instance_id": profile_id
                }
            });
            let hello: Hello = serde_json::from_value(wire.clone()).expect("valid browser hello");
            assert_eq!(hello.role.role(), crate::Role::Browser);
            assert_eq!(
                hello.role,
                HelloRole::Browser {
                    browser: quartz_schema::browser::BrowserHello {
                        browser: expected,
                        profile_instance_id: profile_id.parse().expect("uuid"),
                    }
                }
            );
            assert_eq!(serde_json::to_value(&hello).expect("encode hello"), wire);
        }

        for invalid in [
            serde_json::json!({
                "proto": {"min": 1, "max": 1},
                "client_version": "0.1.0",
                "role": "browser"
            }),
            serde_json::json!({
                "proto": {"min": 1, "max": 1},
                "client_version": "0.1.0",
                "role": "browser",
                "browser": null
            }),
            serde_json::json!({
                "proto": {"min": 1, "max": 1},
                "client_version": "0.1.0",
                "role": "browser",
                "browser": {"browser": "safari", "profile_instance_id": profile_id}
            }),
            serde_json::json!({
                "proto": {"min": 1, "max": 1},
                "client_version": "0.1.0",
                "role": "browser",
                "browser": {"browser": "chrome", "profile_instance_id": "not-a-uuid"}
            }),
            serde_json::json!({
                "proto": {"min": 1, "max": 1},
                "client_version": "0.1.0",
                "role": "cli",
                "browser": {"browser": "chrome", "profile_instance_id": profile_id}
            }),
            serde_json::json!({
                "proto": {"min": 1, "max": 1},
                "client_version": "0.1.0",
                "role": "cli",
                "browser": null
            }),
            serde_json::json!({
                "proto": {"min": 1, "max": 1},
                "client_version": "0.1.0",
                "role": "ui",
                "ui": {"state": "visible"},
                "browser": {"browser": "chrome", "profile_instance_id": profile_id}
            }),
            serde_json::json!({
                "proto": {"min": 1, "max": 1},
                "client_version": "0.1.0",
                "role": "ui",
                "ui": {"state": "visible"},
                "browser": null
            }),
        ] {
            assert!(
                serde_json::from_value::<Hello>(invalid.clone()).is_err(),
                "invalid hello must fail: {invalid}"
            );
        }
    }

    #[test]
    fn uuid_shape_is_validated_and_case_normalized() {
        for bad in [
            "",
            "8c1e...",
            "a286737e385543cb98eec366344372d0",
            "a286737e_3855-43cb-98ee-c366344372d0",
            "g286737e-3855-43cb-98ee-c366344372d0",
            "a286737e-3855-43cb-98ee-c366344372d00",
        ] {
            assert!(bad.parse::<Uuid>().is_err(), "{bad}");
            assert!(
                serde_json::from_value::<Uuid>(serde_json::json!(bad)).is_err(),
                "{bad}"
            );
        }
        let uuid: Uuid = "A286737E-3855-43CB-98EE-C366344372D0"
            .parse()
            .expect("canonical UUID");
        assert_eq!(uuid.to_string(), "a286737e-3855-43cb-98ee-c366344372d0");
        assert_eq!(
            serde_json::from_value::<Uuid>(serde_json::to_value(&uuid).expect("serialize"))
                .expect("deserialize"),
            uuid
        );
    }

    #[test]
    fn ranges_validate_and_negotiate_highest_common_version() {
        let core = ProtoRange::new(ProtoVersion(2), ProtoVersion(5)).expect("core range");
        let client = ProtoRange::new(ProtoVersion(3), ProtoVersion(6)).expect("client range");
        assert_eq!(core.negotiate(client), Ok(ProtoVersion(5)));
        assert_eq!(client.negotiate(core), Ok(ProtoVersion(5)));
        let touching = ProtoRange::new(ProtoVersion(5), ProtoVersion(7)).expect("touching range");
        assert_eq!(core.negotiate(touching), Ok(ProtoVersion(5)));
        let disjoint = ProtoRange::new(ProtoVersion(6), ProtoVersion(7)).expect("disjoint range");
        assert_eq!(
            core.negotiate(disjoint),
            Err(NegotiateProtoError {
                supported: core,
                client: disjoint
            })
        );
        assert_eq!(
            disjoint.negotiate(core),
            Err(NegotiateProtoError {
                supported: disjoint,
                client: core
            })
        );
        assert!(ProtoRange::new(ProtoVersion(2), ProtoVersion(1)).is_err());
        assert!(serde_json::from_str::<ProtoRange>(r#"{"min":2,"max":1}"#).is_err());
        assert!(serde_json::from_str::<ProtoRange>(r#"{"min":1,"max":1,"future":true}"#).is_ok());
    }
}
