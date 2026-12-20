//! Helpers shared by the Java and Kotlin tree-sitter adapters. The two
//! grammars use different node kinds for the same source construct; keeping
//! the value parsing (annotation arguments, string literals, doc comments)
//! here makes the language modules only deal with structure.

use tree_sitter::Node;

use crate::spring::{Arg, ArgPart};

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

/// Collects the ordered pieces of a Java annotation argument value together
/// with the flattened string/identifier views existing annotation readers use.
pub fn collect_arg_values(src: &str, node: Node<'_>, arg: &mut Arg) {
    collect_arg_value(src, node, arg, false);
}

/// Kotlin variant that also splits `"..."` / `"""..."""` templates into
/// ordered string and identifier pieces (`$NAME` / `${NAME}`).
pub fn collect_kotlin_arg_values(src: &str, node: Node<'_>, arg: &mut Arg) {
    collect_arg_value(src, node, arg, true);
}

fn collect_arg_value(src: &str, node: Node<'_>, arg: &mut Arg, kotlin: bool) {
    let mut current = Vec::new();
    collect_parts(src, node, arg, &mut current, kotlin);
    if !current.is_empty() {
        arg.values.push(current);
    }
}

fn collect_parts(
    src: &str,
    node: Node<'_>,
    arg: &mut Arg,
    current: &mut Vec<ArgPart>,
    kotlin: bool,
) {
    match node.kind() {
        "string_literal" | "multiline_string_literal" if kotlin => {
            let raw = text(src, node);
            let pieces = kotlin_string_pieces(raw);
            let has_ident = pieces.iter().any(|part| matches!(part, ArgPart::Ident(_)));
            let legacy = if has_ident {
                if raw.trim_start().starts_with("\"\"\"") {
                    without_quotes(raw).to_owned()
                } else {
                    string_value(raw)
                }
            } else {
                pieces
                    .iter()
                    .filter_map(|part| match part {
                        ArgPart::Str(s) => Some(s.as_str()),
                        ArgPart::Ident(_) => None,
                    })
                    .collect::<String>()
            };
            arg.strings.push(legacy);
            current.extend(pieces);
            return;
        }
        "string_literal" => {
            let s = string_value(text(src, node));
            arg.strings.push(s.clone());
            current.push(ArgPart::Str(s));
            return;
        }
        "identifier" => {
            let s = text(src, node).trim().to_owned();
            if !s.is_empty() {
                arg.idents.push(s.clone());
                current.push(ArgPart::Ident(vec![s]));
            }
            return;
        }
        "true" | "false" => {
            let s = node.kind().to_owned();
            arg.idents.push(s.clone());
            current.push(ArgPart::Ident(vec![s]));
            return;
        }
        "scoped_identifier" | "field_access" | "navigation_expression" | "qualified_identifier" => {
            let mut path = Vec::new();
            collect_ident_path(src, node, &mut path);
            if !path.is_empty() {
                arg.idents.extend(path.clone());
                current.push(ArgPart::Ident(path));
                return;
            }
        }
        "element_value_array_initializer" | "array_initializer" | "collection_literal" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                let mut element = Vec::new();
                collect_parts(src, child, arg, &mut element, kotlin);
                if !element.is_empty() {
                    arg.values.push(element);
                }
            }
            return;
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        collect_parts(src, child, arg, current, kotlin);
    }
}

fn collect_ident_path(src: &str, node: Node<'_>, out: &mut Vec<String>) {
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        match child.kind() {
            "identifier" => {
                let name = text(src, child).trim();
                if !name.is_empty() {
                    out.push(name.to_owned());
                }
            }
            "scoped_identifier" | "field_access" | "navigation_expression" | "qualified_identifier" => {
                collect_ident_path(src, child, out);
            }
            _ => {}
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident_part(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// Splits a Kotlin string literal into ordered literal/identifier pieces.
/// Supports `$NAME` and `${qualified.NAME}` while leaving malformed or
/// expression templates (`${'$'}`) as literal text.
fn kotlin_string_pieces(raw: &str) -> Vec<ArgPart> {
    let trimmed = raw.trim();
    let (inner, is_raw) = if let Some(rest) = trimmed.strip_prefix("\"\"\"") {
        (rest.strip_suffix("\"\"\"").unwrap_or(rest), true)
    } else if let Some(rest) = trimmed.strip_prefix('"') {
        (rest.strip_suffix('"').unwrap_or(rest), false)
    } else {
        (trimmed, false)
    };
    let chars: Vec<char> = inner.chars().collect();
    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && !is_raw {
            if let Some(&next) = chars.get(i + 1) {
                literal.push(match next {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                });
                i += 2;
            } else {
                literal.push('\\');
                i += 1;
            }
            continue;
        }
        if c == '$' && i + 1 < chars.len() {
            let (ident, next) = if chars[i + 1] == '{' {
                let mut j = i + 2;
                let mut body = String::new();
                while j < chars.len() && (is_ident_part(chars[j]) || chars[j] == '.') {
                    body.push(chars[j]);
                    j += 1;
                }
                if j < chars.len() && chars[j] == '}' {
                    let path: Vec<&str> = body.split('.').collect();
                    let valid = !path.is_empty()
                        && path.iter().all(|segment| {
                            segment.chars().next().is_some_and(is_ident_start)
                                && segment.chars().all(is_ident_part)
                        });
                    if valid {
                        (Some(path.into_iter().map(str::to_owned).collect::<Vec<_>>()), j + 1)
                    } else {
                        (None, i + 1)
                    }
                } else {
                    (None, i + 1)
                }
            } else if is_ident_start(chars[i + 1]) {
                let mut j = i + 1;
                let mut name = String::new();
                while j < chars.len() && is_ident_part(chars[j]) {
                    name.push(chars[j]);
                    j += 1;
                }
                (Some(vec![name]), j)
            } else {
                (None, i + 1)
            };
            if let Some(path) = ident {
                if !literal.is_empty() {
                    parts.push(ArgPart::Str(std::mem::take(&mut literal)));
                }
                parts.push(ArgPart::Ident(path));
                i = next;
                continue;
            }
        }
        literal.push(c);
        i += 1;
    }
    if !literal.is_empty() || parts.is_empty() {
        parts.push(ArgPart::Str(literal));
    }
    parts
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
