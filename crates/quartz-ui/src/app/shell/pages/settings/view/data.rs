use super::*;

impl SettingsScreen {
    pub(in crate::app::shell::pages::settings) fn render_data_card(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> AnyElement {
        match self.settings.data_info() {
            DataInfoLoadState::Loading => {
                self.render_settings_loading_card(ui, DATA_SKELETON_ROW_COUNT)
            }
            DataInfoLoadState::Failed(error) => self.render_data_failed_card(ui, error, cx),
            DataInfoLoadState::Ready(info) => self.render_data_ready_card(ui, info, cx),
        }
    }

    pub(in crate::app::shell::pages::settings) fn render_data_failed_card(
        &self,
        ui: &Widgets<'_>,
        error: &LoadDataError,
        cx: &Context<Self>,
    ) -> AnyElement {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        ui.card()
            .flex()
            .flex_col()
            .w_full()
            .p(space.l)
            .gap(space.m)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(space.m)
                    .child(ui.icon(
                        IconName::TriangleAlert,
                        Density::Standard,
                        palette.status_caution,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(space.xxs)
                            .child(
                                div()
                                    .ramp(ui, Ramp::BodyStrong)
                                    .text_color(palette.text_primary)
                                    .child(self.formatter.text(Msg::SettingsDataLoadFailedTitle)),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Body)
                                    .text_color(palette.text_secondary)
                                    .child(self.formatter.text(Msg::SettingsDataLoadFailedMessage)),
                            )
                            .child(
                                div()
                                    .ramp(ui, Ramp::Caption)
                                    .font(ui.mono_font())
                                    .text_color(palette.text_tertiary)
                                    .child(error.code().to_string()),
                            ),
                    )
                    .child(
                        ui.button(
                            "retry-data-info",
                            Density::Standard,
                            ButtonContent::Label(self.formatter.text(Msg::SettingsRetry)),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.retry_data_info(cx))),
                    ),
            )
            .into_any_element()
    }

    pub(in crate::app::shell::pages::settings) fn render_data_ready_card(
        &self,
        ui: &Widgets<'_>,
        info: &DataInfoView,
        cx: &Context<Self>,
    ) -> AnyElement {
        ui.card()
            .flex()
            .flex_col()
            .w_full()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .child(self.render_db_location_row(ui, info, cx))
                    .child(self.render_backups_section(ui, &info.backups, cx))
                    .child(self.render_compact_section(ui, cx))
                    .child(self.render_delete_range_section(ui, cx)),
            )
            .into_any_element()
    }

    pub(in crate::app::shell::pages::settings) fn render_db_location_row(
        &self,
        ui: &Widgets<'_>,
        info: &DataInfoView,
        cx: &Context<Self>,
    ) -> Div {
        let copy = info.database_path.clone();
        let open = info.database_path.clone();
        ui.setting(
            SettingOptions {
                icon: Some(IconName::Database),
                title: &self.formatter.text(Msg::SettingsDataDbLocationLabel),
                mono_description: true,
                description: Some(&format!(
                    "{} · {}",
                    info.database_path,
                    self.formatter.bytes(info.database_bytes)
                )),
                ..Default::default()
            },
            div()
                .flex()
                .items_center()
                .gap(ui.metrics.space.s)
                .child(
                    ui.subtle_button(
                        "settings-copy-db-path",
                        Density::Compact,
                        ButtonContent::Icon(IconName::Copy),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                    })),
                )
                .child(
                    ui.button(
                        "settings-open-db-folder",
                        Density::Compact,
                        ButtonContent::IconLabel(
                            IconName::FolderOpen,
                            self.formatter.text(Msg::SettingsDataOpenFolder),
                        ),
                    )
                    .on_click(cx.listener(move |_, _, _, _| open_folder(parent_directory(&open)))),
                ),
        )
    }

    pub(in crate::app::shell::pages::settings) fn render_backups_section(
        &self,
        ui: &Widgets<'_>,
        backups: &[wire::data::BackupEntry],
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let data_op = self.settings.data_operation();

        let backup_button: AnyElement = match data_op {
            DataOperation::BackingUp => self
                .busy_button(
                    ui,
                    "settings-backup-now",
                    Density::Standard,
                    self.formatter.text(Msg::SettingsDataBackupRunning),
                )
                .into_any_element(),
            DataOperation::Compacting | DataOperation::Deleting => ui
                .disabled_button(
                    "settings-backup-now",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::SettingsDataBackupNow)),
                )
                .into_any_element(),
            DataOperation::Idle => ui
                .button(
                    "settings-backup-now",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::SettingsDataBackupNow)),
                )
                .on_click(cx.listener(|this, _, _, cx| this.start_manual_backup(cx)))
                .into_any_element(),
        };

        let backup_error = self.settings.backup_error().map(|error| {
            let msg = if error.code() == LoadDataErrorCode::Protocol(wire::ErrorKind::BackupExists)
            {
                Msg::SettingsDataBackupExistsError
            } else {
                Msg::SettingsDataBackupFailed
            };
            self.render_inline_error(ui, msg, error)
        });

        let zone = self.backup_time_zone();
        let hour_cycle = self.hour_cycle;

        let latest = backups
            .first()
            .and_then(|entry| {
                let zone = zone.as_ref()?;
                let local = jiff::Timestamp::from_millisecond(entry.created_utc_ms)
                    .ok()?
                    .to_zoned_datetime(zone.clone());
                let timestamp =
                    self.formatter
                        .backup_timestamp(entry.created_utc_ms, zone, hour_cycle)?;
                let (_, clock) = timestamp.split_once(' ')?;
                Some(format!(
                    "{} {clock}",
                    self.formatter.month_day(local.date())
                ))
            })
            .unwrap_or_else(|| self.formatter.text(Msg::SettingsDataBackupEmpty));
        let summary = self.formatter.text_with(
            Msg::SettingsBackupSummary,
            &[
                Arg::Count.with(&backups.len().to_string()),
                Arg::Value.with(&latest),
            ],
        );
        #[cfg(feature = "preview")]
        let visible_count = if self.preview { 2 } else { backups.len() };
        #[cfg(not(feature = "preview"))]
        let visible_count = backups.len();
        let list: AnyElement =
            if backups.is_empty() {
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.text_tertiary)
                    .child(self.formatter.text(Msg::SettingsDataBackupEmpty))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .bg(palette.fill_card_secondary)
                    .children(backups.iter().take(visible_count).enumerate().map(
                        |(index, entry)| {
                            let kind_text = self.formatter.text(match entry.kind {
                                wire::data::BackupKind::Manual => Msg::SettingsDataBackupKindManual,
                                wire::data::BackupKind::Migration => {
                                    Msg::SettingsDataBackupKindMigration
                                }
                            });
                            let timestamp = zone.as_ref().and_then(|zone| {
                                self.formatter
                                    .backup_timestamp(entry.created_utc_ms, zone, hour_cycle)
                                    .and_then(|text| {
                                        text.split_once('-').map(|(_, rest)| rest.to_owned())
                                    })
                            });
                            let mut row = div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_x(space.m)
                                .gap_y(space.xxs)
                                .pl(ui.metrics.rhythm.card_padding
                                    + ui.metrics.density(Density::Standard).icon_size
                                    + space.l)
                                .pr(ui.metrics.rhythm.card_padding)
                                .min_h(px(44.))
                                .py(space.s);
                            if index > 0 {
                                row = row.border_t_1().border_color(palette.stroke_divider);
                            }
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .ramp(ui, Ramp::Caption)
                                    .font(ui.mono_font())
                                    .text_color(palette.text_primary)
                                    .child(entry.file_name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(space.m)
                                    .flex_shrink_0()
                                    .child(ui.chip(ChipTone::Neutral, &kind_text))
                                    .child(
                                        div()
                                            .ramp(ui, Ramp::Caption)
                                            .tabular_figures()
                                            .text_color(palette.text_secondary)
                                            .child(self.formatter.bytes(entry.bytes)),
                                    )
                                    .children(timestamp.map(|text| {
                                        div()
                                            .ramp(ui, Ramp::Caption)
                                            .tabular_figures()
                                            .text_color(palette.text_tertiary)
                                            .child(text)
                                    })),
                            )
                        },
                    ))
                    .into_any_element()
            };

        div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(palette.stroke_divider)
            .child(
                self.render_setting_row(
                    ui,
                    Msg::SettingsDataBackupTitle,
                    summary,
                    div()
                        .flex()
                        .items_center()
                        .gap(space.l)
                        .child(backup_button)
                        .child(
                            ui.subtle_button(
                                "settings-backups-toggle",
                                Density::Compact,
                                ButtonContent::Icon(if self.settings_backups_expanded {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                }),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings_backups_expanded = !this.settings_backups_expanded;
                                cx.notify();
                            })),
                        )
                        .into_any_element(),
                    RowIndent::TopLevel,
                    RowDivider::None,
                ),
            )
            .children(backup_error)
            .when(self.settings_backups_expanded, |section| {
                section.child(list)
            })
    }

    pub(in crate::app::shell::pages::settings) fn render_compact_section(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Div {
        let palette = ui.palette;
        let data_op = self.settings.data_operation();

        let compact_button: AnyElement = match data_op {
            DataOperation::Compacting => self
                .busy_button(
                    ui,
                    "settings-compact-db",
                    Density::Standard,
                    self.formatter.text(Msg::SettingsDataCompactRunning),
                )
                .into_any_element(),
            DataOperation::BackingUp | DataOperation::Deleting => ui
                .disabled_button(
                    "settings-compact-db",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::SettingsDataCompactAction)),
                )
                .into_any_element(),
            DataOperation::Idle => ui
                .button(
                    "settings-compact-db",
                    Density::Standard,
                    ButtonContent::Label(self.formatter.text(Msg::SettingsDataCompactAction)),
                )
                .on_click(cx.listener(|this, _, _, cx| this.start_database_compact(cx)))
                .into_any_element(),
        };

        let notice: Option<AnyElement> = match self.settings.compact_notice() {
            CompactNotice::None => None,
            CompactNotice::Succeeded(response) => {
                let before = self.formatter.bytes(response.before_bytes);
                let after = self.formatter.bytes(response.after_bytes);
                Some(
                    div()
                        .ramp(ui, Ramp::Body)
                        .tabular_figures()
                        .text_color(palette.text_secondary)
                        .child(self.formatter.text_with(
                            Msg::SettingsDataCompactSuccess,
                            &[Arg::Start.with(&before), Arg::End.with(&after)],
                        ))
                        .into_any_element(),
                )
            }
            CompactNotice::Failed(error) => Some(
                self.render_inline_error(ui, Msg::SettingsDataCompactFailed, error)
                    .into_any_element(),
            ),
        };

        div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(palette.stroke_divider)
            .child(self.render_setting_row(
                ui,
                Msg::SettingsDataCompactTitle,
                self.formatter.text(Msg::SettingsDataCompactDescription),
                compact_button,
                RowIndent::TopLevel,
                RowDivider::None,
            ))
            .children(notice)
    }

    pub(in crate::app::shell::pages::settings) fn render_delete_range_section(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Div {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        let today = self.today;
        let yesterday = max_deletable_date(today);
        let first_weekday = self.first_weekday;
        let data_op = self.settings.data_operation();
        let busy = data_op.is_busy();
        let can_pick = first_weekday.is_some() && yesterday.is_some() && !busy;

        let validation = self.settings.delete_range_validation(today);
        let confirm_open = !matches!(self.settings.delete_confirm(), DeleteRangeConfirm::None);

        let start_picker = self.render_delete_date_field(
            ui,
            DeleteDateFieldSpec {
                field: DeleteDateField::Start,
                label: self.formatter.text(Msg::SettingsDataDeleteStartLabel),
                selected: self.settings.delete_start(),
                enabled: can_pick,
                today,
                yesterday,
                first_weekday,
            },
            cx,
        );

        let end_picker = self.render_delete_date_field(
            ui,
            DeleteDateFieldSpec {
                field: DeleteDateField::End,
                label: self.formatter.text(Msg::SettingsDataDeleteEndLabel),
                selected: self.settings.delete_end(),
                enabled: can_pick,
                today,
                yesterday,
                first_weekday,
            },
            cx,
        );

        let delete_button: AnyElement = if data_op == DataOperation::Deleting {
            self.busy_button(
                ui,
                "settings-delete-range",
                Density::Standard,
                self.formatter.text(Msg::SettingsDataDeleteRunning),
            )
            .into_any_element()
        } else if validation.is_ok() && !busy && !confirm_open {
            ui.button(
                "settings-delete-range",
                Density::Standard,
                ButtonContent::IconLabel(
                    IconName::Trash,
                    self.formatter.text(Msg::SettingsDataDeleteAction),
                ),
            )
            .on_click(cx.listener(|this, _, _, cx| this.request_delete_range(cx)))
            .into_any_element()
        } else {
            ui.disabled_button(
                "settings-delete-range",
                Density::Standard,
                ButtonContent::IconLabel(
                    IconName::Trash,
                    self.formatter.text(Msg::SettingsDataDeleteAction),
                ),
            )
            .into_any_element()
        };

        let span_or_validation: Option<AnyElement> = match validation {
            Ok(validated) => Some(
                div()
                    .ramp(ui, Ramp::Caption)
                    .tabular_figures()
                    .text_color(palette.text_secondary)
                    .child(self.formatter.text_with(
                        Msg::SettingsDataDeleteSpanDays,
                        &[Arg::Count.with(&validated.days.to_string())],
                    ))
                    .into_any_element(),
            ),
            Err(ValidateDeleteRangeError::MissingDates) => None,
            Err(ValidateDeleteRangeError::EndBeforeStart) => Some(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.status_critical)
                    .child(self.formatter.text(Msg::SettingsDataDeleteValidationOrder))
                    .into_any_element(),
            ),
            Err(ValidateDeleteRangeError::EndAfterYesterday) => Some(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.status_critical)
                    .child(self.formatter.text(Msg::SettingsDataDeleteValidationToday))
                    .into_any_element(),
            ),
            Err(ValidateDeleteRangeError::ExceedsMaxSpan) => Some(
                div()
                    .ramp(ui, Ramp::Caption)
                    .text_color(palette.status_critical)
                    .child(self.formatter.text_with(
                        Msg::SettingsDataDeleteValidationSpan,
                        &[Arg::Count.with(&MAX_DELETE_RANGE_DAYS.to_string())],
                    ))
                    .into_any_element(),
            ),
        };

        let delete_notice: Option<AnyElement> = match self.settings.delete_notice() {
            DeleteNotice::None => None,
            DeleteNotice::Succeeded { deleted_ms } => Some(
                div()
                    .ramp(ui, Ramp::Body)
                    .tabular_figures()
                    .text_color(palette.text_secondary)
                    .child(self.formatter.deleted_foreground_summary(*deleted_ms))
                    .into_any_element(),
            ),
            DeleteNotice::Failed(error) => {
                let msg =
                    if error.code() == LoadDataErrorCode::Protocol(wire::ErrorKind::BadRequest) {
                        Msg::SettingsDataDeleteBadRequest
                    } else {
                        Msg::SettingsDataDeleteFailed
                    };
                Some(self.render_inline_error(ui, msg, error).into_any_element())
            }
        };

        div()
            .flex()
            .flex_col()
            .border_t(ui.metrics.layout.divider)
            .border_color(palette.stroke_divider)
            .child(
                ui.setting(
                    SettingOptions {
                        title: &self.formatter.text(Msg::SettingsDataDeleteTitle),
                        ..Default::default()
                    },
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(space.s)
                        .child(start_picker)
                        .child(div().text_color(palette.text_secondary).child("–"))
                        .child(end_picker)
                        .child(delete_button),
                ),
            )
            .children(span_or_validation)
            .children(delete_notice)
    }

    pub(in crate::app::shell::pages::settings) fn render_delete_date_field(
        &self,
        ui: &Widgets<'_>,
        spec: DeleteDateFieldSpec,
        cx: &Context<Self>,
    ) -> Div {
        let field = spec.field;
        let id = match field {
            DeleteDateField::Start => "settings-delete-start",
            DeleteDateField::End => "settings-delete-end",
        };
        let value_text = spec
            .selected
            .map(|date| date.to_string())
            .unwrap_or_else(|| self.formatter.text(Msg::SettingsDataDeletePickDate));
        let content = ButtonContent::Label(value_text);
        let button = if spec.enabled {
            ui.button(id, Density::Standard, content)
                .w(px(SETTINGS_DATE_FIELD_MIN_WIDTH))
                .font(ui.mono_font())
                .accessibility_label(spec.label.clone())
                .tabular_figures()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_settings_calendar(field, cx);
                }))
        } else {
            ui.disabled_button(id, Density::Standard, content)
                .w(px(SETTINGS_DATE_FIELD_MIN_WIDTH))
                .font(ui.mono_font())
                .accessibility_label(spec.label.clone())
                .tabular_figures()
        };

        let popover = self
            .settings_calendar
            .filter(|open| open.field == field)
            .and_then(|open| {
                Some(crate::app::shell::calendar::render_calendar_popover(
                    self.formatter,
                    ui,
                    CalendarPopover {
                        month: open.month,
                        selected: spec.selected,
                        today: spec.today,
                        max_selectable: spec.yesterday?,
                        first_weekday: spec.first_weekday?,
                        left: SETTINGS_CALENDAR_LEFT,
                        target: field.calendar_target(),
                    },
                    cx,
                    crate::app::shell::calendar::CalendarActions {
                        move_month: Self::move_calendar_target,
                        select: Self::select_calendar_date,
                        dismiss: Self::dismiss_calendar,
                    },
                ))
            });

        div().relative().child(button).children(popover)
    }
}
