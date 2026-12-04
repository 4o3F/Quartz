//! Body fields whose presence determines admission before value validation.

use crate::core::app::selfreg::toast::Activation;
use quartz_protocol::{ErrorKind, ProtocolError, Role};
use quartz_schema::settings::*;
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
#[derive(Deserialize)]
#[serde(transparent)]
pub(super) struct SettingsBody {
    fields: SettingsFields,
}
impl SettingsBody {
    pub(super) fn request(self, role: Role) -> Result<SettingsSetRequest, ProtocolError> {
        let Self { fields } = self;
        if role != Role::Ui && fields.selfreg.present() {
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
