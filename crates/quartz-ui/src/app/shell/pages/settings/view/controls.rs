use super::*;

impl SettingsScreen {
    pub(in crate::app::shell::pages::settings) fn destructive_button(
        &self,
        ui: &Widgets<'_>,
        id: &'static str,
        density: Density,
        label: String,
    ) -> crate::app::widgets::Button {
        ui.button_in_state(
            id,
            density,
            ButtonContent::Label(label),
            crate::app::widgets::ButtonStyle::Danger,
            ControlState::Rest,
        )
    }
    pub(in crate::app::shell::pages::settings) fn busy_button(
        &self,
        ui: &Widgets<'_>,
        id: &'static str,
        density: Density,
        label: String,
    ) -> gpui_kit::Stateful<Div> {
        let space = &ui.metrics.space;
        div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(space.s)
            .min_h(ui.metrics.density(density).control_height)
            .px(space.m)
            .bg(ui.palette.fill_control_disabled)
            .border_1()
            .border_color(ui.palette.stroke_control)
            .rounded(ui.metrics.radius.control)
            .text_color(ui.palette.text_disabled)
            .ramp(ui, Ramp::Body)
            .cursor_default()
            .child(
                Spinner::new()
                    .icon(Icon::default().path(AppAssets::progress_path()))
                    .color(ui.palette.text_disabled)
                    .with_size(px(BUSY_SPINNER_SIZE)),
            )
            .child(label)
    }

    pub(in crate::app::shell::pages::settings) fn render_select_control<
        V: Clone + PartialEq + 'static,
    >(
        &self,
        ui: &Widgets<'_>,
        id: &'static str,
        accessibility_label: String,
        state: Option<&Entity<SelectState<Vec<SelectOption<V>>>>>,
        save_activity: SaveActivity,
    ) -> AnyElement {
        let Some(state) = state else {
            return ui
                .skeleton_block(SkeletonTone::Subtle)
                .w(px(SETTINGS_SELECT_WIDTH))
                .h(ui.metrics.density(Density::Standard).control_height)
                .rounded(ui.metrics.radius.control)
                .into_any_element();
        };
        Select::new(state)
            .id(id)
            .accessibility_label(accessibility_label)
            .empty(|_, _| div())
            .disabled(save_activity == SaveActivity::Saving)
            .w(px(SETTINGS_SELECT_WIDTH))
            .bg(ui.palette.fill_control)
            .border_color(ui.palette.stroke_control)
            .text_color(ui.palette.text_primary)
            .ramp(ui, Ramp::Body)
            .into_any_element()
    }

    pub(in crate::app::shell::pages::settings) fn render_setting_row(
        &self,
        ui: &Widgets<'_>,
        message: Msg,
        description: String,
        control: AnyElement,
        layout: RowLayout,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let RowLayout { indent, divider } = layout;

        let label = shell_formatter.text(message);
        let icon = match message {
            Msg::SettingsAutostartLabel => Some(IconName::Power),
            Msg::SettingsResidentLabel => Some(IconName::AppWindow),
            Msg::SettingsLanguageLabel => Some(IconName::Languages),
            Msg::SettingsHourCycleLabel => Some(IconName::Clock),
            Msg::SettingsFirstWeekdayLabel => Some(IconName::TimerReset),
            Msg::SettingsTitleRetentionLabel => Some(IconName::ShieldLock),
            Msg::SettingsDataBackupTitle => Some(IconName::Download),
            _ => None,
        };
        let active = self.settings.general_change().map(|change| match change {
            GeneralSettingChange::Autostart(_) => Msg::SettingsAutostartLabel,
            GeneralSettingChange::Resident(_) => Msg::SettingsResidentLabel,
            GeneralSettingChange::PrewarmEnabled(_) => Msg::SettingsPrewarmLabel,
            GeneralSettingChange::PrewarmOnBattery(_) => Msg::SettingsPrewarmBatteryLabel,
            GeneralSettingChange::Language(_) => Msg::SettingsLanguageLabel,
            GeneralSettingChange::HourCycle(_) => Msg::SettingsHourCycleLabel,
            GeneralSettingChange::FirstDayOfWeek(_) => Msg::SettingsFirstWeekdayLabel,
        });
        let error = if message == Msg::SettingsTitleRetentionLabel {
            self.settings
                .recording_error()
                .map(|_| shell_formatter.text(Msg::SettingsSaveFailed))
        } else if active == Some(message) {
            self.settings
                .general_error()
                .map(|_| shell_formatter.text(self.settings.general_error_message()))
        } else {
            None
        };
        let saving = self.settings.save_activity() == SaveActivity::Saving
            && if message == Msg::SettingsTitleRetentionLabel {
                self.settings.saving_retention()
            } else if message == Msg::SettingsMcpPrivacyLabel {
                self.settings.saving_mcp_privacy()
            } else {
                !self.settings.saving_retention()
                    && !self.settings.saving_mcp()
                    && active == Some(message)
            };
        let control = div()
            .flex()
            .items_center()
            .gap(ui.metrics.space.s)
            .when(saving, |body| {
                body.child(
                    Spinner::new()
                        .icon(Icon::default().path(AppAssets::progress_path()))
                        .color(ui.palette.text_secondary)
                        .with_size(px(BUSY_SPINNER_SIZE)),
                )
            })
            .child(control);
        ui.setting(
            SettingOptions {
                icon,
                title: &label,
                description: (!description.is_empty()).then_some(description.as_str()),
                error: error.as_deref(),
                sub: indent == RowIndent::Nested,
                ..Default::default()
            },
            control,
        )
        .when(divider == RowDivider::Top, |row| {
            row.border_t(ui.metrics.layout.divider)
                .border_color(ui.palette.stroke_divider)
        })
    }

    pub(in crate::app::shell::pages::settings) fn render_inline_error(
        &self,
        ui: &Widgets<'_>,
        message: Msg,
        error: &LoadDataError,
        cx: &gpui_kit::App,
    ) -> Div {
        let shell_formatter = self.context.env.read(cx).formatter;

        let space = &ui.metrics.space;
        let colors = ui.info_bar_colors(InfoBarStyle::Critical);
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(space.s)
            .px(space.m)
            .py(space.s)
            .rounded(ui.metrics.radius.control)
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .child(ui.icon(IconName::TriangleAlert, Density::Compact, colors.icon))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .ramp(ui, Ramp::Body)
                    .text_color(colors.foreground)
                    .child(shell_formatter.text(message)),
            )
            .child(
                div()
                    .ramp(ui, Ramp::Caption)
                    .font(ui.mono_font())
                    .text_color(colors.secondary)
                    .child(error.code().to_string()),
            )
    }

    pub(in crate::app::shell::pages::settings) fn render_settings_loading_card(
        &self,
        ui: &Widgets<'_>,
        row_count: usize,
    ) -> AnyElement {
        let space = &ui.metrics.space;
        let palette = ui.palette;
        ui.card()
            .flex()
            .flex_col()
            .w_full()
            .overflow_hidden()
            .children((0..row_count).map(|index| {
                let mut row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(space.l)
                    .min_h(ui.metrics.components.setting_height)
                    .px(ui.metrics.rhythm.card_padding)
                    .py(space.m);
                if index > 0 {
                    row = row.border_t_1().border_color(palette.stroke_divider);
                }
                row.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(space.xs)
                        .child(
                            ui.skeleton_block(SkeletonTone::Strong)
                                .w(px(SKELETON_LABEL_WIDTH))
                                .h(px(SKELETON_LABEL_HEIGHT))
                                .rounded(ui.metrics.radius.control),
                        )
                        .child(
                            ui.skeleton_block(SkeletonTone::Subtle)
                                .w(px(SKELETON_DESC_WIDTH))
                                .h(px(SKELETON_DESC_HEIGHT))
                                .rounded(ui.metrics.radius.control),
                        ),
                )
                .child(
                    ui.skeleton_block(SkeletonTone::Strong)
                        .w(px(SKELETON_CONTROL_WIDTH))
                        .h(px(SKELETON_CONTROL_HEIGHT))
                        .rounded(ui.metrics.radius.control),
                )
            }))
            .into_any_element()
    }

    pub(in crate::app::shell::pages::settings) fn render_settings_failed_card(
        &self,
        ui: &Widgets<'_>,
        _error: &LoadDataError,
        cx: &Context<Self>,
    ) -> AnyElement {
        let shell_formatter = self.context.env.read(cx).formatter;

        ui.info_bar(
            InfoBarOptions {
                style: InfoBarStyle::Critical,
                title: Some(&shell_formatter.text(Msg::SettingsLoadFailedTitle)),
                body: &shell_formatter.text(Msg::SettingsLoadFailedMessage),
                code: None,
                page: true,
            },
            Some(
                ui.button(
                    "retry-settings",
                    Density::Compact,
                    ButtonContent::Label(shell_formatter.text(Msg::SettingsRetry)),
                )
                .on_click(cx.listener(|this, _, _, cx| this.retry_settings(cx)))
                .into_any_element(),
            ),
            None,
        )
        .into_any_element()
    }
}
