//! Helpers shared by the Java and Kotlin tree-sitter adapters. The two
//! grammars use different node kinds for the same source construct; keeping
//! the value parsing (annotation arguments, string literals, doc comments)
//! here makes the language modules only deal with structure.

use tree_sitter::Node;

use crate::spring::Arg;

pub fn text<'a>(src: &'a str, node: Node<'_>) -> &'a str {
    src.get(node.byte_range()).unwrap_or("")
}

pub fn trimmed<'a>(src: &'a str, node: Node<'_>) -> &'a str {
    text(src, node).trim()
}

/// The simple name of a possibly qualified annotation type.
pub fn simple_name(raw: &str) -> String {
    raw.trim()
        .rsplit('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_owned()
}

/// `s` is the text between the quotes of a Java/Kotlin string literal.
/// Keeps the historical escape handling used by route strings and
/// `@Operation(summary = "…")` values.
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn without_quotes(raw: &str) -> &str {
    let raw = raw.trim();
    if let Some(inner) = raw.strip_prefix("\"\"\"") {
        return inner.strip_suffix("\"\"\"").unwrap_or(inner);
    }
    if let Some(inner) = raw.strip_prefix('"') {
        return inner.strip_suffix('"').unwrap_or(inner);
    }
    raw
}

/// Decoded string-literal value for annotation arguments and summaries.
pub fn string_value(raw: &str) -> String {
    unescape(without_quotes(raw))
}

/// Unquoted raw text for a constant initializer. The constant folder does its
/// own string-literal handling, so both `"x"` and `"x" + Y` keep the same
/// textual shape they had under the old lexer.
pub fn raw_string_value(raw: &str) -> String {
    without_quotes(raw).to_owned()
}

/// The text of a Javadoc/KDoc comment with the comment markers and leading
/// `*` characters stripped. Ordinary comments return `None`.
pub fn doc_comment(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with("/**") || trimmed.starts_with("/**/") || trimmed.starts_with("/***/") {
        return None;
    }
    let inner = trimmed.trim_start_matches("/**").trim_end_matches("*/");
    let mut lines: Vec<String> = Vec::new();
    for line in inner.lines() {
        lines.push(line.trim().trim_start_matches('*').trim().to_owned());
    }
    while lines.first().is_some_and(|line| line.is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    Some(lines.join("\n"))
}

/// Collects the string literals, identifier words and `true`/`false` words
/// below an annotation argument value. `Arg` keeps them separate because the
/// route logic looks up strings for paths and identifiers for constants and
/// request methods. String interpolation children stay part of the literal.
pub fn collect_arg_values(src: &str, node: Node<'_>, arg: &mut Arg) {
    match node.kind() {
        "string_literal" => {
            arg.strings.push(string_value(text(src, node)));
            return;
        }
        "identifier" => {
            arg.idents.push(text(src, node).trim().to_owned());
            return;
        }
        "true" | "false" => {
            arg.idents.push(node.kind().to_owned());
            return;
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_arg_values(src, child, arg);
    }
}

/// Direct named children of `node` with the given kind.
pub fn direct_children<'a>(node: Node<'a>, kind: &str) -> Vec<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| child.kind() == kind)
        .collect()
}

/// The first direct named child with one of the given kinds.
pub fn first_direct<'a>(node: Node<'a>, kinds: &[&str]) -> Option<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|child| kinds.contains(&child.kind()))
}

/// First named descendant (including `node` itself) with one of `kinds`.
pub fn first_descendant<'a>(node: Node<'a>, kinds: &[&str]) -> Option<Node<'a>> {
    if kinds.contains(&node.kind()) {
        return Some(node);
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if let Some(found) = first_descendant(child, kinds) {
            return Some(found);
        }
    }
    None
}
