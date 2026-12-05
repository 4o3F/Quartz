use super::AnnotationPanel;
use crate::{
    app::shell::pages::today::TodayScreen,
    model::AnnotationEditorEffect,
    request::{LoadDataError, RequestCoreError},
};
use gpui_kit::Context;
use quartz_schema as wire;

impl AnnotationPanel {
    pub(in crate::app::shell::pages::today) fn run_effect(
        &mut self,
        effect: AnnotationEditorEffect,
        link: Option<crate::link::Link>,
        cx: &mut Context<TodayScreen>,
    ) {
        match effect {
            AnnotationEditorEffect::None => {}
            AnnotationEditorEffect::Query {
                date,
                range,
                generation,
            } => {
                let Some(link) = link else {
                    self.apply_loaded(
                        generation,
                        date,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                    );
                    return;
                };
                let request = wire::annotations::QueryAnnotationsRequest {
                    start_utc_ms: range.start,
                    end_utc_ms: range.end,
                };
                cx.spawn(async move |this, cx| {
                    let result = link.query_annotations(request).await;
                    let _ = this.update(cx, |this, cx| {
                        this.state
                            .panels
                            .annotations
                            .apply_loaded(generation, date, result);
                        cx.notify();
                    });
                })
                .detach();
            }
            AnnotationEditorEffect::Create { request, date } => {
                let Some(link) = link else {
                    let _ = self.apply_write_finished(
                        date,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                        crate::model::PageVisibility::Hidden,
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.create_annotations(request).await.map(|_| ());
                    let _ = this.update(cx, |this, cx| {
                        let succeeded = result.is_ok();
                        let next = this.state.panels.annotations.apply_write_finished(
                            date,
                            result,
                            this.annotation_visibility(cx),
                        );
                        this.run_annotation_editor_effect(next, cx);
                        if succeeded && this.state.day.date() == date {
                            this.retry_day(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            AnnotationEditorEffect::Update { request, date } => {
                let Some(link) = link else {
                    let _ = self.apply_write_finished(
                        date,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                        crate::model::PageVisibility::Hidden,
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.update_annotations(request).await.map(|_| ());
                    let _ = this.update(cx, |this, cx| {
                        let succeeded = result.is_ok();
                        let next = this.state.panels.annotations.apply_write_finished(
                            date,
                            result,
                            this.annotation_visibility(cx),
                        );
                        this.run_annotation_editor_effect(next, cx);
                        if succeeded && this.state.day.date() == date {
                            this.retry_day(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            AnnotationEditorEffect::Delete { request, date } => {
                let Some(link) = link else {
                    let _ = self.apply_write_finished(
                        date,
                        Err(LoadDataError::from(RequestCoreError::Disconnected)),
                        crate::model::PageVisibility::Hidden,
                    );
                    return;
                };
                cx.spawn(async move |this, cx| {
                    let result = link.delete_annotations(request).await.map(|_| ());
                    let _ = this.update(cx, |this, cx| {
                        let succeeded = result.is_ok();
                        let next = this.state.panels.annotations.apply_write_finished(
                            date,
                            result,
                            this.annotation_visibility(cx),
                        );
                        this.run_annotation_editor_effect(next, cx);
                        if succeeded && this.state.day.date() == date {
                            this.retry_day(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }
}
