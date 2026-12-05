use crate::app::shell::preview::*;

impl WeekScreen {
    pub(in crate::app::shell) fn configure_week_preview(
        &mut self,
        today: wire::topic::LocalDate,
        first_weekday: jiff::civil::Weekday,
        categories: Option<&crate::model::CategoryCatalog>,
        cx: &gpui_kit::App,
    ) {
        let shell_formatter = self.context.env.read(cx).formatter;

        let WeekEffect::Query {
            week_start,
            generation,
            ..
        } = self.week.open(today, first_weekday)
        else {
            unreachable!("opening WeekPage emits Query");
        };
        let follow_up = self.week.apply_loaded(
            generation,
            week_start,
            today,
            Ok(fixture_week_range_response(week_start)),
            categories,
        );
        debug_assert_eq!(follow_up, WeekEffect::None);
        if let Some(data) = self.week.preview_data_mut() {
            let shares = [
                (Some(80), Some(6)),
                (Some(73), Some(9)),
                (None, None),
                (Some(84), Some(5)),
                (Some(41), Some(22)),
                (Some(76), Some(8)),
                (None, None),
            ];
            for (day, (focus, distraction)) in data.days.iter_mut().zip(shares) {
                day.focus_share = focus.map(|value| {
                    crate::model::Share::of(
                        std::time::Duration::from_secs(value),
                        std::time::Duration::from_secs(100),
                    )
                });
                day.distraction_share = distraction.map(|value| {
                    crate::model::Share::of(
                        std::time::Duration::from_secs(value),
                        std::time::Duration::from_secs(100),
                    )
                });
            }
            let mut order: Vec<usize> = (0..data.categories.len()).collect();
            order.sort_by_key(|index| {
                data.categories
                    .get(*index)
                    .map(|category| match &category.name {
                        crate::model::CategoryName::Builtin(
                            crate::model::BuiltinCategory::Development,
                        ) => 0,
                        crate::model::CategoryName::Builtin(
                            crate::model::BuiltinCategory::Learning,
                        ) => 1,
                        crate::model::CategoryName::Builtin(
                            crate::model::BuiltinCategory::Communication,
                        ) => 2,
                        crate::model::CategoryName::Builtin(
                            crate::model::BuiltinCategory::Entertainment,
                        ) => 3,
                        crate::model::CategoryName::Custom(_) => 4,
                        _ => 5,
                    })
            });
            let categories = order
                .iter()
                .filter_map(|index| data.categories.get(*index).cloned())
                .collect();
            for day in &mut data.days {
                for segment in &mut day.segments {
                    if let Some(index) = order.iter().position(|index| *index == segment.category) {
                        segment.category = index;
                    }
                }
                day.segments.sort_by_key(|segment| segment.category);
            }
            data.categories = categories;
            for category in &mut data.categories {
                if category.name == crate::model::CategoryName::Custom("浏览".into()) {
                    category.name = crate::model::CategoryName::Custom(
                        shell_formatter
                            .text(crate::format::preview::Msg::PreviewCategoryBrowsing.into()),
                    );
                }
            }
        }
    }

    pub(in crate::app::shell) fn configure_week_unavailable_preview(
        &mut self,
        today: wire::topic::LocalDate,
        first_weekday: jiff::civil::Weekday,
        empty: bool,
        categories: Option<&crate::model::CategoryCatalog>,
    ) {
        let _ = self.week.open(today, first_weekday);
        let effect = if empty {
            self.week.previous_week(today)
        } else {
            self.week.reload(today)
        };
        let WeekEffect::Query {
            week_start,
            generation,
            ..
        } = effect
        else {
            return;
        };
        let result = if empty {
            let mut response = fixture_week_range_response(week_start);
            response.buckets.clear();
            Ok(response)
        } else {
            Err(LoadDataError::from(
                crate::request::RequestCoreError::Timeout,
            ))
        };
        let _ = self
            .week
            .apply_loaded(generation, week_start, today, result, categories);
        if !empty {
            self.week
                .set_failure_total(std::time::Duration::from_secs((32 * 60 + 3) * 60));
        }
    }

    pub(in crate::app::shell) fn configure_week_loading_preview(
        &mut self,
        today: wire::topic::LocalDate,
        first_weekday: jiff::civil::Weekday,
    ) {
        let WeekEffect::Query { generation, .. } = self.week.open(today, first_weekday) else {
            unreachable!("opening WeekPage emits Query");
        };
        let _ = self.week.apply_progress(
            generation,
            QueryProgress {
                done: PREVIEW_WEEK_PROGRESS_DONE,
                total: PREVIEW_WEEK_PROGRESS_TOTAL,
            },
        );
    }
}

impl WeekScreen {
    pub(in crate::app::shell) fn preview_ready_week(
        &mut self,
        today: wire::topic::LocalDate,
        first_weekday: jiff::civil::Weekday,
        cx: &mut Context<Self>,
    ) {
        let categories = self.categories.clone();
        self.configure_week_preview(
            today,
            first_weekday,
            categories.read(cx).model().categories(),
            cx,
        );
        cx.notify();
    }
}

impl WeekScreen {
    pub(in crate::app::shell) fn preview_loading_week(
        &mut self,
        today: wire::topic::LocalDate,
        first_weekday: jiff::civil::Weekday,
        cx: &mut Context<Self>,
    ) {
        self.configure_week_loading_preview(today, first_weekday);
        cx.notify();
    }
}

impl WeekScreen {
    pub(in crate::app::shell) fn preview_unavailable_week(
        &mut self,
        state: PreviewState,
        today: wire::topic::LocalDate,
        first_weekday: jiff::civil::Weekday,
        cx: &mut Context<Self>,
    ) {
        let categories = self.categories.clone();
        self.configure_week_unavailable_preview(
            today,
            first_weekday,
            state == PreviewState::WeekEmpty,
            categories.read(cx).model().categories(),
        );
        cx.notify();
    }
}

impl WeekScreen {
    pub(in crate::app::shell) fn prepare_preview(
        &mut self,
        preview_scroll: Option<gpui_kit::ScrollHandle>,
        cx: &mut Context<Self>,
    ) {
        self.preview_scroll = preview_scroll;
        cx.notify();
    }
}
