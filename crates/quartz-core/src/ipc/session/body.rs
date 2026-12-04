//! Body fields whose presence determines admission before value validation.

use crate::core::app::selfreg::toast::Activation;
use quartz_protocol::{ErrorKind, ProtocolError, Role};
use quartz_schema::settings::SettingsSetRequest;
use serde::{Deserialize, Deserializer, de::DeserializeOwned};

/// Keeps an invalid present field distinct from an omitted field.
#[derive(Default)]
enum Field<T> {
    #[default]
    Missing,
    Value(T),
    Invalid,
}
impl<'de, T: DeserializeOwned> Deserialize<'de> for Field<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(match serde_json::from_value(value) {
            Ok(value) => Self::Value(value),
            Err(_) => Self::Invalid,
        })
    }
}
impl<T> Field<T> {
    fn present(&self) -> bool {
        !matches!(self, Self::Missing)
    }
    fn value(self) -> Result<Option<T>, ProtocolError> {
        match self {
            Self::Missing => Ok(None),
            Self::Value(value) => Ok(Some(value)),
            Self::Invalid => Err(ProtocolError::new(ErrorKind::BadRequest)),
        }
    }
}

#[derive(Deserialize)]
#[serde(transparent)]
pub(super) struct SettingsBody(serde_json::Value);
impl SettingsBody {
    pub(super) fn request(self, role: Role) -> Result<SettingsSetRequest, ProtocolError> {
        let mut selfreg_present = false;
        let request = SettingsSetRequest::deserialize(SettingsDeserializer {
            body: self.0,
            selfreg_present: &mut selfreg_present,
        });
        let selfreg_present = match &request {
            Ok(request) => request.selfreg.is_some(),
            Err(_) => selfreg_present,
        };
        if role != Role::Ui && selfreg_present {
            return Err(ProtocolError::new(ErrorKind::Forbidden));
        }
        request.map_err(|_| ProtocolError::new(ErrorKind::BadRequest))
    }
}

/// Records field presence for authorization when typed value decoding fails.
/// The schema supplies the field order and accepted positional length.
struct SettingsDeserializer<'presence> {
    body: serde_json::Value,
    selfreg_present: &'presence mut bool,
}
impl<'de> Deserializer<'de> for SettingsDeserializer<'_> {
    type Error = serde_json::Error;

    fn deserialize_struct<V: serde::de::Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        let selfreg_present = match &self.body {
            serde_json::Value::Object(fields) => fields.contains_key("selfreg"),
            serde_json::Value::Array(values) if values.len() <= fields.len() => fields
                .iter()
                .zip(values)
                .any(|(field, _)| *field == "selfreg"),
            _ => return Err(serde::de::Error::custom("invalid settings body shape")),
        };
        *self.selfreg_present = selfreg_present;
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

#[derive(Default, Deserialize)]
pub(super) struct UiOpenFields {
    #[serde(default)]
    toast: Field<String>,
    #[serde(flatten)]
    extra: std::collections::BTreeMap<String, serde::de::IgnoredAny>,
}
#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum UiOpenBody {
    Fields(UiOpenFields),
    Empty(quartz_schema::status::UiOpenRequest),
}
impl UiOpenBody {
    pub(super) fn command(self) -> Result<Option<Activation>, ProtocolError> {
        match self {
            Self::Fields(fields) => fields.command(),
            Self::Empty(_) => Ok(None),
        }
    }
}
impl UiOpenFields {
    fn command(self) -> Result<Option<Activation>, ProtocolError> {
        if self.toast.present() && !self.extra.is_empty() {
            return Err(ProtocolError::new(ErrorKind::BadRequest));
        }
        self.toast
            .value()?
            .map(|toast| {
                toast
                    .parse()
                    .map_err(|_| ProtocolError::new(ErrorKind::BadRequest))
            })
            .transpose()
    }
}
