//! Converts validated browser wire inputs into capture-domain observations.

use crate::core::app::{ObservedEvent, browser_input::BrowserInput};
use quartz_domain::capture::{
    BrowserAudible, BrowserFamily, BrowserFocus, BrowserSnapshot, BrowserStreamKey,
    BrowserStreamRef, BrowserTab, BrowserWindowState, CaptureEvent, Title,
};

pub(super) fn browser_observation(input: BrowserInput) -> ObservedEvent {
    match input {
        BrowserInput::State {
            stream_id,
            key,
            at,
            state,
        } => ObservedEvent {
            at,
            event: CaptureEvent::BrowserState {
                stream: browser_stream_ref(stream_id, key.browser),
                snapshot: browser_snapshot(state),
            },
        },
        BrowserInput::StreamClosed(closed) => ObservedEvent {
            at: closed.at,
            event: CaptureEvent::BrowserStreamClosed {
                stream: browser_stream_ref(closed.stream_id, closed.key.browser),
            },
        },
    }
}

fn browser_stream_ref(
    stream_id: quartz_data::store::BrowserStreamRowId,
    kind: quartz_protocol::browser::BrowserKind,
) -> BrowserStreamRef {
    BrowserStreamRef {
        id: BrowserStreamKey::new(stream_id.get()),
        family: browser_family(kind),
    }
}

const fn browser_family(kind: quartz_protocol::browser::BrowserKind) -> BrowserFamily {
    match kind {
        quartz_protocol::browser::BrowserKind::Chrome => BrowserFamily::Chrome,
        quartz_protocol::browser::BrowserKind::Edge => BrowserFamily::Edge,
        quartz_protocol::browser::BrowserKind::Firefox => BrowserFamily::Firefox,
    }
}

pub(super) fn browser_snapshot(
    state: quartz_protocol::browser::BrowserStateRequest,
) -> BrowserSnapshot {
    let focus = match state.focused {
        quartz_protocol::browser::BrowserFocus::Focused => BrowserFocus::Focused,
        quartz_protocol::browser::BrowserFocus::Unfocused => BrowserFocus::Unfocused,
    };
    let window_id = state.window.map(|window| window.id);
    let window_state = state.window.map(|window| match window.state {
        quartz_protocol::browser::BrowserWindowState::Normal => BrowserWindowState::Normal,
        quartz_protocol::browser::BrowserWindowState::Maximized => BrowserWindowState::Maximized,
        quartz_protocol::browser::BrowserWindowState::Minimized => BrowserWindowState::Minimized,
        quartz_protocol::browser::BrowserWindowState::Fullscreen => BrowserWindowState::Fullscreen,
    });
    let tab = state.tab.map(|tab| {
        let title = match tab.title_status {
            quartz_protocol::browser::BrowserTitleStatus::Truncated => Title::truncated(&tab.title),
            quartz_protocol::browser::BrowserTitleStatus::Ok
            | quartz_protocol::browser::BrowserTitleStatus::Empty => Title::readable(&tab.title),
        };
        let audible = match tab.audible {
            quartz_protocol::browser::BrowserAudible::Audible => BrowserAudible::Audible,
            quartz_protocol::browser::BrowserAudible::Silent => BrowserAudible::Silent,
        };
        BrowserTab {
            id: tab.id,
            domain: tab.domain,
            title,
            audible,
        }
    });
    BrowserSnapshot {
        focus,
        window_id,
        window_state,
        tab,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quartz_domain::capture::TitleStatus;

    #[test]
    fn browser_wire_snapshots_preserve_shared_extension_contract_in_capture() {
        let wire: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../quartz-protocol/tests/fixtures/browser_contract.json"
        ))
        .expect("shared browser contract");
        for vector in wire
            .get("cases")
            .expect("cases field")
            .as_array()
            .expect("browser cases")
        {
            let state: quartz_protocol::browser::BrowserStateRequest =
                serde_json::from_value(vector.get("expected").expect("expected field").clone())
                    .expect("decode extension state");
            let snapshot = browser_snapshot(state);
            let window = snapshot.window_id.map(|id| {
                serde_json::json!({
                    "id": id,
                    "state": match snapshot.window_state.expect("window state") {
                        BrowserWindowState::Normal => "normal",
                        BrowserWindowState::Maximized => "maximized",
                        BrowserWindowState::Minimized => "minimized",
                        BrowserWindowState::Fullscreen => "fullscreen",
                    },
                })
            });
            let tab = snapshot.tab.map(|tab| {
                serde_json::json!({
                    "id": tab.id,
                    "domain": tab.domain,
                    "title": tab.title.text(),
                    "title_status": match tab.title.status() {
                        TitleStatus::Ok => "ok",
                        TitleStatus::Empty => "empty",
                        TitleStatus::Truncated => "truncated",
                        status => panic!("unexpected browser title status: {status:?}"),
                    },
                    "audible": tab.audible == BrowserAudible::Audible,
                })
            });
            let actual = serde_json::json!({
                "focused": snapshot.focus == BrowserFocus::Focused,
                "window": window,
                "tab": tab,
            });
            assert_eq!(
                &actual,
                vector.get("expected").expect("expected field"),
                "browser case {}",
                vector.get("name").expect("case name")
            );
        }
    }
}
