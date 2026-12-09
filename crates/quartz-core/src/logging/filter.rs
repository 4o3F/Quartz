use tracing_subscriber::EnvFilter;

pub(super) fn filter() -> EnvFilter {
    with_runtime_targets(
        EnvFilter::builder()
            .with_regex(false)
            .with_default_directive(tracing::Level::INFO.into())
            .from_env_lossy(),
    )
}

fn with_runtime_targets(filter: EnvFilter) -> EnvFilter {
    let original = filter.to_string();
    let original = original
        .split(',')
        .filter(|directive| {
            let target = directive.split(['[', '=']).next().unwrap_or_default();
            target != "quartz_mcp_audit" && !target.starts_with("quartz_mcp_audit::")
        })
        .collect::<Vec<_>>()
        .join(",");
    let mut inherited = String::new();
    for directive in original.split(',') {
        let end = directive.find(['[', '=']).unwrap_or(directive.len());
        let (target, selector) = directive.split_at(end);
        if target == "quartz" {
            for target in ["quartz_core", "quartz_data"] {
                inherited.push_str(&format!("{target}{selector},"));
            }
        } else if let Some(module) = target.strip_prefix("quartz::") {
            for target in ["quartz_core", "quartz_data"] {
                inherited.push_str(&format!("{target}::{module}{selector},"));
            }
        }
    }
    // Explicit directives for the new crate targets take precedence over inherited ones.
    inherited.push_str(&original);
    EnvFilter::builder()
        .with_regex(false)
        .parse_lossy(inherited)
        .add_directive("quartz_mcp_audit=info".parse().expect("audit directive"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directives(filter: &str) -> String {
        with_runtime_targets(EnvFilter::builder().with_regex(false).parse_lossy(filter)).to_string()
    }

    #[test]
    fn legacy_crate_and_module_levels_follow_the_moved_targets() {
        let filter = directives("warn,quartz=info,quartz::core::app=debug,quartz::query=trace");
        for directive in [
            "quartz_core=info",
            "quartz_data=info",
            "quartz_core::core::app=debug",
            "quartz_data::query=trace",
        ] {
            assert!(
                filter.split(',').any(|value| value == directive),
                "{filter}"
            );
        }
        assert_eq!(directives("info"), "quartz_mcp_audit=info,info");
    }

    #[test]
    fn mcp_audit_always_uses_info_level() {
        for input in [
            "off",
            "off,quartz_mcp_audit=off",
            "trace,quartz_mcp_audit=trace",
            "quartz_mcp_audit[request]=off",
        ] {
            let filter = directives(input);
            assert!(
                filter
                    .split(',')
                    .any(|value| value == "quartz_mcp_audit=info"),
                "{filter}"
            );
            assert!(!filter.contains("quartz_mcp_audit=off"), "{filter}");
            assert!(!filter.contains("quartz_mcp_audit=trace"), "{filter}");
            assert!(!filter.contains("quartz_mcp_audit["), "{filter}");
        }
    }

    #[test]
    fn explicit_new_targets_override_inherited_levels() {
        let filter = directives("quartz=debug,quartz_core=warn,quartz_data=error");
        assert!(filter.split(',').any(|value| value == "quartz_core=warn"));
        assert!(filter.split(',').any(|value| value == "quartz_data=error"));
        assert!(!filter.contains("quartz_core=debug"));
        assert!(!filter.contains("quartz_data=debug"));
    }

    #[test]
    fn span_selectors_and_windows_leaf_targets_are_preserved() {
        let filter = directives("quartz::core[work{first=1}]=trace");
        assert!(filter.contains("quartz_core::core[work{"), "{filter}");
        assert!(filter.contains("first=1"), "{filter}");
        for leaf in ["locale", "dpapi", "app_icon"] {
            let directive = format!("quartz::platform::windows::{leaf}=debug");
            let filter = directives(&directive);
            assert!(
                filter.split(',').any(|value| value == directive),
                "{filter}"
            );
            assert!(!filter.contains("quartz_core::os::"), "{filter}");
        }
    }
}
