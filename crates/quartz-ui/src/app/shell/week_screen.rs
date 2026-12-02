//! State owned by the Week page, stored directly in the application shell.

#[cfg(feature = "preview")]
use std::time::Duration;

use crate::{
    format::{Arg, Formatter, Msg},
    model::{WeekLoadState, WeekPage},
};

/// Week page state stored directly in the application shell.
#[derive(Debug)]
pub(super) struct WeekScreen {
    pub(super) week: WeekPage,
}

impl WeekScreen {
    pub(super) fn new() -> Self {
        Self {
            week: WeekPage::new(),
        }
    }

    pub(super) fn subtitle(
        &self,
        formatter: &Formatter,
        #[cfg(feature = "preview")] is_preview: bool,
    ) -> Option<String> {
        let range = self
            .week
            .week_start()
            .zip(self.week.week_end_inclusive())
            .map(|(start, end)| formatter.week_range(start, end));
        range.map(|range| {
            let status = match self.week.state() {
                WeekLoadState::Loading => formatter.text(Msg::WeekCalculating),
                WeekLoadState::Ready(data) if data.is_empty() => formatter.text(Msg::WeekNoRecords),
                WeekLoadState::Ready(data) => formatter.text_with(
                    Msg::WeekTotal,
                    &[Arg::Duration.with(&formatter.duration(data.total_active))],
                ),
                WeekLoadState::Failed(_) => {
                    #[cfg(feature = "preview")]
                    if is_preview {
                        return format!(
                            "{range} · {}",
                            formatter.text_with(
                                Msg::WeekTotal,
                                &[Arg::Duration.with(
                                    &formatter.duration(Duration::from_secs((32 * 60 + 3) * 60))
                                )]
                            )
                        );
                    }
                    String::new()
                }
            };
            if status.is_empty() {
                range
            } else {
                format!("{range} · {status}")
            }
        })
    }
}
