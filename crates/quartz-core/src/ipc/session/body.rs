//! Body fields whose presence determines admission before value validation.

use crate::core::app::selfreg::toast::Activation;
use quartz_protocol::{ErrorKind, ProtocolError, Role, settings::*};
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

#[derive(Default, Deserialize)]
#[serde(default)]
struct SettingsFields {
    selfreg: Field<SelfregUpdate>,
    autostart: Field<AutostartEnabled>,
    title_retention: Field<TitleRetention>,
    resident: Field<ResidentUpdate>,
    prewarm: Field<PrewarmUpdate>,
    language: Field<UiLanguageSetting>,
    hour_cycle: Field<HourCycleSetting>,
    first_day_of_week: Field<FirstDayOfWeekSetting>,
}
pub(super) struct SettingsBody {
    fields: SettingsFields,
    named: bool,
}
impl<'de> Deserialize<'de> for SettingsBody {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = SettingsBody;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a settings request")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Self::Value, A::Error> {
                SettingsFields::deserialize(serde::de::value::MapAccessDeserializer::new(map)).map(
                    |fields| SettingsBody {
                        fields,
                        named: true,
                    },
                )
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                seq: A,
            ) -> Result<Self::Value, A::Error> {
                SettingsFields::deserialize(serde::de::value::SeqAccessDeserializer::new(seq)).map(
                    |fields| SettingsBody {
                        fields,
                        named: false,
                    },
                )
            }
        }
        deserializer.deserialize_struct(
            "SettingsSetRequest",
            &[
                "selfreg",
                "autostart",
                "title_retention",
                "resident",
                "prewarm",
                "language",
                "hour_cycle",
                "first_day_of_week",
            ],
            Visitor,
        )
    }
}
impl SettingsBody {
    pub(super) fn request(self, role: Role) -> Result<SettingsSetRequest, ProtocolError> {
        let Self { fields, named } = self;
        if role != Role::Ui && named && fields.selfreg.present() {
            return Err(ProtocolError::new(ErrorKind::Forbidden));
        }
        Ok(SettingsSetRequest {
            selfreg: fields.selfreg.value()?,
            autostart: fields.autostart.value()?,
            title_retention: fields.title_retention.value()?,
            resident: fields.resident.value()?,
            prewarm: fields.prewarm.value()?,
            language: fields.language.value()?,
            hour_cycle: fields.hour_cycle.value()?,
            first_day_of_week: fields.first_day_of_week.value()?,
        })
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
    Empty(quartz_protocol::status::UiOpenRequest),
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
