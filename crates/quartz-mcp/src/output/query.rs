use quartz_schema::{
    query::{
        CategoryEntity, QueryDayResponse, QueryRangeResponse, QueryTimelineResponse,
        RangeDimension, RangeEntity, ReferenceRange,
    },
    settings::McpPrivacy,
};
use serde_json::json;

use crate::tools::ToolCall;

use super::{
    common::{CategoryOutput, activity, app, category, work},
    detailed, minutes,
    projection::Projection,
};

pub(super) fn detail_reference_range(
    reference: Option<ReferenceRange>,
    call: &ToolCall,
    time_zone: &str,
    offset_minutes: i64,
) -> Option<ReferenceRange> {
    let reference = reference?;
    let end_date = crate::tools::date(call.body["end_date"].as_str()?).ok()?;
    let start_date = end_date.checked_add(jiff::Span::new().days(-7)).ok()?;
    let zone = jiff::tz::TimeZone::get(time_zone).ok()?;
    let boundary = |date: quartz_schema::topic::LocalDate| {
        Some(
            date.at(0, 0, 0, 0)
                .checked_add(jiff::Span::new().minutes(offset_minutes))
                .ok()?
                .to_zoned_datetime(zone.clone())
                .ok()?
                .timestamp()
                .as_millisecond(),
        )
    };
    (reference.start_utc_ms <= boundary(start_date)? && reference.end_utc_ms >= boundary(end_date)?)
        .then_some(reference)
}

pub(super) fn day(r: QueryDayResponse, call: &ToolCall, privacy: McpPrivacy) -> Projection {
    let m = r.metrics;
    let mut p = Projection::new(json!({
        "active_minutes":minutes(m.active_ms),
        "focus_ratio":m.focus_ratio,
        "distract_ratio":m.distract_ratio,
        "unclassified_minutes":minutes(m.unclassified_ms),
        "longest_focus_minutes":minutes(m.longest_focus_ms),
        "switches_per_hour":m.switches_per_hour,
        "application_count":r.applications.len(),
    }));
    p.truncated = r.truncated || r.applications.len() > call.top_n;
    let mut apps = r.applications;
    apps.sort_by_key(|a| std::cmp::Reverse(a.active_ms));
    for a in apps.into_iter().take(call.top_n) {
        p.row(json!({
            "kind":"app",
            "app":app(&a.app),
            "active_minutes":minutes(a.active_ms),
        }));
    }
    let mut totals = std::collections::BTreeMap::<String, (CategoryOutput, i64)>::new();
    for hour in &r.hours {
        for c in &hour.categories {
            let c_out = category(&c.category, privacy);
            let key = c_out.uuid.clone().unwrap_or_default();
            let row = totals.entry(key).or_insert((c_out, 0));
            row.1 += c.duration_ms;
        }
        if call.include_hours {
            p.row(json!({
                "kind":"hour",
                "start_utc_ms":hour.start_utc_ms,
                "end_utc_ms":hour.end_utc_ms,
                "local_start":hour.local_start,
                "categories":hour.categories.iter().map(|c| json!({"category":category(&c.category,privacy), "duration_minutes":minutes(c.duration_ms)})).collect::<Vec<_>>(),
            }));
        }
    }
    let mut categories: Vec<_> = totals.into_values().collect();
    categories.sort_by_key(|c| std::cmp::Reverse(c.1));
    p.truncated |= categories.len() > call.top_n;
    for (c, ms) in categories.into_iter().take(call.top_n) {
        p.row(json!({
            "kind":"category",
            "category":c,
            "duration_minutes":minutes(ms),
        }));
    }
    if detailed(privacy) {
        p.truncated |= r.documents.len() > call.top_n || r.websites.len() > call.top_n;
        let mut documents = r.documents;
        documents.sort_by_key(|d| std::cmp::Reverse(d.active_ms));
        for d in documents.into_iter().take(call.top_n) {
            p.document_row(
                json!({
                    "kind":"document",
                    "app_id":d.app,
                    "document":d.document,
                    "project":d.project,
                    "profile":d.profile,
                    "active_minutes":minutes(d.active_ms),
                }),
                &d.document_ref,
                r.reference_range,
                false,
            );
        }
        let mut websites = r.websites;
        websites.sort_by_key(|w| std::cmp::Reverse(w.active_ms));
        for w in websites.into_iter().take(call.top_n) {
            p.row(json!({
                "kind":"website",
                "domain":w.domain,
                "active_minutes":minutes(w.active_ms),
            }));
        }
    }
    p
}
pub(super) fn range(r: QueryRangeResponse, call: &ToolCall, privacy: McpPrivacy) -> Projection {
    let document_range = detail_reference_range(
        r.reference_range,
        call,
        &r.time_zone,
        r.day_start_offset_min,
    );
    let totals: Vec<_> = r
        .buckets
        .iter()
        .map(|b| {
            json!({
                "start_date":b.start_date,
                "end_date":b.end_date,
                "active_minutes":minutes(b.active_ms),
            })
        })
        .collect();
    let mut p = Projection::new(json!({
        "time_zone":r.time_zone,
        "day_start_offset_minutes":r.day_start_offset_min,
        "total_active_minutes":minutes(r.buckets.iter().map(|b|b.active_ms).sum()),
        "buckets":totals,
    }));
    p.truncated = r.truncated;
    for b in r.buckets {
        for dimension in [
            RangeDimension::Category,
            RangeDimension::App,
            RangeDimension::Document,
        ] {
            let mut groups: Vec<_> = b
                .groups
                .iter()
                .filter(|g| g.dimension == dimension)
                .collect();
            groups.sort_by_key(|g| std::cmp::Reverse(g.active_ms));
            if dimension == RangeDimension::Document && !detailed(privacy) {
                continue;
            }
            p.truncated |= groups.len() > call.top_n;
            for g in groups.into_iter().take(call.top_n) {
                let entity = match &g.entity {
                    RangeEntity::Category(CategoryEntity::Category { category: c }) => {
                        Some(json!(category(c, privacy)))
                    }
                    RangeEntity::Work(w) => work(w, privacy),
                };
                if let Some(entity) = entity {
                    let value = json!({
                        "start_date":b.start_date,
                        "dimension":dimension,
                        "entity":entity,
                        "active_minutes":minutes(g.active_ms),
                    });
                    match &g.entity {
                        RangeEntity::Work(w) => p.work_row(value, w, document_range),
                        RangeEntity::Category(_) => p.row(value),
                    }
                }
            }
        }
    }
    p
}
pub(super) fn timeline(r: QueryTimelineResponse, privacy: McpPrivacy) -> Projection {
    let mut p = Projection::new(json!({
        "segment_count":r.segments.len(),
        "core_truncated":r.truncated,
    }));
    let field = if r.truncated {
        "partial_duration_minutes"
    } else {
        "total_duration_minutes"
    };
    p.summary[field] = json!(minutes(r.segments.iter().map(|s| s.duration_ms).sum()));
    p.truncated = r.truncated;
    for s in r.segments {
        let mut row = json!({
            "start_utc_ms":s.start_utc_ms,
            "end_utc_ms":s.end_utc_ms,
            "duration_minutes":minutes(s.duration_ms),
            "activity":activity(&s.activity),
            "category":category(&s.category,privacy),
            "app":s.app.as_ref().map(app),
        });
        if detailed(privacy) {
            row["title"] = json!(s.title);
            row["domain"] = json!(s.domain);
            if let Some(e) = s.extraction {
                row["extraction"] = json!({
                    "document":e.document,
                    "project":e.project,
                    "profile":e.profile,
                    "dirty":e.dirty,
                    "normalized_title":e.normalized_title,
                    "status":e.status,
                });
            }
        }
        p.row(row);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools;

    #[test]
    fn document_range_uses_seven_logical_days_across_dst_and_offset() {
        for (end, start, end_at) in [
            ("2026-03-09", "2026-03-02T08:30:00Z", "2026-03-09T07:30:00Z"),
            ("2026-11-02", "2026-10-26T07:30:00Z", "2026-11-02T08:30:00Z"),
        ] {
            let call = tools::parse(
                "unclassified",
                json!({
                    "start_date":&start[..10],"end_date":end,"group_by":"document",
                }),
            )
            .expect("args");
            let reference = ReferenceRange {
                start_utc_ms: start
                    .parse::<jiff::Timestamp>()
                    .expect("start")
                    .as_millisecond(),
                end_utc_ms: end_at
                    .parse::<jiff::Timestamp>()
                    .expect("end")
                    .as_millisecond(),
            };
            assert_eq!(
                detail_reference_range(Some(reference), &call, "America/Los_Angeles", 30),
                Some(reference)
            );
            assert!(
                detail_reference_range(
                    Some(ReferenceRange {
                        start_utc_ms: reference.start_utc_ms + 1,
                        ..reference
                    }),
                    &call,
                    "America/Los_Angeles",
                    30
                )
                .is_none()
            );
        }
    }
}
