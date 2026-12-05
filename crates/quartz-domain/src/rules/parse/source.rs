use super::ParseRuleSetError;
use crate::rules::diagnostic::{Diagnostic, DiagnosticCode, SourceLocation};
use serde::{
    Deserialize,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use std::{collections::BTreeMap, fmt};
use toml::Spanned;

#[derive(Debug)]
enum Node {
    Table(BTreeMap<Spanned<String>, Spanned<Node>>),
    Array(Vec<Spanned<Node>>),
    Scalar(Value),
}
impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: de::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NodeVisitor;
        impl<'de> Visitor<'de> for NodeVisitor {
            type Value = Node;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a TOML value")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
                let mut table = BTreeMap::new();
                while let Some((key, value)) = map.next_entry()? {
                    table.insert(key, value);
                }
                Ok(Node::Table(table))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
                let mut array = Vec::new();
                while let Some(value) = seq.next_element()? {
                    array.push(value);
                }
                Ok(Node::Array(array))
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Node, E> {
                Ok(Node::Scalar(value.into()))
            }
            fn visit_string<E: de::Error>(self, value: String) -> Result<Node, E> {
                Ok(Node::Scalar(value.into()))
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Node, E> {
                Ok(Node::Scalar(value.into()))
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Node, E> {
                Ok(Node::Scalar(value.into()))
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Node, E> {
                Ok(Node::Scalar(Value::from(value)))
            }
        }
        deserializer.deserialize_any(NodeVisitor)
    }
}
struct SourceMap<'source> {
    file: &'source str,
    source: &'source str,
    locations: BTreeMap<String, SourceLocation>,
}
impl<'source> SourceMap<'source> {
    fn new(file: &'source str, source: &'source str) -> Self {
        Self {
            file,
            source,
            locations: BTreeMap::new(),
        }
    }
    fn flatten(&mut self, node: Spanned<Node>, path: &str) -> Value {
        self.locations.insert(
            path.into(),
            SourceLocation::new(self.file, self.source, node.span()),
        );
        match node.into_inner() {
            Node::Scalar(value) => value,
            Node::Array(array) => Value::Array(
                array
                    .into_iter()
                    .enumerate()
                    .map(|(i, node)| self.flatten(node, &format!("{path}[{i}]")))
                    .collect(),
            ),
            Node::Table(table) => Value::Object(
                table
                    .into_iter()
                    .map(|(key, value)| {
                        let child = if path.is_empty() {
                            key.get_ref().clone()
                        } else {
                            format!("{path}.{}", key.get_ref())
                        };
                        self.locations.insert(
                            format!("{child}#key"),
                            SourceLocation::new(self.file, self.source, key.span()),
                        );
                        (key.into_inner(), self.flatten(value, &child))
                    })
                    .collect(),
            ),
        }
    }
}

pub(super) fn parse_source(
    file: &str,
    source: &str,
) -> Result<(Value, BTreeMap<String, SourceLocation>), ParseRuleSetError> {
    let root: Spanned<Node> = match toml::from_str(source) {
        Ok(root) => root,
        Err(error) => {
            return Err(ParseRuleSetError::new(
                Diagnostic {
                    code: DiagnosticCode::Format,
                    set_key: file.into(),
                    path: "".into(),
                    // A parser error without a span is anchored at the source's beginning.
                    location: SourceLocation::new(file, source, error.span().unwrap_or(0..0)),
                    message: error.message().into(),
                },
                std::iter::empty(),
            ));
        }
    };
    let mut source_map = SourceMap::new(file, source);
    let root = source_map.flatten(root, "");
    Ok((root, source_map.locations))
}
