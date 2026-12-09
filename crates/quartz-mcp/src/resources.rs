use rmcp::{
    ErrorData,
    model::{ListResourcesResult, ReadResourceResult, Resource, ResourceContents},
};

const DOCS: [(&str, &str, &str); 6] = [
    (
        "quartz://docs/rule-format",
        "rule-format",
        include_str!("../../../docs/rules/rule-format.md"),
    ),
    (
        "quartz://docs/rsip-method",
        "rsip-method",
        include_str!("../../../docs/mcp/rsip-method.md"),
    ),
    (
        "quartz://docs/data-guide",
        "data-guide",
        include_str!("../../../docs/mcp/data-guide.md"),
    ),
    (
        "quartz://docs/selfreg-skill",
        "selfreg-skill",
        include_str!("../../../docs/mcp/skills/quartz-self-regulation/SKILL.md"),
    ),
    (
        "quartz://docs/selfreg-method",
        "selfreg-method",
        include_str!("../../../docs/mcp/skills/quartz-self-regulation/references/method.md"),
    ),
    (
        "quartz://docs/policy-design",
        "policy-design",
        include_str!("../../../docs/mcp/skills/quartz-self-regulation/references/policy-design.md"),
    ),
];
pub(crate) fn list() -> ListResourcesResult {
    ListResourcesResult::with_all_items(
        DOCS.iter()
            .map(|(uri, name, text)| {
                Resource::new(*uri, *name)
                    .with_mime_type("text/markdown")
                    .with_size(text.len() as u64)
            })
            .collect(),
    )
}
pub(crate) fn read(uri: &str) -> Result<ReadResourceResult, ErrorData> {
    let (_, _, text) = DOCS
        .iter()
        .find(|(id, _, _)| *id == uri)
        .ok_or_else(|| ErrorData::invalid_params("未知资源 URI", None))?;
    Ok(ReadResourceResult::new(vec![
        ResourceContents::text(*text, uri).with_mime_type("text/markdown"),
    ]))
}
