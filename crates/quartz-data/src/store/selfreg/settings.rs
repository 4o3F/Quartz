//! Self-regulation enablement and metadata settings.
use super::{Error, SelfregDb, SelfregTx};
use crate::store::settings::{AccessSettingError, SettingKey, Settings};
use diesel::SqliteConnection;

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
            pending_effects: &mut self.pending_effects,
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
        self.write(|tx| {
            let value = mode == Enablement::Enabled;
            let mut settings = Settings::new(tx.connection);
            let changed = match settings.selfreg_enabled() {
                Ok(before) => before != value,
                Err(AccessSettingError::Json {
                    key: SettingKey::SelfregEnabled,
                    ..
                }) => true,
                Err(source) => return Err(Error::Setting { source }),
            };
            settings
                .put_selfreg_enabled(value)
                .map_err(|source| Error::Setting { source })?;
            if changed {
                tx.effects
                    .bump_metadata(tx.connection)
                    .map_err(|source| Error::Setting {
                        source: AccessSettingError::Version {
                            source: Box::new(source),
                        },
                    })?;
            }
            Ok(())
        })
    }
}

pub(crate) fn enabled(connection: &mut SqliteConnection) -> Result<bool, Error> {
    Settings::new(connection)
        .selfreg_enabled()
        .map_err(|source| Error::Setting { source })
}
