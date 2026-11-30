use quartz_protocol as wire;

pub(crate) mod settings;

#[derive(Debug, Default)]
pub(crate) struct SelfRegPage {
    pub snapshot: Option<wire::SelfregSnapshot>,
    pub chains: Vec<wire::FocusObjectState>,
    pub history: Option<wire::SelfregHistoryResponse>,
    pub review: Option<wire::PolicyReviewResponse>,
    pub loading: bool,
    pub error: Option<crate::link::LoadDataErrorCode>,
    pub conflicted: bool,
}
impl SelfRegPage {
    pub fn apply_snapshot(&mut self, snapshot: wire::SelfregSnapshot) {
        if self.snapshot.as_ref().is_some_and(|old| {
            old.instance_id == snapshot.instance_id && old.version > snapshot.version
        }) {
            return;
        }
        if !snapshot.enabled
            || self
                .snapshot
                .as_ref()
                .is_some_and(|old| old.instance_id != snapshot.instance_id)
        {
            self.conflicted = false;
            self.chains.clear();
            self.history = None;
            self.review = None;
        }
        self.snapshot = Some(snapshot);
        self.loading = false;
    }
    pub fn apply_chains(&mut self, response: wire::FocusChainsResponse) {
        if self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.version > response.version)
        {
            return;
        }
        if let Some(snapshot) = &mut self.snapshot {
            snapshot.version = response.version;
        }
        self.chains = response.chains;
        self.loading = false;
        self.error = None;
    }
    pub fn version_conflict(&mut self) {
        self.conflicted = true;
        self.loading = true;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScopeCandidate {
    pub scope: wire::PrecedentScope,
    pub rule: wire::PrecedentMachineRule,
}
#[derive(Default)]
pub(crate) struct LadderEvidence {
    pub title: Option<String>,
    pub document: Option<String>,
    pub domain: Option<String>,
    pub application: Option<String>,
    pub category: Option<wire::Uuid>,
}
impl std::fmt::Debug for LadderEvidence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LadderEvidence([redacted])")
    }
}
impl LadderEvidence {
    pub fn candidates(&self, rule_id: &str) -> Vec<ScopeCandidate> {
        let values = [
            (
                wire::PrecedentScope::Title,
                wire::RuleField::RawTitle,
                self.title.clone(),
            ),
            (
                wire::PrecedentScope::Document,
                wire::RuleField::Document,
                self.document.clone(),
            ),
            (
                wire::PrecedentScope::Website,
                wire::RuleField::Domain,
                self.domain.clone(),
            ),
            (
                wire::PrecedentScope::Application,
                wire::RuleField::IdentityKey,
                self.application.clone(),
            ),
            (
                wire::PrecedentScope::Category,
                wire::RuleField::Category,
                self.category.as_ref().map(ToString::to_string),
            ),
        ];
        values
            .into_iter()
            .filter_map(|(scope, field, value)| {
                let value = value.filter(|v| !v.trim().is_empty())?;
                let mut when = vec![wire::SelfregCondition {
                    field,
                    op: if scope == wire::PrecedentScope::Website {
                        wire::RuleOperator::DomainSuffix
                    } else {
                        wire::RuleOperator::Equals
                    },
                    value,
                    case_sensitive: matches!(
                        scope,
                        wire::PrecedentScope::Title | wire::PrecedentScope::Document
                    ),
                    negate: false,
                }];
                if matches!(
                    scope,
                    wire::PrecedentScope::Title | wire::PrecedentScope::Document
                ) && let Some(application) =
                    self.application.as_ref().filter(|a| !a.trim().is_empty())
                {
                    when.push(wire::SelfregCondition {
                        field: wire::RuleField::IdentityKey,
                        op: wire::RuleOperator::Equals,
                        value: application.clone(),
                        case_sensitive: false,
                        negate: false,
                    });
                }
                Some(ScopeCandidate {
                    scope,
                    rule: wire::PrecedentMachineRule {
                        caps: None,
                        id: rule_id.into(),
                        label: rule_id.into(),
                        priority: None,
                        mode: wire::RuleMatch::All,
                        when,
                    },
                })
            })
            .collect()
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Submission {
    Editing,
    Submitting,
}
#[derive(Debug)]
struct Preview {
    request: wire::FocusPreviewAllowRequest,
    response: wire::FocusPreviewAllowResponse,
    requested_at: i64,
}
#[derive(Debug)]
pub(crate) enum PrecedentDraft {
    New {
        id: wire::PrecedentId,
        text: String,
        machine_condition: Option<wire::PrecedentMachineRule>,
    },
    Existing {
        id: wire::PrecedentId,
    },
}
impl PrecedentDraft {
    fn to_wire(&self) -> Option<wire::PrecedentChoice> {
        match self {
            Self::New {
                id,
                text,
                machine_condition,
            } => Some(wire::PrecedentChoice::New {
                id: id.clone(),
                text: wire::PrecedentText::try_from(text.clone()).ok()?,
                machine_condition: machine_condition.clone(),
            }),
            Self::Existing { id } => Some(wire::PrecedentChoice::Existing { id: id.clone() }),
        }
    }
}
#[derive(Debug)]
pub(crate) struct AdjudicatePanel {
    suspect: wire::FocusSuspectRef,
    version: wire::SelfregVersion,
    precedent: PrecedentDraft,
    candidates: Vec<ScopeCandidate>,
    scope: wire::PrecedentScope,
    preview: Option<Preview>,
    pub submission: Submission,
}
impl AdjudicatePanel {
    pub fn new(
        suspect: wire::FocusSuspectRef,
        version: wire::SelfregVersion,
        id: wire::PrecedentId,
        text: String,
        mut candidates: Vec<ScopeCandidate>,
    ) -> Self {
        candidates.retain(|candidate| candidate.scope != wire::PrecedentScope::TextOnly);
        candidates.sort_by_key(|candidate| scope_order(candidate.scope));
        candidates.dedup_by_key(|candidate| candidate.scope);
        let scope = candidates
            .first()
            .map_or(wire::PrecedentScope::TextOnly, |c| c.scope);
        Self {
            suspect,
            version,
            precedent: PrecedentDraft::New {
                id,
                text,
                machine_condition: None,
            },
            candidates,
            scope,
            preview: None,
            submission: Submission::Editing,
        }
    }
    fn machine_enabled(&self) -> bool {
        matches!(
            self.precedent,
            PrecedentDraft::New {
                machine_condition: Some(_),
                ..
            }
        )
    }
    pub fn invalidate_preview(&mut self) {
        self.preview = None;
    }
    pub fn version(&self) -> wire::SelfregVersion {
        self.version
    }
    pub fn precedent(&self) -> &PrecedentDraft {
        &self.precedent
    }
    pub fn preview(&self) -> Option<&wire::FocusPreviewAllowResponse> {
        self.preview.as_ref().map(|p| &p.response)
    }
    pub fn scopes(&self) -> impl Iterator<Item = wire::PrecedentScope> + '_ {
        self.candidates.iter().map(|c| c.scope)
    }
    pub fn scope(&self) -> wire::PrecedentScope {
        self.scope
    }
    pub fn set_machine_scope(&mut self, scope: wire::PrecedentScope) -> bool {
        let Some(candidate) = self.candidates.iter().find(|c| c.scope == scope) else {
            return false;
        };
        let PrecedentDraft::New {
            machine_condition, ..
        } = &mut self.precedent
        else {
            return false;
        };
        *machine_condition = Some(candidate.rule.clone());
        self.scope = scope;
        self.preview = None;
        true
    }
    pub fn set_caps(&mut self, caps: Option<wire::PrecedentCaps>) {
        for candidate in &mut self.candidates {
            candidate.rule.caps = caps;
        }
        if let PrecedentDraft::New {
            machine_condition: Some(rule),
            ..
        } = &mut self.precedent
        {
            rule.caps = caps;
        }
        self.preview = None;
    }
    pub fn text_only(&mut self) {
        if let PrecedentDraft::New {
            machine_condition, ..
        } = &mut self.precedent
        {
            *machine_condition = None;
        }
        self.preview = None;
    }
    pub fn set_text(&mut self, value: &str) -> bool {
        let PrecedentDraft::New { text, .. } = &mut self.precedent else {
            return false;
        };
        *text = value.into();
        self.preview = None;
        !value.trim().is_empty()
    }
    pub fn write_new(&mut self, id: wire::PrecedentId, text: String) {
        self.precedent = PrecedentDraft::New {
            id,
            text,
            machine_condition: None,
        };
        self.preview = None;
        self.scope = self
            .candidates
            .first()
            .map_or(wire::PrecedentScope::TextOnly, |c| c.scope);
    }
    pub fn reuse(&mut self, precedent: &wire::FocusPrecedent) -> bool {
        if precedent.generation != self.suspect.generation {
            return false;
        }
        self.precedent = PrecedentDraft::Existing {
            id: precedent.id.clone(),
        };
        self.preview = None;
        true
    }
    pub fn update_version(&mut self, version: wire::SelfregVersion) {
        if version != self.version {
            self.version = version;
            self.preview = None;
        }
    }
    pub fn preview_request(&self) -> Option<wire::FocusPreviewAllowRequest> {
        if !self.machine_enabled() {
            return None;
        }
        Some(wire::FocusPreviewAllowRequest {
            expected_version: self.version,
            suspect: self.suspect.clone(),
            precedent: self.precedent.to_wire()?,
            scope: self.scope,
        })
    }
    pub fn accept_preview(
        &mut self,
        request: wire::FocusPreviewAllowRequest,
        response: wire::FocusPreviewAllowResponse,
        requested_at: i64,
    ) -> bool {
        if self.preview_request().as_ref() != Some(&request)
            || response.version != self.version
            || response.generation != self.suspect.generation
            || response.scope != self.scope
            || response.days != wire::FOCUS_PREVIEW_DAYS
            || matches!(&self.precedent,PrecedentDraft::New {text,..} if text!=&response.text)
        {
            return false;
        }
        self.preview = Some(Preview {
            request,
            response,
            requested_at,
        });
        true
    }
    pub fn can_save(&self, now: i64) -> bool {
        self.submission == Submission::Editing
            && self.precedent.to_wire().is_some()
            && (!self.machine_enabled()
                || self.preview.as_ref().is_some_and(|p| {
                    self.preview_request().as_ref() == Some(&p.request)
                        && now >= p.requested_at
                        && now.saturating_sub(p.requested_at) < 600_000
                }))
    }
    pub fn begin_save(
        &mut self,
        request_uuid: wire::SelfregRequestUuid,
        now: i64,
    ) -> Option<wire::FocusJudgeAllowRequest> {
        if !self.can_save(now) {
            return None;
        }
        let request = wire::FocusJudgeAllowRequest {
            request_uuid,
            expected_version: self.version,
            suspect: self.suspect.clone(),
            precedent: self.precedent.to_wire()?,
            scope: if self.machine_enabled() {
                self.scope
            } else {
                wire::PrecedentScope::TextOnly
            },
            preview_token: self
                .preview
                .as_ref()
                .filter(|_| self.machine_enabled())
                .map(|p| p.response.token.clone()),
        };
        self.submission = Submission::Submitting;
        Some(request)
    }
    pub fn finish_save(&mut self) {
        self.submission = Submission::Editing;
    }
}
fn scope_order(scope: wire::PrecedentScope) -> u8 {
    match scope {
        wire::PrecedentScope::Title => 0,
        wire::PrecedentScope::Document => 1,
        wire::PrecedentScope::Website => 2,
        wire::PrecedentScope::Application => 3,
        wire::PrecedentScope::Category => 4,
        wire::PrecedentScope::TextOnly => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn panel(scopes: &[wire::PrecedentScope]) -> AdjudicatePanel {
        AdjudicatePanel::new(
            wire::FocusSuspectRef {
                object: "00000000-0000-4000-8000-000000000001".parse().expect("id"),
                generation: wire::ChainGeneration(1),
                event_id: wire::SelfregEventId(2),
            },
            wire::SelfregVersion(3),
            "00000000-0000-4000-8000-000000000002".parse().expect("id"),
            "需要查资料".to_owned(),
            scopes
                .iter()
                .map(|scope| ScopeCandidate {
                    scope: *scope,
                    rule: wire::PrecedentMachineRule {
                        caps: None,
                        id: "research".into(),
                        label: "Research".into(),
                        priority: None,
                        mode: wire::RuleMatch::All,
                        when: vec![],
                    },
                })
                .collect(),
        )
    }
    fn preview(p: &AdjudicatePanel) -> wire::FocusPreviewAllowResponse {
        serde_json::from_value(serde_json::json!({"token":"ticket", "version":3,"generation":1,"text":"需要查资料","scope":p.scope(),"days":30,"matched_duration_ms":0,"matched_tasks":0,"missing_facts":0,"applications":[],"domains":[],"samples":[],"truncated":false})).expect("preview")
    }
    #[test]
    fn narrowest_scope_and_title_absence() {
        let p = panel(&[wire::PrecedentScope::Category, wire::PrecedentScope::Title]);
        assert_eq!(p.scope(), wire::PrecedentScope::Title);
        let p = panel(&[
            wire::PrecedentScope::Application,
            wire::PrecedentScope::Website,
        ]);
        assert_eq!(p.scope(), wire::PrecedentScope::Website);
        assert!(!p.scopes().any(|s| s == wire::PrecedentScope::Title));
        assert!(p.can_save(0));
    }
    #[test]
    fn preview_is_bound_to_draft_generation_version_and_time() {
        let mut p = panel(&[wire::PrecedentScope::Application]);
        assert!(p.set_machine_scope(wire::PrecedentScope::Application));
        assert!(!p.can_save(100));
        let request = p.preview_request().expect("request");
        let mut response = preview(&p);
        response.generation = wire::ChainGeneration(2);
        assert!(!p.accept_preview(request.clone(), response, 100));
        assert!(p.accept_preview(request, preview(&p), 100));
        assert!(p.can_save(599_999));
        assert!(!p.can_save(600_100));
        assert!(!p.can_save(99));
        assert!(p.set_text("另一理由"));
        assert!(!p.can_save(101));
        p.text_only();
        assert!(p.can_save(101));
    }
    #[test]
    fn submitting_blocks_duplicate_save_and_reuse_checks_generation() {
        let mut p = panel(&[]);
        let id = "00000000-0000-4000-8000-000000000003".parse().expect("id");
        assert!(p.begin_save(id, 0).is_some());
        assert!(!p.can_save(0));
        p.finish_save();
        let precedent = wire::FocusPrecedent {
            id: "00000000-0000-4000-8000-000000000002".parse().expect("id"),
            text: "理由".into(),
            machine_condition: None,
            reuse_count: 1,
            generation: wire::ChainGeneration(2),
        };
        assert!(!p.reuse(&precedent));
    }
    #[test]
    fn blank_text_version_change_and_scope_changes_block_machine_save() {
        let mut p = panel(&[wire::PrecedentScope::Title, wire::PrecedentScope::Category]);
        assert!(!p.set_text("  "));
        assert!(!p.can_save(0));
        assert!(p.set_text("需要查资料"));
        assert!(p.set_machine_scope(wire::PrecedentScope::Title));
        let req = p.preview_request().expect("request");
        assert!(p.accept_preview(req, preview(&p), 0));
        assert!(p.can_save(1));
        assert!(p.set_machine_scope(wire::PrecedentScope::Category));
        assert!(!p.can_save(1));
        let req = p.preview_request().expect("request");
        assert!(p.accept_preview(req, preview(&p), 0));
        p.update_version(wire::SelfregVersion(4));
        assert!(!p.can_save(1));
    }
    #[test]
    fn text_precedent_can_be_reused_without_a_preview() {
        let mut p = panel(&[]);
        let precedent = wire::FocusPrecedent {
            id: "00000000-0000-4000-8000-000000000002".parse().expect("id"),
            text: "理由".into(),
            machine_condition: None,
            reuse_count: 2,
            generation: wire::ChainGeneration(1),
        };
        assert!(p.reuse(&precedent));
        let id = "00000000-0000-4000-8000-000000000003".parse().expect("id");
        let req = p.begin_save(id, 0).expect("request");
        assert_eq!(
            req.precedent,
            wire::PrecedentChoice::Existing { id: precedent.id }
        );
        assert!(req.preview_token.is_none());
    }
    #[test]
    fn page_keeps_latest_multi_chain_snapshot_and_resets_on_restart() {
        let mut page = SelfRegPage::default();
        let snapshot: wire::SelfregSnapshot = serde_json::from_value(serde_json::json!({
            "instance_id": "run1",
            "version": 9,
            "enabled": true,
            "focus": [
                {
                    "object": "00000000-0000-4000-8000-000000000001",
                    "generation": 1,
                    "node_number": 3,
                    "deadline": 1000,
                    "pending_count": 1
                },
                {
                    "object": "00000000-0000-4000-8000-000000000002",
                    "generation": 2,
                    "node_number": 4,
                    "deadline": null,
                    "pending_count": 2
                }
            ],
            "policies": [],
            "pending_count": 3,
            "logical_day": {
                "date": "2026-11-29",
                "start_utc_ms": 0,
                "end_utc_ms": 86400000
            }
        }))
        .expect("snapshot");
        page.apply_snapshot(snapshot.clone());
        page.version_conflict();
        page.apply_snapshot(snapshot.clone());
        assert!(page.conflicted);
        let mut old = snapshot.clone();
        old.version = wire::SelfregVersion(8);
        old.pending_count = 0;
        page.apply_snapshot(old);
        assert!(page.conflicted);
        assert_eq!(page.snapshot.as_ref().expect("snapshot").pending_count, 3);
        assert_eq!(page.snapshot.as_ref().expect("snapshot").focus.len(), 2);
        let mut newer = snapshot.clone();
        newer.version = wire::SelfregVersion(10);
        page.apply_snapshot(newer);
        assert!(page.conflicted);
        page.version_conflict();
        page.apply_chains(wire::FocusChainsResponse {
            chains: vec![],
            next: None,
            version: wire::SelfregVersion(11),
        });
        assert_eq!(
            page.snapshot.as_ref().expect("snapshot").version,
            wire::SelfregVersion(11)
        );
        assert!(page.conflicted);
        page.apply_chains(wire::FocusChainsResponse {
            chains: vec![],
            next: None,
            version: wire::SelfregVersion(11),
        });
        assert!(page.conflicted);
        page.version_conflict();
        page.apply_chains(wire::FocusChainsResponse {
            chains: vec![],
            next: None,
            version: wire::SelfregVersion(9),
        });
        assert_eq!(
            page.snapshot.as_ref().expect("snapshot").version,
            wire::SelfregVersion(11)
        );
        assert!(page.conflicted);
        let mut restarted = snapshot;
        restarted.instance_id = wire::InstanceId("run2".into());
        restarted.version = wire::SelfregVersion(1);
        page.apply_snapshot(restarted.clone());
        assert!(!page.conflicted);
        assert_eq!(
            page.snapshot.as_ref().expect("snapshot").version,
            wire::SelfregVersion(1)
        );
        page.version_conflict();
        restarted.enabled = false;
        page.apply_snapshot(restarted);
        assert!(!page.conflicted);
    }
    #[test]
    fn ladder_omits_missing_titles_and_limits_title_to_the_application() {
        let mut evidence = LadderEvidence {
            title: Some("Document title".into()),
            document: Some("paper.pdf".into()),
            domain: Some("example.org".into()),
            application: Some("app:editor".into()),
            category: Some("00000000-0000-4000-8000-000000000003".parse().expect("id")),
        };
        let candidates = evidence.candidates("research");
        assert_eq!(candidates.len(), 5);
        assert_eq!(candidates.first().expect("title").rule.when.len(), 2);
        assert!(!format!("{evidence:?}").contains("Document title"));
        evidence.title = None;
        let candidates = evidence.candidates("research");
        assert_eq!(
            candidates.first().expect("document").scope,
            wire::PrecedentScope::Document
        );
        assert!(!candidates.iter().any(|c| {
            c.rule
                .when
                .iter()
                .any(|condition| condition.field == wire::RuleField::RawTitle)
        }));
    }
    #[test]
    fn new_precedent_starts_with_an_editable_empty_text() {
        let mut p = panel(&[wire::PrecedentScope::Title]);
        p.write_new(
            "00000000-0000-4000-8000-000000000004".parse().expect("id"),
            String::new(),
        );
        assert!(!p.can_save(0));
        assert!(p.set_machine_scope(wire::PrecedentScope::Title));
        assert!(p.preview_request().is_none());
        assert!(p.set_text("需要查资料"));
        assert!(p.preview_request().is_some());
        p.text_only();
        assert!(p.can_save(0));
    }
}
