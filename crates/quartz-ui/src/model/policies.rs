use quartz_protocol as wire;

#[derive(Debug, Default)]
pub(crate) struct PoliciesPage {
    pub rows: Vec<wire::selfreg::PolicyTreeRow>,
    pub library: Vec<wire::selfreg::PolicyState>,
    pub lit_today: bool,
    pub version: wire::selfreg::SelfregVersion,
    pub suggestions: Vec<wire::selfreg::PolicySuggestion>,
    pub loading: bool,
    pub history: Option<wire::selfreg::SelfregHistoryResponse>,
    preview: Option<ExtinguishPreview>,
}
#[derive(Debug)]
struct ExtinguishPreview {
    policy: wire::selfreg::ProtocolObjectId,
    response: wire::selfreg::PolicyPreviewExtinguishResponse,
    requested_at: i64,
}
impl PoliciesPage {
    pub fn latest_activation(
        &self,
        policy: &wire::selfreg::ProtocolObjectId,
    ) -> Option<&wire::selfreg::SelfregEventRecord> {
        self.history.as_ref()?.events.iter().rev().find(|event| {
            event.object == *policy
                && matches!(
                    event.payload.kind(),
                    wire::selfreg::SelfregEventKind::PolicyLit
                        | wire::selfreg::SelfregEventKind::PolicyGroupCreated
                        | wire::selfreg::SelfregEventKind::PolicyGroupMemberRelit
                )
        })
    }
    pub fn result_on(
        &self,
        policy: &wire::selfreg::ProtocolObjectId,
        date: wire::topic::LocalDate,
    ) -> Option<wire::selfreg::PolicyCheckResult> {
        let event = self.history.as_ref()?.events.iter().rev().find(|event| {
            event.object == *policy
                && event.logical_day.date == date
                && matches!(
                    event.payload.kind(),
                    wire::selfreg::SelfregEventKind::PolicySettled
                        | wire::selfreg::SelfregEventKind::PolicyStrengthReset
                        | wire::selfreg::SelfregEventKind::PolicyGroupMemberFailed
                        | wire::selfreg::SelfregEventKind::SettlementDeferred
                )
        })?;
        if matches!(
            event.payload.kind(),
            wire::selfreg::SelfregEventKind::PolicyStrengthReset
                | wire::selfreg::SelfregEventKind::PolicyGroupMemberFailed
        ) {
            return Some(wire::selfreg::PolicyCheckResult::Unsatisfied);
        }
        Some(event.payload.policy_result())
    }

    pub fn recent_results(
        &self,
        policy: &wire::selfreg::ProtocolObjectId,
        today: wire::topic::LocalDate,
    ) -> Vec<u8> {
        (0..14)
            .map(|index| {
                let date = today
                    .checked_sub(jiff::Span::new().days(i64::from(13 - index)))
                    .ok();
                match date.and_then(|date| self.result_on(policy, date)) {
                    Some(wire::selfreg::PolicyCheckResult::Satisfied) => 0,
                    Some(wire::selfreg::PolicyCheckResult::Unsatisfied) => 1,
                    Some(wire::selfreg::PolicyCheckResult::Unknown) => 2,
                    None if self
                        .history
                        .as_ref()
                        .is_some_and(|history| !history.history_complete) =>
                    {
                        2
                    }
                    None => 3,
                }
            })
            .collect()
    }
    pub fn apply_tree(&mut self, tree: wire::selfreg::PolicyTreeResponse) {
        if tree.version < self.version {
            return;
        }
        if self.version != tree.version {
            self.preview = None;
        }
        self.version = tree.version;
        self.rows = tree.nodes;
        self.lit_today = tree.lit_today;
        self.loading = false;
    }
    pub fn can_light(&self) -> bool {
        !self.loading && !self.lit_today
    }
    pub fn apply_library(&mut self, library: wire::selfreg::PolicyLibraryResponse) {
        if library.version >= self.version {
            self.library = library.policies;
        }
    }
    pub fn accept_preview(
        &mut self,
        policy: wire::selfreg::ProtocolObjectId,
        response: wire::selfreg::PolicyPreviewExtinguishResponse,
        requested_at: i64,
    ) -> bool {
        if response.version != self.version || response.policies.first() != Some(&policy) {
            return false;
        }
        self.preview = Some(ExtinguishPreview {
            policy,
            response,
            requested_at,
        });
        true
    }
    pub fn preview_policies(&self) -> Option<&[wire::selfreg::ProtocolObjectId]> {
        self.preview
            .as_ref()
            .map(|p| p.response.policies.as_slice())
    }
    pub fn preview_requested_at(&self) -> Option<i64> {
        self.preview.as_ref().map(|preview| preview.requested_at)
    }
    pub fn can_extinguish(&self, policy: &wire::selfreg::ProtocolObjectId, now: i64) -> bool {
        self.preview.as_ref().is_some_and(|p| {
            &p.policy == policy
                && p.response.version == self.version
                && now >= p.requested_at
                && now.saturating_sub(p.requested_at) < 300_000
        })
    }
    pub fn extinguish_request(
        &self,
        request_uuid: wire::selfreg::SelfregRequestUuid,
        policy: &wire::selfreg::ProtocolObjectId,
        now: i64,
    ) -> Option<wire::selfreg::PolicyExtinguishRequest> {
        let preview = self.preview.as_ref()?;
        if &preview.policy != policy
            || preview.response.version != self.version
            || now < preview.requested_at
            || now.saturating_sub(preview.requested_at) >= 300_000
        {
            return None;
        }
        Some(wire::selfreg::PolicyExtinguishRequest {
            request_uuid,
            expected_version: self.version,
            object: policy.clone(),
            confirmation: wire::selfreg::UserConfirmation::Confirmed,
            preview_token: preview.response.token.clone(),
        })
    }
    pub fn apply_suggestions(&mut self, response: wire::selfreg::PolicyEvaluateResponse) {
        if response.version == self.version {
            self.suggestions = response.suggestions;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn policy_history_uses_the_latest_result_for_each_day() {
        let object: wire::selfreg::ProtocolObjectId = "00000000-0000-4000-8000-000000000001"
            .parse()
            .expect("policy id");
        let date: wire::topic::LocalDate = "2026-11-16".parse().expect("day");
        let event = |id, kind, result| {
            serde_json::from_value::<wire::selfreg::SelfregEventRecord>(serde_json::json!({
            "id": id, "object": object, "kind": kind, "at": id,
            "logical_day":{"date":"2026-11-16","start_utc_ms":0,"end_utc_ms":86400000},
            "configuration_version":1,"generation":1,"source":{"kind":"user"},"evidence":{"kind":"none"},
            "payload":{"version":1,"data":{"protocol":"rsip","event":{"kind":kind,"result":result}}}
        })).expect("policy event")
        };
        let mut page = PoliciesPage {
            history: Some(wire::selfreg::SelfregHistoryResponse {
                events: vec![
                    event(1, "policy_lit", "pending"),
                    event(2, "policy_settled", "satisfied"),
                    event(3, "policy_settled", "unsatisfied"),
                ],
                next: None,
                version: wire::selfreg::SelfregVersion(3),
                history_complete: true,
            }),
            ..Default::default()
        };
        assert_eq!(
            page.latest_activation(&object).expect("activation").id,
            wire::selfreg::SelfregEventId(1)
        );
        assert_eq!(
            page.result_on(&object, date),
            Some(wire::selfreg::PolicyCheckResult::Unsatisfied)
        );
        let results = page.recent_results(&object, date);
        assert_eq!(results.len(), 14);
        assert_eq!(results.last(), Some(&1));
        assert!(results.iter().take(13).all(|state| *state == 3));
        if let Some(history) = &mut page.history {
            history.history_complete = false;
        }
        assert!(
            page.recent_results(&object, date)
                .iter()
                .take(13)
                .all(|state| *state == 2)
        );
    }
    #[test]
    fn policies_history_reads_activation_and_results_from_wire_fixture() {
        use wire::selfreg::{PolicyCheckResult, SelfregEventKind};
        let history: wire::selfreg::SelfregHistoryResponse = serde_json::from_str(include_str!(
            "../../../quartz-protocol/tests/fixtures/selfreg-history.json"
        ))
        .expect("history fixture");
        for event in history.events {
            let kind = event.payload.kind();
            let expected_result = match kind {
                SelfregEventKind::PolicyStrengthReset
                | SelfregEventKind::PolicyGroupMemberFailed => Some(PolicyCheckResult::Unsatisfied),
                SelfregEventKind::PolicySettled => Some(event.payload.policy_result()),
                SelfregEventKind::SettlementDeferred => Some(PolicyCheckResult::Unknown),
                _ => None,
            };
            let activation = matches!(
                kind,
                SelfregEventKind::PolicyLit
                    | SelfregEventKind::PolicyGroupCreated
                    | SelfregEventKind::PolicyGroupMemberRelit
            );
            let object = event.object.clone();
            let date = event.logical_day.date;
            let id = event.id;
            let page = PoliciesPage {
                history: Some(wire::selfreg::SelfregHistoryResponse {
                    events: vec![event],
                    next: None,
                    version: wire::selfreg::SelfregVersion(1),
                    history_complete: true,
                }),
                ..Default::default()
            };
            assert_eq!(
                page.latest_activation(&object).map(|event| event.id),
                activation.then_some(id),
                "{kind:?}"
            );
            assert_eq!(page.result_on(&object, date), expected_result, "{kind:?}");
        }
    }
    #[test]
    fn extinguish_preview_expires_at_five_minutes_and_rejects_clock_rollback() {
        let policy = "00000000-0000-4000-8000-000000000001"
            .parse()
            .expect("policy id");
        let uuid: wire::selfreg::SelfregRequestUuid = "00000000-0000-4000-8000-000000000002"
            .parse()
            .expect("request id");
        let mut page = PoliciesPage::default();
        assert!(page.accept_preview(
            policy,
            wire::selfreg::PolicyPreviewExtinguishResponse {
                token: wire::selfreg::SelfregPreviewToken("ticket".into()),
                policies: vec!["00000000-0000-4000-8000-000000000001".parse().expect("policy id")],
                version: wire::selfreg::SelfregVersion(0)
            },
            100
        ));
        let policy = page
            .preview_policies()
            .expect("affected policies")
            .first()
            .expect("root policy");
        assert!(!page.can_extinguish(policy, 99));
        assert!(page.can_extinguish(policy, 300_099));
        assert!(
            page.extinguish_request(uuid.clone(), policy, 300_099)
                .is_some()
        );
        assert!(!page.can_extinguish(policy, 300_100));
        assert!(page.extinguish_request(uuid, policy, 300_100).is_none());
    }
    #[test]
    fn daily_limit_and_versioned_preview() {
        let mut page = PoliciesPage {
            lit_today: true,
            ..Default::default()
        };
        assert!(!page.can_light());
        page.lit_today = false;
        assert!(page.can_light());
        let policy: wire::selfreg::ProtocolObjectId =
            "00000000-0000-4000-8000-000000000001".parse().expect("id");
        let response = wire::selfreg::PolicyPreviewExtinguishResponse {
            token: wire::selfreg::SelfregPreviewToken("ticket".into()),
            policies: vec![policy.clone()],
            version: wire::selfreg::SelfregVersion(0),
        };
        assert!(page.accept_preview(policy.clone(), response, 100));
        let uuid: wire::selfreg::SelfregRequestUuid =
            "00000000-0000-4000-8000-000000000002".parse().expect("id");
        assert!(page.extinguish_request(uuid, &policy, 101).is_some());
        let uuid: wire::selfreg::SelfregRequestUuid =
            "00000000-0000-4000-8000-000000000002".parse().expect("id");
        assert!(page.extinguish_request(uuid, &policy, 600_100).is_none());
    }
    #[test]
    fn tree_retains_depth_and_internalization_and_suggestions_do_not_settle() {
        let tree: wire::selfreg::PolicyTreeResponse = serde_json::from_value(serde_json::json!({
            "nodes": [
                {
                    "policy": {
                        "definition": {
                            "version": 1,
                            "id": "00000000-0000-4000-8000-000000000001",
                            "name": "Walk",
                            "description": "Daily walk",
                            "kind": "active",
                            "evaluation": {
                                "kind": "manual"
                            }
                        },
                        "configuration_version": 1,
                        "generation": 1,
                        "parent": null,
                        "lit": true,
                        "archived": false,
                        "internalized_days": 12
                    },
                    "depth": 7
                }
            ],
            "lit_today": true,
            "logical_day": {
                "date": "2026-11-29",
                "start_utc_ms": 0,
                "end_utc_ms": 86400000
            },
            "version": 3
        }))
        .expect("tree");
        let mut page = PoliciesPage::default();
        page.apply_tree(tree);
        assert!(!page.can_light());
        assert_eq!(page.rows.first().expect("row").depth, 7);
        let before = page.rows.clone();
        page.apply_suggestions(wire::selfreg::PolicyEvaluateResponse {
            suggestions: vec![],
            next: None,
            version: wire::selfreg::SelfregVersion(3),
        });
        assert_eq!(page.rows, before);
        assert_eq!(page.rows.first().expect("row").policy.internalized_days, 12);
        let policy = page.rows.first().expect("row").policy.definition.id.clone();
        assert!(!page.accept_preview(
            policy.clone(),
            wire::selfreg::PolicyPreviewExtinguishResponse {
                token: wire::selfreg::SelfregPreviewToken("ticket".into()),
                policies: vec![policy],
                version: wire::selfreg::SelfregVersion(2)
            },
            0
        ));
    }
}
