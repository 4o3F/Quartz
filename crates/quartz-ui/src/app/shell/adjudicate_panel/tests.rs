use super::super::timeline::tests::shell;
use super::*;

#[test]
fn narrow_panel_uses_existing_overlay_rules() {
    let mut shell = shell();
    shell.selfreg_screen.adjudication.state.panel = Panel::Loading;
    assert!(shell.replace_side_panel(Some(super::super::side_panel::SidePanel::Adjudication)));
    assert_eq!(
        shell.side_panel,
        Some(super::super::side_panel::SidePanel::Adjudication)
    );
    let sizes = shell.tokens.metrics().shell_sizes();
    use crate::layout::{NavLayout, PanelPlacement, PanelState, ShellLayout};
    assert_eq!(
        ShellLayout::resolve(1280., NavLayout::Rail, PanelState::Open, &sizes).panel,
        PanelPlacement::Beside
    );
    assert_eq!(
        ShellLayout::resolve(640., NavLayout::Rail, PanelState::Open, &sizes).panel,
        PanelPlacement::Overlay
    );
    assert!(shell.replace_side_panel(None));
    assert_eq!(shell.side_panel, None);
}
