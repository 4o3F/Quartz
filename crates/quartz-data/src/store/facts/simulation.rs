//! Simulation creation, benchmark copies, and synthetic classification workloads.

use super::super::{
    BackupSnafu, ConfigureSnafu, ConnectSnafu, InvalidPathSnafu, LoadMigrationsSnafu,
    OpenStoreError, ReadOnlyStore, Store,
    migrations::{ApplyMigrationError, Migrations},
    raw::ConnectionSql,
    schema::applications,
    versions::{BumpVersionError, TxEffects},
};
use diesel::{Connection, ExpressionMethods, QueryDsl, RunQueryDsl};

#[derive(Debug, snafu::Snafu)]
pub enum PrepareClassificationWorkloadError {
    #[snafu(display("could not update simulation applications: {source}"))]
    Database { source: diesel::result::Error },
    #[snafu(display("simulation application {exe_name} is missing"))]
    MissingApplication { exe_name: String },
    #[snafu(display("could not update simulation metadata version: {source}"))]
    Version { source: BumpVersionError },
}
impl From<diesel::result::Error> for PrepareClassificationWorkloadError {
    fn from(source: diesel::result::Error) -> Self {
        Self::Database { source }
    }
}

impl Store {
    /// Closes the reader first so the final WAL writer can checkpoint the simulation file.
    pub fn finish_simulation(self) {
        let Self { writer, reader, .. } = self;
        drop(reader);
        drop(writer);
    }

    /// Replaces the synthetic executable names with representative builtin matches.
    pub fn use_classification_workload(
        &mut self,
    ) -> Result<(), PrepareClassificationWorkloadError> {
        self.write(|tx| {
            for mapping in ClassificationApplication::ALL {
                let path = format!(r"c:\simulation\{}.exe", mapping.original);
                let replacement = format!(r"c:\simulation\{}.exe", mapping.replacement);
                let changed = diesel::update(
                    applications::table
                        .filter(applications::identity_key.eq(format!("exe:{path}"))),
                )
                .set((
                    applications::identity_key.eq(format!("exe:{replacement}")),
                    applications::exe_path.eq(&replacement),
                    applications::exe_name.eq(format!("{}.exe", mapping.replacement)),
                ))
                .execute(tx.connection)?;
                if changed != 1 {
                    return Err(PrepareClassificationWorkloadError::MissingApplication {
                        exe_name: format!("{}.exe", mapping.original),
                    });
                }
            }
            tx.effects
                .bump_metadata(tx.connection)
                .map_err(|source| PrepareClassificationWorkloadError::Version { source })?;
            Ok(())
        })
    }

    /// Migrates a caller-reserved, empty simulation file without production backups or locks.
    pub fn create_simulation(path: &std::path::Path) -> Result<Self, OpenStoreError> {
        use diesel_migrations::MigrationHarness;
        use snafu::{OptionExt, ResultExt};
        let mut writer =
            diesel::SqliteConnection::establish(path.to_str().context(InvalidPathSnafu)?)
                .context(ConnectSnafu)?;
        ConnectionSql::new(&mut writer)
            .configure_writer()
            .context(ConfigureSnafu)?;
        ApplyMigrationError::from_result(writer.run_pending_migrations(Migrations))
            .context(LoadMigrationsSnafu)?;
        let directory =
            crate::data_directory::DataDirectory::new(path.parent().context(InvalidPathSnafu)?);
        Ok(Self {
            path: path.to_path_buf(),
            directory,
            writer,
            reader: Some(ReadOnlyStore::connect_query(path)?),
            write_wait_limit: std::time::Duration::MAX,
            pending_effects: TxEffects::default(),
        })
    }
}

struct ClassificationApplication {
    original: &'static str,
    replacement: &'static str,
}
impl ClassificationApplication {
    const ALL: [Self; 4] = [
        Self {
            original: "editor",
            replacement: "code",
        },
        Self {
            original: "browser",
            replacement: "msedge",
        },
        Self {
            original: "terminal",
            replacement: "windowsterminal",
        },
        Self {
            original: "player",
            replacement: "vlc",
        },
    ];
}
impl ReadOnlyStore {
    /// Copies a snapshot for isolated benchmark preparation, including committed WAL data.
    pub fn copy_simulation(&mut self, path: &std::path::Path) -> Result<(), OpenStoreError> {
        use snafu::{OptionExt, ResultExt};
        let name = path.to_str().context(InvalidPathSnafu)?;
        ConnectionSql::new(&mut self.connection)
            .stage_backup(name)
            .context(BackupSnafu { path })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn simulation_web_rows(
        &mut self,
    ) -> Result<Vec<crate::store::query::WebInterval>, super::ReadFactsError> {
        use crate::store::{
            enums::IntervalKind,
            rows::{IntervalsRow, WebIntervalsRow},
            schema::{domains, intervals, web_intervals},
        };
        use diesel::{NullableExpressionMethods, SelectableHelper};
        use std::collections::{BTreeMap, BTreeSet};
        let invalid = || super::ReadFactsError::Inconsistent {
            detail: "invalid simulated web linkage, boundary, overlap, or foreign key".into(),
        };
        if !ConnectionSql::new(&mut self.connection).is_healthy()? {
            return Err(invalid());
        }
        let browser_ids: BTreeSet<_> = applications::table
            .filter(applications::exe_name.eq_any(["browser.exe", "msedge.exe"]))
            .select(applications::id.assume_not_null())
            .load::<i64>(&mut self.connection)?
            .into_iter()
            .collect();
        let foregrounds: BTreeMap<_, _> = intervals::table
            .select(IntervalsRow::as_select())
            .load::<IntervalsRow>(&mut self.connection)?
            .into_iter()
            .map(|row| (row.id, row))
            .collect();
        let domains: BTreeMap<_, _> = domains::table
            .select((domains::id.assume_not_null(), domains::host))
            .load::<(i64, String)>(&mut self.connection)?
            .into_iter()
            .collect();
        let rows = web_intervals::table
            .order((
                web_intervals::interval_id,
                web_intervals::start_utc_ms,
                web_intervals::id,
            ))
            .select(WebIntervalsRow::as_select())
            .load::<WebIntervalsRow>(&mut self.connection)?;
        let mut previous = None;
        let mut result = Vec::new();
        for row in rows {
            let foreground = foregrounds
                .get(&Some(row.interval_id))
                .ok_or_else(invalid)?;
            let end = row.end_utc_ms.ok_or_else(invalid)?;
            let enclosing_end = foreground.end_utc_ms.ok_or_else(invalid)?;
            let domain = row
                .domain_id
                .and_then(|id| domains.get(&id))
                .ok_or_else(invalid)?;
            if foreground.kind != IntervalKind::Window
                || !foreground
                    .app_id
                    .is_some_and(|id| browser_ids.contains(&id))
                || row.link_status != 1
                || row.start_utc_ms >= end
                || row.start_utc_ms < foreground.start_utc_ms
                || end > enclosing_end
                || row
                    .start_utc_ms
                    .div_euclid(quartz_domain::capture::limits::UTC_DAY_MS)
                    != (end - 1).div_euclid(quartz_domain::capture::limits::UTC_DAY_MS)
                || previous.is_some_and(|(interval, at)| {
                    interval == row.interval_id && at > row.start_utc_ms
                })
            {
                return Err(invalid());
            }
            previous = Some((row.interval_id, end));
            result.push(crate::store::query::WebInterval {
                interval_id: quartz_domain::facts::FactId::from(row.interval_id),
                start_utc_ms: row.start_utc_ms,
                end_utc_ms: end,
                domain: domain.clone().into(),
            });
        }
        Ok(result)
    }
}
