//! Aggregates page reads inside the caller's self-regulation read transaction.

use super::{internal, library, review, tree, view};
use crate::core::app::selfreg::Snapshot;
use quartz_data::store::selfreg::{self as storage, read::SelfregRead};
use quartz_domain::selfreg::common;
use quartz_schema::selfreg::{
    FocusArchiveFilter, FocusChainsRequest, PolicyLibraryRequest, PolicyReviewRequest,
    SelfregEventId, SelfregPageRequest, SelfregPageResponse,
};

// Covers the response envelope, including the longest request ID.
const RESPONSE_OVERHEAD_BYTES: usize = 128;

fn check_size(value: &impl serde::Serialize) -> Result<(), quartz_protocol::ProtocolError> {
    let bytes = quartz_data::budget::JsonBytes::measure(value).map_err(internal)?;
    if bytes > quartz_protocol::MAX_FRAME_LEN - RESPONSE_OVERHEAD_BYTES {
        return Err(super::error(quartz_protocol::ErrorKind::PageTooLarge));
    }
    Ok(())
}

pub(super) fn read(
    store: &mut SelfregRead<'_>,
    snapshot: &Snapshot,
    context: &common::Context,
    request: SelfregPageRequest,
) -> Result<SelfregPageResponse, quartz_protocol::ProtocolError> {
    let mut chains = view::chains(
        store,
        snapshot,
        FocusChainsRequest {
            archived: Some(FocusArchiveFilter::Active),
            after: None,
            limit: None,
        },
    )?;
    check_size(&chains)?;
    while let Some(after) = chains.next.take() {
        let next = view::chains(
            store,
            snapshot,
            FocusChainsRequest {
                archived: Some(FocusArchiveFilter::Active),
                after: Some(after),
                limit: None,
            },
        )?;
        chains.chains.extend(next.chains);
        chains.next = next.next;
        check_size(&chains)?;
    }
    let tree = tree(snapshot, context)?;
    let mut policies = library(
        snapshot,
        PolicyLibraryRequest {
            archived: Some(FocusArchiveFilter::Active),
            after: None,
            limit: None,
        },
    )?;
    check_size(&policies)?;
    while let Some(after) = policies.next.take() {
        let next = library(
            snapshot,
            PolicyLibraryRequest {
                archived: Some(FocusArchiveFilter::Active),
                after: Some(after),
                limit: None,
            },
        )?;
        policies.policies.extend(next.policies);
        policies.next = next.next;
        check_size(&policies)?;
    }
    let response = SelfregPageResponse {
        chains,
        history: view::history(
            store,
            snapshot,
            (None, request.after, None),
            storage::HistoryProtocol::Focus,
        )?,
        tree,
        library: policies,
        review: review(
            snapshot,
            PolicyReviewRequest {
                logical_day: request.logical_day,
            },
        )?,
        policy_history: view::history(
            store,
            snapshot,
            (None, request.policy_after, None),
            storage::HistoryProtocol::Policy,
        )?,
        version: view::version(snapshot)?,
    };
    fit_history_pages(response, request.after, request.policy_after)
}

fn fit_history_pages(
    mut response: SelfregPageResponse,
    after: Option<SelfregEventId>,
    policy_after: Option<SelfregEventId>,
) -> Result<SelfregPageResponse, quartz_protocol::ProtocolError> {
    while quartz_data::budget::JsonBytes::measure(&response).map_err(internal)?
        > quartz_protocol::MAX_FRAME_LEN - RESPONSE_OVERHEAD_BYTES
    {
        let (history, after) =
            if response.history.events.len() >= response.policy_history.events.len() {
                (&mut response.history, after)
            } else {
                (&mut response.policy_history, policy_after)
            };
        if history.events.pop().is_none() {
            return Err(super::error(quartz_protocol::ErrorKind::PageTooLarge));
        }
        // An empty first page resumes at the request cursor; event IDs start at one.
        history.next = Some(
            history
                .events
                .last()
                .map_or(after.unwrap_or_default(), |event| event.id),
        );
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregate_size_limit_reserves_space_for_the_response_envelope() {
        let text = "x".repeat(quartz_protocol::MAX_FRAME_LEN - RESPONSE_OVERHEAD_BYTES - 2);
        check_size(&text).expect("JSON quotes and envelope fit");
        assert_eq!(
            check_size(&(text + "x")).expect_err("too large").kind,
            quartz_protocol::ErrorKind::PageTooLarge
        );
    }

    fn fixture() -> SelfregPageResponse {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../quartz-protocol/tests/fixtures/selfreg-page.json"
        ))
        .expect("page fixture");
        serde_json::from_value(fixture.get("response").expect("response").clone())
            .expect("page response")
    }

    #[test]
    fn history_pages_share_the_frame_budget_and_preserve_resume_cursors() {
        for after in [None, Some(SelfregEventId(7))] {
            let mut page = fixture();
            page.history.events.first_mut().expect("first item").id = SelfregEventId(10);
            page.history.next = Some(SelfregEventId(10));
            page.policy_history
                .events
                .first_mut()
                .expect("first item")
                .id = SelfregEventId(20);
            page.policy_history.next = Some(SelfregEventId(20));
            for history in [&mut page.history, &mut page.policy_history] {
                history
                    .events
                    .first_mut()
                    .expect("first event")
                    .payload
                    .data = serde_json::json!({"padding": "x".repeat(600 * 1024)});
            }
            let expected_policy = page.policy_history.clone();
            let fitted = fit_history_pages(page, after, None).expect("history can be continued");
            assert!(fitted.history.events.is_empty());
            assert_eq!(fitted.history.next, Some(after.unwrap_or_default()));
            assert_eq!(fitted.policy_history, expected_policy);
            assert_eq!(fitted.version, quartz_schema::selfreg::SelfregVersion(42));
            check_size(&fitted).expect("response fits");
            let envelope = quartz_protocol::Envelope::Response(quartz_protocol::Response {
                id: Some(quartz_protocol::RequestId(u64::MAX)),
                outcome: quartz_protocol::ResponseOutcome::Ok {
                    body: serde_json::to_value(fitted).expect("body"),
                },
            });
            quartz_protocol::encode_json(&envelope).expect("frame fits");
        }
    }

    #[test]
    fn shortened_history_resumes_after_the_last_retained_event() {
        let mut page = fixture();
        let mut event = page.history.events.first().expect("first item").clone();
        event.payload.data = serde_json::json!({"padding": "x".repeat(300 * 1024)});
        event.id = SelfregEventId(10);
        page.history.events = vec![event.clone(), event];
        page.history
            .events
            .get_mut(1)
            .expect("second history event")
            .id = SelfregEventId(11);
        page.policy_history
            .events
            .first_mut()
            .expect("first event")
            .payload
            .data = serde_json::json!({"padding": "x".repeat(600 * 1024)});
        let fitted =
            fit_history_pages(page, Some(SelfregEventId(7)), None).expect("shortened first page");
        assert_eq!(fitted.history.events.len(), 1);
        assert_eq!(fitted.history.next, Some(SelfregEventId(10)));
        check_size(&fitted).expect("response fits");
    }

    #[test]
    fn oversized_non_history_contents_still_return_page_too_large() {
        let mut page = fixture();
        page.library
            .policies
            .first_mut()
            .expect("first policy")
            .definition
            .description = "x".repeat(quartz_protocol::MAX_FRAME_LEN);
        assert_eq!(
            fit_history_pages(page, None, None)
                .expect_err("library cannot fit")
                .kind,
            quartz_protocol::ErrorKind::PageTooLarge,
        );
    }
}
