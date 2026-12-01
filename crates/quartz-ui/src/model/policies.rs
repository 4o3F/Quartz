use quartz_protocol as wire;

#[derive(Debug, Default)]
pub(crate) struct PoliciesPage {
    pub rows: Vec<wire::PolicyTreeRow>,
    pub library: Vec<wire::PolicyState>,
    pub lit_today: bool,
    pub version: wire::SelfregVersion,
    pub suggestions: Vec<wire::PolicySuggestion>,
    pub loading: bool,
    pub history: Option<wire::SelfregHistoryResponse>,
    preview: Option<ExtinguishPreview>,
}
#[derive(Debug)]
struct ExtinguishPreview {
    policy: wire::ProtocolObjectId,
    response: wire::PolicyPreviewExtinguishResponse,
    requested_at: i64,
}
impl PoliciesPage {
    pub fn latest_activation(
        &self,
        policy: &wire::ProtocolObjectId,
    ) -> Option<&wire::SelfregEventRecord> {
        self.history.as_ref()?.events.iter().rev().find(|event| {
            event.object == *policy
                && event
                    .payload
                    .data
                    .pointer("/event/kind")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|kind| {
                        matches!(
                            kind,
                            "policy_lit" | "policy_group_created" | "policy_group_member_relit"
                        )
                    })
        })
    }
    pub fn result_on(
        &self,
        policy: &wire::ProtocolObjectId,
        date: wire::LocalDate,
    ) -> Option<wire::PolicyCheckResult> {
        let event = self.history.as_ref()?.events.iter().rev().find(|event| {
            event.object == *policy
                && event.logical_day.date == date
                && matches!(
                    event
                        .payload
                        .data
                        .pointer("/event/kind")
                        .and_then(serde_json::Value::as_str),
                    Some(
                        "policy_settled"
                            | "policy_strength_reset"
                            | "policy_group_member_failed"
                            | "settlement_deferred"
                    )
                )
        })?;
        if matches!(
            event.kind.as_str(),
            "policy_strength_reset" | "policy_group_member_failed"
        ) {
            return Some(wire::PolicyCheckResult::Unsatisfied);
        }
        match event
            .payload
            .data
            .pointer("/event/result")
            .and_then(serde_json::Value::as_str)
        {
            Some("satisfied") => Some(wire::PolicyCheckResult::Satisfied),
            Some("unsatisfied") => Some(wire::PolicyCheckResult::Unsatisfied),
            _ => Some(wire::PolicyCheckResult::Unknown),
        }
    }
    pub fn recent_results(
        &self,
        policy: &wire::ProtocolObjectId,
        today: wire::LocalDate,
    ) -> Vec<u8> {
        (0..14)
            .map(|index| {
                let date = today
                    .checked_sub(jiff::Span::new().days(i64::from(13 - index)))
                    .ok();
                match date.and_then(|date| self.result_on(policy, date)) {
                    Some(wire::PolicyCheckResult::Satisfied) => 0,
                    Some(wire::PolicyCheckResult::Unsatisfied) => 1,
                    Some(wire::PolicyCheckResult::Unknown) => 2,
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
    pub fn apply_tree(&mut self, tree: wire::PolicyTreeResponse) {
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
    pub fn apply_library(&mut self, library: wire::PolicyLibraryResponse) {
        if library.version >= self.version {
            self.library = library.policies;
        }
    }
    pub fn accept_preview(
        &mut self,
        policy: wire::ProtocolObjectId,
        response: wire::PolicyPreviewExtinguishResponse,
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
    pub fn preview_policies(&self) -> Option<&[wire::ProtocolObjectId]> {
        self.preview
            .as_ref()
            .map(|p| p.response.policies.as_slice())
    }
    pub fn preview_requested_at(&self) -> Option<i64> {
        self.preview.as_ref().map(|preview| preview.requested_at)
    }
    pub fn can_extinguish(&self, policy: &wire::ProtocolObjectId, now: i64) -> bool {
        self.preview.as_ref().is_some_and(|p| {
            &p.policy == policy
                && p.response.version == self.version
                && now >= p.requested_at
                && now.saturating_sub(p.requested_at) < 300_000
        })
    }
    pub fn extinguish_request(
        &self,
        request_uuid: wire::SelfregRequestUuid,
        policy: &wire::ProtocolObjectId,
        now: i64,
    ) -> Option<wire::PolicyExtinguishRequest> {
        let preview = self.preview.as_ref()?;
        if &preview.policy != policy
            || preview.response.version != self.version
            || now < preview.requested_at
            || now.saturating_sub(preview.requested_at) >= 300_000
        {
            return None;
        }
        Some(wire::PolicyExtinguishRequest {
            request_uuid,
            expected_version: self.version,
            object: policy.clone(),
            confirmation: wire::UserConfirmation::Confirmed,
            preview_token: preview.response.token.clone(),
        })
    }
    pub fn apply_suggestions(&mut self, response: wire::PolicyEvaluateResponse) {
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
        let object: wire::ProtocolObjectId = "00000000-0000-4000-8000-000000000001"
            .parse()
            .expect("policy id");
        let date: wire::LocalDate = "2026-11-16".parse().expect("day");
        let event = |id, kind, result| {
            serde_json::from_value::<wire::SelfregEventRecord>(serde_json::json!({
            "id": id, "object": object, "kind": kind, "at": id,
            "logical_day":{"date":"2026-11-16","start_utc_ms":0,"end_utc_ms":86400000},
            "configuration_version":1,"generation":1,"source":{"kind":"user"},"evidence":{"kind":"none"},
            "payload":{"version":1,"data":{"protocol":"rsip","event":{"kind":kind,"result":result}}}
        })).expect("policy event")
        };
        let mut page = PoliciesPage {
            history: Some(wire::SelfregHistoryResponse {
                events: vec![
                    event(1, "policy_lit", "pending"),
                    event(2, "policy_settled", "satisfied"),
                    event(3, "policy_settled", "unsatisfied"),
                ],
                next: None,
                version: wire::SelfregVersion(3),
                history_complete: true,
            }),
            ..Default::default()
        };
        assert_eq!(
            page.latest_activation(&object).expect("activation").id,
            wire::SelfregEventId(1)
        );
        assert_eq!(
            page.result_on(&object, date),
            Some(wire::PolicyCheckResult::Unsatisfied)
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
    fn extinguish_preview_expires_at_five_minutes_and_rejects_clock_rollback() {
        let policy = "00000000-0000-4000-8000-000000000001"
            .parse()
            .expect("policy id");
        let uuid: wire::SelfregRequestUuid = "00000000-0000-4000-8000-000000000002"
            .parse()
            .expect("request id");
        let mut page = PoliciesPage::default();
        assert!(page.accept_preview(
            policy,
            wire::PolicyPreviewExtinguishResponse {
                token: wire::SelfregPreviewToken("ticket".into()),
                policies: vec!["00000000-0000-4000-8000-000000000001".parse().expect("policy id")],
                version: wire::SelfregVersion(0)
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
        let policy: wire::ProtocolObjectId =
            "00000000-0000-4000-8000-000000000001".parse().expect("id");
        let response = wire::PolicyPreviewExtinguishResponse {
            token: wire::SelfregPreviewToken("ticket".into()),
            policies: vec![policy.clone()],
            version: wire::SelfregVersion(0),
        };
        assert!(page.accept_preview(policy.clone(), response, 100));
        let uuid: wire::SelfregRequestUuid =
            "00000000-0000-4000-8000-000000000002".parse().expect("id");
        assert!(page.extinguish_request(uuid, &policy, 101).is_some());
        let uuid: wire::SelfregRequestUuid =
            "00000000-0000-4000-8000-000000000002".parse().expect("id");
        assert!(page.extinguish_request(uuid, &policy, 600_100).is_none());
    }
    #[test]
    fn tree_retains_depth_and_internalization_and_suggestions_do_not_settle() {
        let tree: wire::PolicyTreeResponse = serde_json::from_value(serde_json::json!({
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
        page.apply_suggestions(wire::PolicyEvaluateResponse {
            suggestions: vec![],
            next: None,
            version: wire::SelfregVersion(3),
        });
        assert_eq!(page.rows, before);
        assert_eq!(page.rows.first().expect("row").policy.internalized_days, 12);
        let policy = page.rows.first().expect("row").policy.definition.id.clone();
        assert!(!page.accept_preview(
            policy.clone(),
            wire::PolicyPreviewExtinguishResponse {
                token: wire::SelfregPreviewToken("ticket".into()),
                policies: vec![policy],
                version: wire::SelfregVersion(2)
            },
            0
        ));
    }
}
