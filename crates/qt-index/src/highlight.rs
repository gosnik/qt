//! Offline style spans for a single editor snapshot. No index or disk access.
use crate::grammar::Grammar;
use std::{
    ops::Range,
    time::{Duration, Instant},
};
use tree_sitter::{Node, ParseOptions};

pub const MAX_BYTES: usize = 256 * 1024;
const MAX_SPANS: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Comment,
    String,
    Number,
    Keyword,
    Function,
    Type,
    Constant,
}

pub type Span = (Range<usize>, Role);

fn role(node: Node<'_>) -> Option<Role> {
    use Role::*;
    match node.kind() {
        "comment" | "line_comment" | "block_comment" => Some(Comment),
        "string" | "string_literal" | "raw_string_literal" | "char_literal" | "template_string"
        | "regex" | "system_lib_string" => Some(String),
        "number" | "number_literal" | "integer_literal" | "float_literal" => Some(Number),
        "true" | "false" | "null" | "nullptr" | "undefined" | "boolean_literal" => Some(Constant),
        "primitive_type"
        | "type_identifier"
        | "predefined_type"
        | "builtin_type"
        | "sized_type_specifier" => Some(Type),
        "identifier" | "field_identifier" | "property_identifier" | "namespace_identifier" => {
            let parent = node.parent()?;
            match parent.kind() {
                "function_item"
                | "function_signature_item"
                | "function_declaration"
                | "function_expression"
                | "function_declarator"
                | "method_definition"
                | "macro_invocation"
                | "macro_definition"
                | "generic_function" => Some(Function),
                "call_expression" if parent.child_by_field_name("function") == Some(node) => {
                    Some(Function)
                }
                "scoped_identifier"
                | "field_expression"
                | "member_expression"
                | "qualified_identifier"
                    if parent.parent().is_some_and(|p| {
                        p.kind() == "call_expression"
                            && p.child_by_field_name("function") == Some(parent)
                    }) && parent.named_child(parent.named_child_count().checked_sub(1)?)
                        == Some(node) =>
                {
                    Some(Function)
                }
                _ => None,
            }
        }
        // Anonymous alphabetic leaves are grammar literals (keywords), never
        // identifiers. Do not colour punctuation or recovery nodes.
        kind if !node.is_named() && kind.starts_with(|c: char| c.is_ascii_alphabetic()) => {
            Some(Keyword)
        }
        _ => None,
    }
}

/// Ordered, non-overlapping UTF-8 byte ranges. Discard an incomplete pass
/// rather than returning half a document after cancellation or budget expiry.
pub fn spans(grammar: Grammar, source: &str, cancelled: impl Fn() -> bool) -> Option<Vec<Span>> {
    if source.len() > MAX_BYTES || cancelled() {
        return None;
    }
    let start = Instant::now();
    let expired = || cancelled() || start.elapsed() > Duration::from_millis(250);
    let tree = parse(grammar, source, &expired)?;
    collect(&tree, source, 0..source.len(), expired)
}

// Keep full parser context across page boundaries. Parsing a substring can
// turn the middle of a comment or raw string into executable-looking code.
pub struct Snapshot {
    tree: tree_sitter::Tree,
    source: String,
}

impl Snapshot {
    pub const MAX_BYTES: usize = 1280 * 1024;
    pub const PAGE: usize = 64 * 1024;

    pub fn parse(grammar: Grammar, source: String, cancelled: impl Fn() -> bool) -> Option<Self> {
        if source.len() > Self::MAX_BYTES || cancelled() {
            return None;
        }
        let start = Instant::now();
        let expired = || cancelled() || start.elapsed() > Duration::from_millis(250);
        let tree = parse(grammar, &source, &expired)?;
        (!expired()).then_some(Self { tree, source })
    }

    /// Include half a page above and below. Return whole tokens at their
    /// original UTF-8 offsets even if the requested page splits a scalar.
    pub fn page(&self, page: usize, cancelled: impl Fn() -> bool) -> Option<Vec<Span>> {
        let start = page.checked_mul(Self::PAGE)?;
        if start > self.source.len() {
            return None;
        }
        let region = start.saturating_sub(Self::PAGE / 2)..start + Self::PAGE + Self::PAGE / 2;
        let at = Instant::now();
        collect(&self.tree, &self.source, region, || {
            cancelled() || at.elapsed() > Duration::from_millis(250)
        })
    }
}

fn parse(grammar: Grammar, source: &str, expired: &impl Fn() -> bool) -> Option<tree_sitter::Tree> {
    let mut parser = grammar.parser()?;
    let mut stop = |_: &tree_sitter::ParseState| expired();
    parser.parse_with_options(
        &mut |offset, _| source.as_bytes().get(offset..).unwrap_or_default(),
        None,
        Some(ParseOptions::new().progress_callback(&mut stop)),
    )
}

fn collect(
    tree: &tree_sitter::Tree,
    source: &str,
    region: Range<usize>,
    expired: impl Fn() -> bool,
) -> Option<Vec<Span>> {
    let mut cursor = tree.walk();
    let mut result = Vec::new();
    // Traverse iteratively even for deeply nested, partially typed input.
    loop {
        if expired() {
            return None;
        }
        let node = cursor.node();
        if node.start_byte() >= region.end {
            return Some(result);
        }
        if let Some(style) = role(node) {
            let bytes = node.byte_range();
            if !bytes.is_empty() && bytes.end > region.start {
                source.get(bytes.clone())?;
                if result.len() == MAX_SPANS {
                    return None;
                }
                result.push((bytes, style));
            }
        } else {
            let descend = if node.start_byte() >= region.start {
                cursor.goto_first_child()
            } else {
                cursor.goto_first_child_for_byte(region.start).is_some()
            };
            if descend {
                continue;
            }
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Some(result);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_keeps_enclosing_comment_and_distant_unicode_offsets() {
        let source = format!(
            "/* {} fn hidden() {{}} */\nfn café() {{}}",
            "界".repeat(100_000)
        );
        assert!(spans(Grammar::Rust, &source, || false).is_none());
        let snapshot = Snapshot::parse(Grammar::Rust, source.clone(), || false).unwrap();
        let first = snapshot.page(0, || false).unwrap();
        assert_eq!(first, [(0..source.find("*/").unwrap() + 2, Role::Comment)]);
        let last = snapshot
            .page(source.len() / Snapshot::PAGE, || false)
            .unwrap();
        assert_eq!(last[0], first[0]);
        assert!(
            last.iter()
                .any(|(r, role)| *role == Role::Function && &source[r.clone()] == "café")
        );
        assert!(snapshot.page(usize::MAX, || false).is_none());
        assert!(snapshot.page(0, || true).is_none());
    }

    #[test]
    fn windows_agree_with_whole_document_highlighting() {
        let source = format!("// {}\nfn café() {{ let x = 73; }}\n", "界".repeat(300)).repeat(220);
        let all = spans(Grammar::Rust, &source, || false).unwrap();
        let snapshot = Snapshot::parse(Grammar::Rust, source.clone(), || false).unwrap();
        for page in 0..source.len().div_ceil(Snapshot::PAGE) {
            let start = (page * Snapshot::PAGE).saturating_sub(Snapshot::PAGE / 2);
            let end = (page + 1) * Snapshot::PAGE + Snapshot::PAGE / 2;
            let expected: Vec<_> = all
                .iter()
                .filter(|(r, _)| r.start < end && r.end > start)
                .cloned()
                .collect();
            assert_eq!(snapshot.page(page, || false).unwrap(), expected);
        }
    }

    #[test]
    fn complete_tokens_keep_unicode_and_nested_comments_intact() {
        let source = "/* α /* β */ fn */\r\npub fn café() { let x = r#\"😀 // fn\"#; café(); }";
        let spans = spans(Grammar::Rust, source, || false).unwrap();
        assert!(spans.windows(2).all(|p| p[0].0.end <= p[1].0.start));
        let tokens: Vec<_> = spans.into_iter().map(|(r, s)| (&source[r], s)).collect();
        assert!(tokens.contains(&("/* α /* β */ fn */", Role::Comment)));
        assert!(tokens.contains(&("r#\"😀 // fn\"#", Role::String)));
        assert_eq!(
            tokens
                .iter()
                .filter(|t| **t == ("café", Role::Function))
                .count(),
            2
        );
    }

    #[test]
    fn highlights_incomplete_code_across_project_grammars() {
        for (grammar, text) in [
            (Grammar::TypeScript, "function next(x: number) { return 42;"),
            (Grammar::Tsx, "function next() { return <p>{42}</p>; }"),
            (Grammar::Cpp, "int next() { return 42; }"),
        ] {
            let tokens = spans(grammar, text, || false).unwrap();
            for (word, role) in [
                ("next", Role::Function),
                ("return", Role::Keyword),
                ("42", Role::Number),
            ] {
                assert!(
                    tokens
                        .iter()
                        .any(|(r, s)| *s == role && &text[r.clone()] == word),
                    "{grammar:?}: {tokens:?}"
                );
            }
        }
    }
}
