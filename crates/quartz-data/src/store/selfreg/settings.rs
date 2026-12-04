//! Self-regulation enablement and metadata settings.
use super::{Error, SelfregDb, SelfregTx};
use crate::store::settings::Settings;
use diesel::{ExpressionMethods, RunQueryDsl, SqliteConnection};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Enablement {
    Enabled,
    Disabled,
}

impl crate::store::Store {
    /// Borrows self-regulation storage from the writer connection.
    pub fn selfreg(&mut self) -> SelfregDb<'_> {
        SelfregDb {
            access: SelfregTx {
                connection: &mut self.writer,
            },
        }
    }

    pub fn selfreg_enabled(&mut self) -> Result<bool, Error> {
        enabled(&mut self.writer)
    }

    pub fn selfreg_metadata_version(&mut self) -> Result<i64, Error> {
        Settings::new(&mut self.writer)
            .metadata_version()
            .map_err(|source| Error::Setting { source })
    }

    pub fn set_selfreg_enabled(&mut self, mode: Enablement) -> Result<(), Error> {
        use crate::store::{schema::settings, settings::SettingKey};
        self.writer.immediate_transaction(|connection| {
            let value = match mode {
                Enablement::Enabled => "true",
                Enablement::Disabled => "false",
            };
            diesel::insert_into(settings::table)
                .values((
                    settings::key.eq(SettingKey::SelfregEnabled.as_str()),
                    settings::value.eq(value),
                ))
                .on_conflict(settings::key)
                .do_update()
                .set(settings::value.eq(value))
                .execute(connection)?;
            Ok(())
        })
    }
}

pub(crate) fn enabled(connection: &mut SqliteConnection) -> Result<bool, Error> {
    Settings::new(connection)
        .selfreg_enabled()
        .map_err(|source| Error::Setting { source })
}
