//! Fixed settings read models used by the preview gallery.
use super::*;
impl SettingsPage {
    pub(crate) fn set_general_error_message(&mut self, message: Msg) {
        if let Some(failure) = &mut self.save.general_error {
            failure.message = message;
        }
    }
    pub(crate) fn truncate_backup_rows(&mut self, limit: usize) {
        if let DataInfoLoadState::Ready(data) = &mut self.data_info.state {
            data.backups.truncate(limit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limiting_rows_keeps_the_inventory_count() {
        let entries = (0..3)
            .map(|i| wire::data::BackupEntry {
                file_name: format!("manual-{i}.db"),
                bytes: 1024,
                created_utc_ms: i,
                kind: wire::data::BackupKind::Manual,
            })
            .collect();
        let mut page = SettingsPage::new();
        page.data_info.state =
            DataInfoLoadState::Ready(DataInfoView::from(wire::data::DataInfoResponse {
                database_path: "quartz.db".into(),
                database_bytes: 0,
                logs_path: "logs".into(),
                backups_path: "backups".into(),
                backups: entries,
            }));
        page.truncate_backup_rows(2);
        let DataInfoLoadState::Ready(info) = &page.data_info.state else {
            panic!("inventory remains ready")
        };
        assert_eq!(info.backup_count, 3);
        assert_eq!(info.backups.len(), 2);
    }
}
