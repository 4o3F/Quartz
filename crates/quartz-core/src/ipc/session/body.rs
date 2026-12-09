//! Body fields whose presence determines admission before value validation.

use crate::core::app::selfreg::toast::Activation;
use quartz_protocol::{ErrorKind, ProtocolError, Role};
use quartz_schema::{settings::SettingsSetRequest, status::UiOpenRequest};
use serde::{Deserialize, Deserializer};

#[derive(Deserialize)]
#[serde(transparent)]
pub(super) struct SettingsBody(serde_json::Value);
impl SettingsBody {
    pub(super) fn request(self, role: Role) -> Result<SettingsSetRequest, ProtocolError> {
        let mut restricted_present = false;
        let request = SettingsSetRequest::deserialize(SettingsDeserializer {
            body: self.0,
            restricted_present: &mut restricted_present,
        });
        if role != Role::Ui && restricted_present {
            return Err(ProtocolError::new(ErrorKind::Forbidden));
        }
        request.map_err(|_| ProtocolError::new(ErrorKind::BadRequest))
    }
}

/// Records field presence for authorization when typed value decoding fails.
/// The schema supplies the field order and accepted positional length.
struct SettingsDeserializer<'presence> {
    body: serde_json::Value,
    restricted_present: &'presence mut bool,
}
impl<'de> Deserializer<'de> for SettingsDeserializer<'_> {
    type Error = serde_json::Error;

    fn deserialize_struct<V: serde::de::Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        let restricted_present = match &self.body {
            serde_json::Value::Object(fields) => {
                fields.contains_key("selfreg") || fields.contains_key("mcp")
            }
            serde_json::Value::Array(values) if values.len() <= fields.len() => fields
                .iter()
                .zip(values)
                .any(|(field, _)| matches!(*field, "selfreg" | "mcp")),
            _ => return Err(serde::de::Error::custom("invalid settings body shape")),
        };
        *self.restricted_present = restricted_present;
        self.body.deserialize_struct(name, fields, visitor)
    }
    fn deserialize_any<V: serde::de::Visitor<'de>>(
        self,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.body.deserialize_any(visitor)
    }
    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf option
        unit unit_struct newtype_struct seq tuple tuple_struct map enum identifier ignored_any
    }
}

#[derive(Deserialize)]
#[serde(transparent)]
pub(super) struct UiOpenBody(UiOpenRequest);
impl UiOpenBody {
    pub(super) fn command(self) -> Result<Option<Activation>, ProtocolError> {
        self.0
            .toast
            .map(|toast| {
                toast
                    .parse()
                    .map_err(|_| ProtocolError::new(ErrorKind::BadRequest))
            })
            .transpose()
    }
}
