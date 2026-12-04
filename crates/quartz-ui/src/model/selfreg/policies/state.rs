use super::*;

impl PoliciesPage {
    pub(crate) fn set_settlement_extinguish(&mut self, value: bool) {
        self.settlement.extinguish = value;
    }
    #[cfg(feature = "preview")]
    pub(crate) fn group_name(&self) -> &str {
        &self.group.name
    }
    pub(crate) fn set_group_name(&mut self, value: String) {
        self.group.name = value;
    }
    pub(crate) fn group_members(&self) -> &BTreeSet<wire::selfreg::ProtocolObjectId> {
        &self.group.members
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_group_members(&mut self, value: BTreeSet<wire::selfreg::ProtocolObjectId>) {
        self.group.members = value;
    }
    pub(crate) fn group_tolerance(&self) -> u64 {
        self.group.tolerance
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_group_tolerance(&mut self, value: u64) {
        self.group.tolerance = value;
    }
    pub(crate) fn group_expanded(&self) -> &BTreeSet<wire::selfreg::ProtocolObjectId> {
        &self.tree.expanded
    }
    pub(crate) fn parent(&self) -> &Option<wire::selfreg::ProtocolObjectId> {
        &self.tree.parent
    }
    pub(crate) fn set_parent(&mut self, value: Option<wire::selfreg::ProtocolObjectId>) {
        self.tree.parent = value;
    }
    pub(crate) fn tree_selected(&self) -> &Option<wire::selfreg::ProtocolObjectId> {
        &self.tree.selected
    }
    pub(crate) fn set_tree_selected(&mut self, value: Option<wire::selfreg::ProtocolObjectId>) {
        self.tree.selected = value;
    }
    pub(crate) fn freeze_until(&self) -> &str {
        &self.freeze.until
    }
    pub(crate) fn set_freeze_until(&mut self, value: String) {
        self.freeze.until = value;
    }
    pub(crate) fn set_freeze_reason(&mut self, value: String) {
        self.freeze.reason = value;
    }
    pub(crate) fn settlement_completed(&self) -> &BTreeSet<wire::selfreg::ProtocolObjectId> {
        &self.settlement.completed
    }
    pub(crate) fn settlement_results(
        &self,
    ) -> &BTreeMap<wire::selfreg::ProtocolObjectId, wire::selfreg::PolicyCheckResult> {
        &self.settlement.results
    }
    pub(crate) fn review_day(&self) -> &Option<wire::selfreg::SelfregLogicalDayView> {
        &self.settlement.day
    }
    pub(crate) fn set_review_day(&mut self, value: Option<wire::selfreg::SelfregLogicalDayView>) {
        self.settlement.day = value;
    }
    pub(crate) fn rule_choices(&self) -> &[(String, String, u32)] {
        &self.rules.choices
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_rule_choices(&mut self, value: Vec<(String, String, u32)>) {
        self.rules.choices = value;
    }
    pub(crate) fn rule_choices_open(&self) -> bool {
        self.rules.open
    }
    pub(crate) fn set_rule_choices_open(&mut self, value: bool) {
        self.rules.open = value;
    }
    pub(crate) fn rule_choices_loading(&self) -> bool {
        self.rules.loading
    }
    pub(crate) fn panel(&self) -> &Option<PolicyPanel> {
        &self.dialog.panel
    }
    pub(crate) fn set_panel(&mut self, value: Option<PolicyPanel>) {
        self.dialog.panel = value;
    }
    pub(crate) fn rows(&self) -> &[wire::selfreg::PolicyTreeRow] {
        &self.data.rows
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_rows(&mut self, value: Vec<wire::selfreg::PolicyTreeRow>) {
        self.data.rows = value;
    }
    pub(crate) fn library(&self) -> &[wire::selfreg::PolicyState] {
        &self.data.library
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_library(&mut self, value: Vec<wire::selfreg::PolicyState>) {
        self.data.library = value;
    }
    pub(crate) fn lit_today(&self) -> bool {
        self.data.lit_today
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_lit_today(&mut self, value: bool) {
        self.data.lit_today = value;
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_version(&mut self, value: wire::selfreg::SelfregVersion) {
        self.data.version = value;
    }
    pub(crate) fn suggestions(&self) -> &[wire::selfreg::PolicySuggestion] {
        &self.data.suggestions
    }
    #[cfg(feature = "preview")]
    pub(crate) fn set_suggestions(&mut self, value: Vec<wire::selfreg::PolicySuggestion>) {
        self.data.suggestions = value;
    }
    pub(crate) fn history(&self) -> &Option<wire::selfreg::SelfregHistoryResponse> {
        &self.data.history
    }
    pub(crate) fn take_pending_group_extinguish(
        &mut self,
    ) -> Option<wire::selfreg::ProtocolObjectId> {
        self.settlement.pending_group.take()
    }
    #[cfg(feature = "preview")]
    pub(crate) fn preview_library_mut(&mut self) -> &mut [wire::selfreg::PolicyState] {
        &mut self.data.library
    }
}

#[cfg(test)]
impl PoliciesPage {
    pub(in crate::model::selfreg) fn seed_history(
        &mut self,
        history: wire::selfreg::SelfregHistoryResponse,
    ) {
        self.data.history = Some(history);
    }
    pub(in crate::model::selfreg) fn history_mut(
        &mut self,
    ) -> &mut Option<wire::selfreg::SelfregHistoryResponse> {
        &mut self.data.history
    }
}
