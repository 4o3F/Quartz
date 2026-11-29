use quartz_protocol as wire;

#[derive(Debug, Default)]
pub(crate) struct PoliciesPage {
    pub rows: Vec<wire::PolicyTreeRow>,
    pub library: Vec<wire::PolicyState>,
    pub lit_today: bool,
    pub version: wire::SelfregVersion,
    pub suggestions: Vec<wire::PolicySuggestion>,
    pub review: Option<wire::PolicyReviewResponse>,
    pub loading: bool,
    preview: Option<ExtinguishPreview>,
}
#[derive(Debug)]
struct ExtinguishPreview {
    policy: wire::ProtocolObjectId,
    response: wire::PolicyPreviewExtinguishResponse,
    requested_at: i64,
}
impl PoliciesPage {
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
    pub fn can_extinguish(&self, policy: &wire::ProtocolObjectId, now: i64) -> bool {
        self.preview.as_ref().is_some_and(|p| {
            &p.policy == policy
                && p.response.version == self.version
                && now >= p.requested_at
                && now.saturating_sub(p.requested_at) < 600_000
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
            || now.saturating_sub(preview.requested_at) >= 600_000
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
        let uuid = "00000000-0000-4000-8000-000000000002".parse().expect("id");
        assert!(page.extinguish_request(uuid, &policy, 101).is_some());
        let uuid = "00000000-0000-4000-8000-000000000002".parse().expect("id");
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
