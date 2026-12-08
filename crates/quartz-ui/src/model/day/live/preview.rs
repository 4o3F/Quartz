//! Construction of fixed day models for the preview gallery.
use super::*;

impl Day {
    /// Gives the shared preview fixture UTC identities for annotation and selection actions.
    pub(crate) fn into_preview_live(mut self, rankings: [Vec<RankRow>; 3]) -> Self {
        let start = self
            .date
            .at(0, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .expect("preview date has a UTC midnight")
            .timestamp()
            .as_millisecond();
        let bounds = UtcRange {
            start,
            end: start + 86_400_000,
        };
        let reference_range = self
            .activity_range()
            .map(|span| wire::query::ReferenceRange {
                start_utc_ms: start + i64::from(span.start().millis()),
                end_utc_ms: start + i64::from(span.end().millis()),
            });
        let app_ids = self
            .apps
            .iter()
            .enumerate()
            .map(|(index, app)| {
                (
                    app.id,
                    wire::query::ApplicationId(
                        i64::try_from(index + 1).expect("preview app index fits i64"),
                    ),
                )
            })
            .collect();
        let pending = self
            .states
            .iter()
            .filter(|state| matches!(state.kind, StateKind::Idle { .. } | StateKind::Locked))
            .map(|state| PendingAwaySpan {
                span: state.span,
                duration: state.span.duration(),
            })
            .collect();
        let [apps_ranking, documents_ranking, websites_ranking] = rankings;
        self.derived.lanes.sort_by_key(|lane| {
            apps_ranking
                .iter()
                .position(|row| row.key == crate::model::RankKey::App(lane.app))
        });
        self.source = DaySource::Live(Box::new(LiveDay {
            apps_ranking,
            documents_ranking,
            websites_ranking,
            ranking_truncated: false,
            timeline_truncated: false,
            app_ids,
            documents: BTreeMap::new(),
            reference_range,
            bounds,
            pending,
            switches_per_hour: 3,
            zone: jiff::tz::TimeZone::UTC,
        }));
        self
    }

    pub(crate) fn set_preview_rankings(&mut self, rankings: [Vec<RankRow>; 3]) {
        let [mut apps, mut documents, mut domains] = rankings;
        self.derived.lanes.sort_by_key(|lane| {
            apps.iter()
                .position(|row| row.key == crate::model::RankKey::App(lane.app))
        });
        apps.truncate(5);
        documents.truncate(5);
        domains.truncate(5);
        self.derived.rankings = crate::model::ranking::Rankings {
            apps,
            documents,
            domains,
            mixed: Vec::new(),
        };
    }

    pub(crate) fn set_preview_overview(
        &mut self,
        summary: DaySummary,
        categories: Vec<CategoryTotal>,
    ) {
        self.derived.summary = summary;
        self.derived.category_totals = categories;
        self.derived.hourly = (0..24)
            .map(|hour| {
                self.derived
                    .hourly
                    .iter()
                    .find(|bar| bar.hour == hour)
                    .cloned()
                    .unwrap_or(HourlyBar {
                        hour,
                        parts: Vec::new(),
                    })
            })
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RankingKind, fixture};

    #[test]
    fn injected_overview_is_read_from_the_normal_day_model() {
        let mut day = fixture::day(
            vec![
                fixture::segment(1, fixture::EDITOR, fixture::WORK, (9, 0), (10, 0)),
                fixture::segment(2, fixture::BROWSER, fixture::PLAY, (10, 0), (10, 30)),
            ],
            Vec::new(),
        );
        let track = day.main_track().to_vec();
        let summary = DaySummary {
            switches: 37,
            ..*day.summary()
        };
        let categories = day
            .category_totals()
            .iter()
            .take(1)
            .cloned()
            .collect::<Vec<_>>();
        day.set_preview_overview(summary, categories.clone());
        assert_eq!(*day.summary(), summary);
        assert_eq!(day.category_totals(), categories);
        assert_eq!(day.hourly().len(), 24);
        assert_eq!(day.hourly().first().expect("first hour").hour, 0);
        assert_eq!(day.hourly().last().expect("last hour").hour, 23);
        assert_eq!(day.main_track(), track);
    }

    #[test]
    fn injected_rankings_and_lanes_use_the_same_application_order() {
        let mut day = fixture::day(
            vec![
                fixture::segment(1, fixture::EDITOR, fixture::WORK, (9, 0), (10, 0)),
                fixture::segment(2, fixture::BROWSER, fixture::PLAY, (10, 0), (10, 30)),
            ],
            Vec::new(),
        );
        let mut apps = day.ranking(RankingKind::Apps).to_vec();
        apps.reverse();
        let documents = day.ranking(RankingKind::Documents).to_vec();
        let domains = day.ranking(RankingKind::Domains).to_vec();
        day.set_preview_rankings([apps.clone(), documents, domains]);
        assert_eq!(day.ranking(RankingKind::Apps), apps);
        let first = apps.first().expect("fixture application row");
        assert_eq!(
            crate::model::RankKey::App(day.lanes().first().expect("fixture lane").app),
            first.key
        );
        assert!(matches!(day.source(), DaySource::Fixture));
    }
}
