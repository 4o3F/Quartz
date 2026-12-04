//! Encoded JSON measurement and deterministic response truncation.

use quartz_schema::query::{QueryDayResponse, QueryRangeResponse};
use serde::Serialize;

/// Counts encoded bytes without retaining a serialized copy.
#[derive(Debug, Default)]
pub struct JsonBytes(usize);
impl JsonBytes {
    /// Measures the encoded JSON length without retaining the serialized bytes.
    pub fn measure(value: &impl Serialize) -> Result<usize, serde_json::Error> {
        let mut writer = Self::default();
        serde_json::to_writer(&mut writer, value)?;
        Ok(writer.0)
    }
}
impl std::io::Write for JsonBytes {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len())
            .ok_or_else(|| std::io::Error::other("encoded JSON size overflow"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn fit_single_list<R, T>(
    mut response: R,
    max_bytes: usize,
    list: impl Fn(&mut R) -> &mut Vec<T>,
    set_truncated: impl Fn(&mut R),
) -> Result<R, serde_json::Error>
where
    R: Serialize,
    T: Serialize,
{
    if JsonBytes::measure(&response)? <= max_bytes {
        return Ok(response);
    }
    let items = std::mem::take(list(&mut response));
    set_truncated(&mut response);
    let mut used = JsonBytes::measure(&response)?;
    if used <= max_bytes {
        let mut kept = Vec::new();
        for item in items {
            let item_bytes = JsonBytes::measure(&item)? + 1;
            if used.saturating_add(item_bytes) > max_bytes {
                break;
            }
            used += item_bytes;
            kept.push(item);
        }
        *list(&mut response) = kept;
    }
    Ok(response)
}

pub(crate) fn fit_two_lists<R, A, B>(
    mut response: R,
    max_bytes: usize,
    first: impl Fn(&mut R) -> &mut Vec<A>,
    second: impl Fn(&mut R) -> &mut Vec<B>,
    set_truncated: impl Fn(&mut R),
) -> Result<R, serde_json::Error>
where
    R: Serialize,
    A: Serialize,
    B: Serialize,
{
    if JsonBytes::measure(&response)? <= max_bytes {
        return Ok(response);
    }
    set_truncated(&mut response);
    loop {
        if JsonBytes::measure(&response)? <= max_bytes {
            return Ok(response);
        }
        let first_len = first(&mut response).len();
        let second_len = second(&mut response).len();
        if first_len == 0 && second_len == 0 {
            return Ok(response);
        }
        if first_len >= second_len {
            let target = if first_len > second_len {
                second_len
            } else {
                first_len / 2
            };
            let removed = first(&mut response).split_off(target);
            let mut used = JsonBytes::measure(&response)?;
            if used <= max_bytes {
                let mut extra = Vec::new();
                for item in removed {
                    let item_bytes = JsonBytes::measure(&item)? + 1;
                    if used.saturating_add(item_bytes) > max_bytes {
                        break;
                    }
                    used += item_bytes;
                    extra.push(item);
                }
                first(&mut response).extend(extra);
                while JsonBytes::measure(&response)? > max_bytes {
                    if first(&mut response).pop().is_none() {
                        break;
                    }
                }
                return Ok(response);
            }
        } else {
            let target = first_len;
            let removed = second(&mut response).split_off(target);
            let mut used = JsonBytes::measure(&response)?;
            if used <= max_bytes {
                let mut extra = Vec::new();
                for item in removed {
                    let item_bytes = JsonBytes::measure(&item)? + 1;
                    if used.saturating_add(item_bytes) > max_bytes {
                        break;
                    }
                    used += item_bytes;
                    extra.push(item);
                }
                second(&mut response).extend(extra);
                while JsonBytes::measure(&response)? > max_bytes {
                    if second(&mut response).pop().is_none() {
                        break;
                    }
                }
                return Ok(response);
            }
        }
    }
}

pub(crate) fn fit_day_response(
    mut response: QueryDayResponse,
    max_bytes: usize,
) -> Result<QueryDayResponse, serde_json::Error> {
    enum DayList {
        Applications,
        Documents,
        Websites,
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum FitOutcome {
        Fits,
        TooLarge,
    }
    fn trim_to_fit<R, T>(
        response: &mut R,
        max_bytes: usize,
        target: usize,
        list: impl Fn(&mut R) -> &mut Vec<T>,
    ) -> Result<FitOutcome, serde_json::Error>
    where
        R: Serialize,
        T: Serialize,
    {
        let removed = list(response).split_off(target);
        let mut used = JsonBytes::measure(response)?;
        if used > max_bytes {
            return Ok(FitOutcome::TooLarge);
        }
        let mut extra = Vec::new();
        for item in removed {
            let item_bytes = JsonBytes::measure(&item)? + 1;
            if used.saturating_add(item_bytes) > max_bytes {
                break;
            }
            used += item_bytes;
            extra.push(item);
        }
        list(response).extend(extra);
        while JsonBytes::measure(response)? > max_bytes {
            if list(response).pop().is_none() {
                break;
            }
        }
        Ok(FitOutcome::Fits)
    }

    if JsonBytes::measure(&response)? <= max_bytes {
        return Ok(response);
    }
    response.truncated = true;
    loop {
        if JsonBytes::measure(&response)? <= max_bytes {
            return Ok(response);
        }
        let app_len = response.applications.len();
        let doc_len = response.documents.len();
        let web_len = response.websites.len();
        let max_len = app_len.max(doc_len).max(web_len);
        if max_len == 0 {
            return Ok(response);
        }
        let (longest, second_len) = if app_len == max_len {
            (DayList::Applications, doc_len.max(web_len))
        } else if doc_len == max_len {
            (DayList::Documents, app_len.max(web_len))
        } else {
            (DayList::Websites, app_len.max(doc_len))
        };
        let target = if max_len > second_len {
            second_len
        } else {
            max_len / 2
        };
        let outcome = match longest {
            DayList::Applications => {
                trim_to_fit(&mut response, max_bytes, target, |r| &mut r.applications)?
            }
            DayList::Documents => {
                trim_to_fit(&mut response, max_bytes, target, |r| &mut r.documents)?
            }
            DayList::Websites => {
                trim_to_fit(&mut response, max_bytes, target, |r| &mut r.websites)?
            }
        };
        if outcome == FitOutcome::Fits {
            return Ok(response);
        }
    }
}

pub(crate) fn fit_range_response(
    mut response: QueryRangeResponse,
    max_bytes: usize,
) -> Result<QueryRangeResponse, serde_json::Error> {
    if JsonBytes::measure(&response)? <= max_bytes {
        return Ok(response);
    }
    response.truncated = true;
    let mut max_len = response
        .buckets
        .iter()
        .map(|bucket| bucket.groups.len())
        .max()
        .unwrap_or(0);
    while max_len > 0 {
        let next_cap = max_len / 2;
        let mut saved = Vec::new();
        for (index, bucket) in response.buckets.iter_mut().enumerate() {
            if bucket.groups.len() > next_cap {
                saved.push((index, bucket.groups.split_off(next_cap)));
            }
        }
        let mut used = JsonBytes::measure(&response)?;
        if used <= max_bytes {
            'restore: for (index, groups) in saved {
                for group in groups {
                    let bytes = JsonBytes::measure(&group)? + 1;
                    if used.saturating_add(bytes) > max_bytes {
                        break 'restore;
                    }
                    used += bytes;
                    response
                        .buckets
                        .get_mut(index)
                        .expect("saved groups retain their original bucket index")
                        .groups
                        .push(group);
                }
            }
            return Ok(response);
        }
        max_len = next_cap;
    }
    fit_single_list(
        response,
        max_bytes,
        |r| &mut r.buckets,
        |r| r.truncated = true,
    )
}

pub(crate) fn fit_preview_response(
    mut response: quartz_schema::rules::RulesPreviewResponse,
    max_bytes: usize,
) -> Result<quartz_schema::rules::RulesPreviewResponse, serde_json::Error> {
    if JsonBytes::measure(&response)? <= max_bytes {
        return Ok(response);
    }
    let samples = std::mem::take(&mut response.samples);
    response.samples_truncated = true;
    let mut used = JsonBytes::measure(&response)?;
    if used <= max_bytes {
        for sample in samples {
            let sample_bytes = JsonBytes::measure(&sample)? + 1;
            if used.saturating_add(sample_bytes) > max_bytes {
                break;
            }
            used += sample_bytes;
            response.samples.push(sample);
        }
    } else {
        let rules = std::mem::take(&mut response.rules);
        let mut used = JsonBytes::measure(&response)?;
        for rule in rules {
            let rule_bytes = JsonBytes::measure(&rule)? + 1;
            if used.saturating_add(rule_bytes) > max_bytes {
                break;
            }
            used += rule_bytes;
            response.rules.push(rule);
        }
    }
    Ok(response)
}

/// Incremental list accounting with the existing conservative separator allowance.
#[derive(Debug)]
pub(crate) struct ListBudget {
    used: usize,
    max: usize,
}
impl ListBudget {
    pub(crate) fn new(empty: &impl Serialize, max: usize) -> Result<Self, serde_json::Error> {
        Ok(Self {
            used: JsonBytes::measure(empty)?,
            max,
        })
    }
    pub(crate) fn push(&mut self, item: &impl Serialize) -> Result<bool, serde_json::Error> {
        let bytes = JsonBytes::measure(item)? + 1;
        if self.used.saturating_add(bytes) > self.max {
            return Ok(false);
        }
        self.used += bytes;
        Ok(true)
    }
}

/// Selects range-group prefixes from cached sizes before document references are retained.
pub(crate) fn fit_range_group_counts<T>(
    response: &mut QueryRangeResponse,
    groups: &[Vec<T>],
    group_bytes: impl Fn(&T) -> usize,
    max_bytes: usize,
) -> Result<Vec<usize>, serde_json::Error> {
    let mut counts: Vec<_> = groups.iter().map(Vec::len).collect();
    let size = |base: usize, counts: &[usize]| {
        base + groups
            .iter()
            .zip(counts)
            .map(|(groups, &count)| {
                groups.iter().take(count).map(&group_bytes).sum::<usize>() + count.saturating_sub(1)
            })
            .sum::<usize>()
    };
    let base = JsonBytes::measure(response)?;
    if size(base, &counts) > max_bytes {
        response.truncated = true;
        let base = JsonBytes::measure(response)?;
        let mut max_len = counts.iter().copied().max().unwrap_or(0);
        while max_len > 0 {
            let next_cap = max_len / 2;
            let previous = counts.clone();
            for count in &mut counts {
                *count = (*count).min(next_cap);
            }
            let mut used = size(base, &counts);
            if used <= max_bytes {
                'restore: for (groups, (&previous_count, count)) in
                    groups.iter().zip(previous.iter().zip(&mut counts))
                {
                    while *count < previous_count {
                        let group = groups
                            .get(*count)
                            .expect("saved count is within the original group list");
                        let bytes = group_bytes(group) + 1;
                        if used.saturating_add(bytes) > max_bytes {
                            break 'restore;
                        }
                        used += bytes;
                        *count += 1;
                    }
                }
                break;
            }
            max_len = next_cap;
        }
    }
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_budget_counts_escaped_utf8_and_conservative_separator() {
        let item = "时间\n\"";
        let empty = Vec::<String>::new();
        let bytes = serde_json::to_vec(&item).expect("item JSON").len();
        let mut budget = ListBudget::new(&empty, 2 + bytes + 1).expect("empty JSON");
        assert!(budget.push(&item).expect("exact budget"));
        assert!(!budget.push(&item).expect("exhausted budget"));
        let mut budget = ListBudget::new(&empty, 2 + bytes).expect("empty JSON");
        assert!(!budget.push(&item).expect("separator reserve"));
    }

    #[test]
    fn list_truncation_keeps_the_same_json_prefix_at_byte_boundaries() {
        #[derive(Serialize)]
        struct Page {
            items: Vec<String>,
            truncated: bool,
        }
        let page = Page {
            items: vec!["a".into(), "时间".into(), "c".into()],
            truncated: false,
        };
        let fitted =
            fit_single_list(page, 37, |p| &mut p.items, |p| p.truncated = true).expect("fit page");
        assert_eq!(
            serde_json::to_string(&fitted).expect("page JSON"),
            r#"{"items":["a"],"truncated":true}"#
        );
    }
}
