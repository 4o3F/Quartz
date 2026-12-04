use super::*;

impl TimelineCanvas {
    pub(in crate::app::shell) fn sync_selection_inputs(
        &mut self,
        day: &crate::model::Day,
        now: Option<i64>,
        window: &mut Window,
        cx: &mut Context<TodayScreen>,
    ) {
        let Some(range) = self.current_selection(day, now) else {
            self.selection_inputs = None;
            return;
        };
        if self
            .selection_inputs
            .as_ref()
            .is_some_and(|inputs| inputs.range == range)
        {
            return;
        }
        let Some(ctx) = day.live_time_context() else {
            return;
        };
        let start_text = ctx.format_endpoint_hm(range.start, EndpointRole::Start);
        let end_text = ctx.format_endpoint_hm(range.end, EndpointRole::End);
        if let Some(inputs) = &mut self.selection_inputs {
            inputs.range = range;
            inputs.syncing = true;
            inputs
                .start
                .update(cx, |state, cx| state.set_value(start_text, window, cx));
            inputs
                .end
                .update(cx, |state, cx| state.set_value(end_text, window, cx));
            inputs.syncing = false;
            return;
        }
        let start = cx.new(|cx| InputState::new(window, cx));
        let end = cx.new(|cx| InputState::new(window, cx));
        start.update(cx, |state, cx| state.set_value(start_text, window, cx));
        end.update(cx, |state, cx| state.set_value(end_text, window, cx));
        for input in [&start, &end] {
            cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.update_selection_times(cx);
                }
            })
            .detach();
        }
        self.selection_inputs = Some(SelectionInputs {
            start,
            end,
            range,
            syncing: false,
        });
    }

    pub(in crate::app::shell::pages::today) fn update_selection_times(
        &mut self,
        day: &crate::model::Day,
        now: Option<i64>,
        cx: &mut Context<TodayScreen>,
    ) {
        let Some(inputs) = &self.selection_inputs else {
            return;
        };
        if inputs.syncing {
            return;
        }
        let Some(ctx) = day.live_time_context() else {
            return;
        };
        let start_text = inputs.start.read(cx).value().to_string();
        let end_text = inputs.end.read(cx).value().to_string();
        if let Some(range) = edited_selection_range(&ctx, &start_text, &end_text, now)
            && range != inputs.range
        {
            self.selected_range = Some(range);
            self.range_select = None;
            if let Some(inputs) = &mut self.selection_inputs {
                inputs.range = range;
            }
        }
        cx.notify();
    }

    pub(in crate::app::shell::pages::today) fn sync_selection_summary(
        &mut self,
        day: &crate::model::Day,
        now: Option<i64>,
    ) {
        let range = self.current_selection(day, now);
        if range == self.selection_summary.as_ref().map(|summary| summary.range) {
            return;
        }
        self.selection_summary = range.and_then(|range| {
            let span = day.span_for_utc(range)?;
            let parts = day
                .category_totals()
                .iter()
                .filter_map(|total| {
                    let duration: std::time::Duration = day
                        .main_track()
                        .iter()
                        .filter_map(|block| {
                            if let MainBlock::Active {
                                category,
                                span: block_span,
                            } = block
                            {
                                (*category == total.category).then(|| block_span.overlap(span))
                            } else {
                                None
                            }
                        })
                        .sum();
                    (!duration.is_zero())
                        .then(|| (day.category(total.category).name.clone(), duration))
                })
                .collect();
            Some(SelectionSummary { range, parts })
        });
    }
}
