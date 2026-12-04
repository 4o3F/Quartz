use super::*;

impl RulesScreen {
    pub(in crate::app::shell) fn render_rules_menu(
        &self,
        ui: &Widgets<'_>,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let shell_page = self.context.nav.read(cx).page;
        let shell_formatter = self.context.env.read(cx).formatter;

        if !(shell_page == crate::app::shell::Page::Rules) {
            return None;
        }
        let menu = self.state.rules_menu.clone()?;
        let (position, actions) = match &menu {
            RulesMenu::RuleSet { key, position } => {
                let node = self.state.rules.tree()?.find(key)?;
                let writable = node.source == RuleSetSource::User
                    && self.state.rules.mutating() == MutationActivity::Idle;
                (
                    *position,
                    vec![
                        (
                            if node.self_enablement == RuleSetEnablement::Enabled {
                                Msg::RulesActionDisable
                            } else {
                                Msg::RulesActionEnable
                            },
                            writable,
                        ),
                        (Msg::RulesActionDelete, writable && node.children.is_empty()),
                    ],
                )
            }
        };
        Some(
            anchored()
                .position(position)
                .snap_to_window_with_margin(ui.metrics.space.s)
                .child(
                    ui.menu()
                        .id("rules-action-menu")
                        .w(px(200.))
                        .occlude()
                        .on_mouse_down_out(cx.listener(
                            |this, _: &gpui_kit::MouseDownEvent, _, cx| {
                                this.state.rules_menu = None;
                                cx.notify();
                            },
                        ))
                        .children(actions.into_iter().enumerate().map(
                            |(index, (label, enabled))| {
                                let action = menu.clone();
                                ui.menu_item(
                                    format!("rules-menu-{index}"),
                                    MenuItem {
                                        label: &shell_formatter.text(label),
                                        state: if enabled {
                                            ControlState::Rest
                                        } else {
                                            ControlState::Disabled
                                        },
                                        ..Default::default()
                                    },
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.state.rules_menu = None;
                                        if !enabled {
                                            cx.notify();
                                            return;
                                        }
                                        match &action {
                                            RulesMenu::RuleSet { key, .. } => {
                                                if index == 0 {
                                                    this.toggle_rule_set_enabled(key, cx);
                                                } else {
                                                    this.request_rule_set_delete(key, cx);
                                                }
                                            }
                                        }
                                    },
                                ))
                            },
                        )),
                )
                .into_any_element(),
        )
    }
}
