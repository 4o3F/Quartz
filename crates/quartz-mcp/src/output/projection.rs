use quartz_schema::{
    query::{DocumentRef, ReferenceRange, WorkEntity},
    settings::McpPrivacy,
};
use rmcp::{ErrorData, model::CallToolResult};
use serde::Serialize;
use serde_json::{Value, json};

use crate::tools::invalid;

use super::handles::{HANDLE_CAPACITY, HANDLE_PLACEHOLDER, Handles};

#[derive(Debug, Serialize)]
struct ResultBody<'a> {
    privacy: McpPrivacy,
    truncated: bool,
    returned_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_after: Option<&'a Value>,
    summary: &'a Value,
    items: Vec<&'a Value>,
}
#[derive(Debug)]
struct Row {
    value: Value,
    cursor: Option<Value>,
    document: Option<PendingDocument>,
}
#[derive(Debug)]
struct PendingDocument {
    reference: DocumentRef,
    range: ReferenceRange,
    nested: bool,
}
#[derive(Debug)]
pub(crate) struct Projection {
    pub(super) summary: Value,
    rows: Vec<Row>,
    pub(super) truncated: bool,
    pub(super) next: Option<Value>,
    pub(super) after: Option<Value>,
    pub(super) paginated: bool,
    pub(super) indivisible: bool,
}
impl Projection {
    pub(super) fn new(summary: Value) -> Self {
        Self {
            summary,
            rows: vec![],
            truncated: false,
            next: None,
            after: None,
            paginated: false,
            indivisible: false,
        }
    }
    pub(super) fn row(&mut self, value: Value) {
        self.rows.push(Row {
            value,
            cursor: None,
            document: None,
        });
    }
    pub(super) fn document_row(
        &mut self,
        mut value: Value,
        reference: &DocumentRef,
        range: Option<ReferenceRange>,
        nested: bool,
    ) {
        let document = range.map(|range| {
            if nested {
                value["entity"]["document_id"] = json!(HANDLE_PLACEHOLDER);
            } else {
                value["document_id"] = json!(HANDLE_PLACEHOLDER);
            }
            PendingDocument {
                reference: reference.clone(),
                range,
                nested,
            }
        });
        self.rows.push(Row {
            value,
            cursor: None,
            document,
        });
    }
    pub(super) fn work_row(
        &mut self,
        value: Value,
        entity: &WorkEntity,
        range: Option<ReferenceRange>,
    ) {
        if let WorkEntity::Document { document_ref, .. } = entity {
            self.document_row(value, document_ref, range, true);
        } else {
            self.row(value);
        }
    }
    pub(super) fn page_row(&mut self, value: Value, cursor: Value) {
        self.rows.push(Row {
            value,
            cursor: Some(cursor),
            document: None,
        });
    }
    pub(super) fn cap(&mut self, limit: usize) {
        if self.rows.len() > limit {
            self.rows.truncate(limit);
            self.truncated = true;
            if self.paginated {
                self.next = self
                    .rows
                    .last()
                    .and_then(|r| r.cursor.clone())
                    .or_else(|| self.after.clone());
            }
        }
    }
    pub(crate) fn finish(
        mut self,
        privacy: McpPrivacy,
        budget: usize,
        handles: &mut Handles,
    ) -> Result<CallToolResult, ErrorData> {
        let mut documents = 0;
        let limit = self
            .rows
            .iter()
            .position(|row| {
                documents += usize::from(row.document.is_some());
                documents > HANDLE_CAPACITY
            })
            .unwrap_or(self.rows.len());
        self.cap(limit);
        // Metadata below is encoded with a `null` summary placeholder; swap its size for the
        // real summary's. The placeholder is part of that encoding, so the subtraction cannot
        // underflow even when the summary is shorter than `null` (for example `{}`).
        let summary_bytes = wire_value_size(&self.summary)?;
        let placeholder_bytes = wire_value_size(&Value::Null)?;
        let mut items_bytes = 0;
        let mut retained = None;
        for count in 0..=self.rows.len() {
            if count > 0 {
                items_bytes += wire_value_size(&self.rows[count - 1].value)?;
                if count > 1 {
                    items_bytes += 2;
                }
            }
            if (self.indivisible && count < self.rows.len())
                || (self.paginated && count == 0 && !self.rows.is_empty())
            {
                continue;
            }
            let next = if self.paginated && count < self.rows.len() {
                self.rows[..count]
                    .last()
                    .and_then(|row| row.cursor.as_ref())
                    .or(self.after.as_ref())
            } else {
                self.next.as_ref()
            };
            let metadata = CallToolResult::structured(json!(ResultBody {
                privacy,
                truncated: self.truncated || count < self.rows.len(),
                returned_count: count,
                next_after: next,
                summary: &Value::Null,
                items: vec![],
            }));
            let size = serde_json::to_vec(&metadata)
                .map_err(|_| invalid("结果编码失败"))?
                .len()
                - placeholder_bytes
                + summary_bytes
                + items_bytes;
            if size <= budget {
                retained = Some(count);
            }
        }
        let retained = retained.ok_or_else(|| {
            if self.paginated && !self.rows.is_empty() {
                invalid("一条分页记录已超过 byte_budget，请提高预算")
            } else {
                invalid("完整结果超过 byte_budget，请提高预算或缩小查询范围")
            }
        })?;
        self.cap(retained);
        for row in &mut self.rows {
            if let Some(document) = &row.document {
                let id = handles
                    .insert(&document.reference, Some(document.range))
                    .ok_or_else(|| invalid("文档句柄签发失败"))?;
                if document.nested {
                    row.value["entity"]["document_id"] = json!(id);
                } else {
                    row.value["document_id"] = json!(id);
                }
            }
        }
        let body = ResultBody {
            privacy,
            truncated: self.truncated,
            returned_count: self.rows.len(),
            next_after: self.next.as_ref(),
            summary: &self.summary,
            items: self.rows.iter().map(|r| &r.value).collect(),
        };
        let result = CallToolResult::structured(json!(body));
        if serde_json::to_vec(&result)
            .map_err(|_| invalid("结果编码失败"))?
            .len()
            > budget
        {
            return Err(invalid(
                "完整结果超过 byte_budget，请提高预算或缩小查询范围",
            ));
        }
        Ok(result)
    }
}

fn wire_value_size(value: &Value) -> Result<usize, ErrorData> {
    let encoded = serde_json::to_string(value).map_err(|_| invalid("结果编码失败"))?;
    Ok(encoded.len() * 2
        + encoded
            .bytes()
            .filter(|&byte| matches!(byte, b'"' | b'\\'))
            .count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_budget_includes_final_result() {
        let mut p = Projection::new(json!({"total_minutes":123.45}));
        for _ in 0..100 {
            p.row(json!({"title":"x".repeat(100)}));
        }
        let result = p
            .finish(McpPrivacy::Detailed, 4096, &mut Handles::default())
            .expect("bounded");
        assert!(serde_json::to_vec(&result).expect("json").len() <= 4096);
        let v = result.structured_content.expect("structured");
        assert_eq!(v["truncated"], true);
        assert_eq!(v["summary"]["total_minutes"], json!(123.45));
    }

    #[test]
    fn byte_budget_counts_escaped_text_and_keeps_largest_prefix() {
        let mut p = Projection::new(json!({"summary":"引号\"、反斜杠\\、换行\n"}));
        for i in 0..1000 {
            p.row(json!({"id":i,"text":"中文\"\\\n".repeat(10)}));
        }
        let original: Vec<Value> = p.rows.iter().map(|row| row.value.clone()).collect();
        let summary = p.summary.clone();
        let result = p
            .finish(McpPrivacy::Detailed, 4096, &mut Handles::default())
            .expect("budget");
        assert!(serde_json::to_vec(&result).expect("json").len() <= 4096);
        let body = result.structured_content.expect("structured");
        let count = body["items"].as_array().expect("items").len();
        assert!(count > 0 && count < original.len());
        let next = CallToolResult::structured(json!({
            "privacy":"detailed","truncated":true,"returned_count":count+1,
            "summary":summary,"items":&original[..count+1],
        }));
        assert!(serde_json::to_vec(&next).expect("json").len() > 4096);
    }

    #[test]
    fn trimming_preserves_cursor() {
        let mut p = Projection::new(json!({"total_count":100}));
        p.paginated = true;
        p.next = Some(json!(100));
        p.after = Some(json!(0));
        for id in 1..=100 {
            p.page_row(
                json!({
                    "event_id":id,
                    "text":"x".repeat(100),
                }),
                json!(id),
            );
        }
        let result = p
            .finish(McpPrivacy::Detailed, 4096, &mut Handles::default())
            .expect("bounded")
            .structured_content
            .expect("structured");
        let last = result["items"]
            .as_array()
            .expect("items")
            .last()
            .expect("last");
        assert_eq!(result["next_after"], last["event_id"]);
        assert_eq!(result["summary"]["total_count"], 100);
    }

    #[test]
    fn rule_text_never_partial() {
        let mut p = Projection::new(json!({"text":"规则".repeat(5000)}));
        p.indivisible = true;
        assert!(
            p.finish(McpPrivacy::Detailed, 4096, &mut Handles::default())
                .is_err()
        );
    }
}
