//! `tree-sitter-java` → `FileModel`. Only structure is recovered here:
//! classes/types, fields, methods, parameters, annotations and docs. Route
//! and schema semantics remain in `spring` / `scan`.

use tree_sitter::{Node, Parser};

use super::common::{
    collect_arg_values, direct_children, doc_comment, first_descendant, first_direct,
    raw_string_value, simple_name, text, trimmed,
};
use crate::spring::{Ann, Arg, Class, Field, FileModel, Method, Param};

pub fn parse(src: &str) -> FileModel {
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_java::LANGUAGE.into())
        .is_err()
    {
        return FileModel::default();
    }
    let Some(tree) = parser.parse(src, None) else {
        return FileModel::default();
    };
    let root = tree.root_node();
    let mut model = FileModel::default();
    let mut pending_doc: Option<String> = None;
    let mut cursor = root.walk();
    for child in root.named_children(&mut cursor) {
        match child.kind() {
            "package_declaration" => {
                model.package = declaration_body(src, child, "package");
                pending_doc = None;
            }
            "import_declaration" => {
                if let Some(import) = import_name(src, child) {
                    model.imports.push(import);
                }
                pending_doc = None;
            }
            "block_comment" | "line_comment" => {
                if let Some(doc) = doc_comment(text(src, child)) {
                    pending_doc = Some(doc);
                }
            }
            kind if is_type_decl(kind) => {
                if let Some(mut class) =
                    type_decl(src, child, pending_doc.take().unwrap_or_default())
                {
                    let owner = class.name.clone();
                    let children = std::mem::take(&mut class.nested);
                    model.classes.push(class);
                    flatten(&mut model.classes, children, &owner);
                }
            }
            _ => pending_doc = None,
        }
    }
    model
}

fn flatten(out: &mut Vec<Class>, nested: Vec<Class>, owner: &str) {
    for mut class in nested {
        let deeper = std::mem::take(&mut class.nested);
        class.outer = owner.to_owned();
        let qualified = format!("{owner}::{}", class.name);
        out.push(class);
        flatten(out, deeper, &qualified);
    }
}

fn is_type_decl(kind: &str) -> bool {
    matches!(
        kind,
        "class_declaration"
            | "interface_declaration"
            | "record_declaration"
            | "annotation_type_declaration"
    )
}

fn declaration_body(src: &str, node: Node<'_>, keyword: &str) -> String {
    let raw = text(src, node).trim();
    let body = raw.strip_prefix(keyword).unwrap_or(raw).trim();
    body.trim_end_matches(';').trim().to_owned()
}

fn import_name(src: &str, node: Node<'_>) -> Option<String> {
    let mut raw = declaration_body(src, node, "import");
    if raw == "static" {
        raw.clear();
    } else if let Some(rest) = raw.strip_prefix("static")
        && rest.chars().next().is_some_and(char::is_whitespace)
    {
        raw = rest.trim().to_owned();
    }
    let raw = raw.trim();
    (!raw.is_empty()).then(|| raw.to_owned())
}

fn type_decl(src: &str, node: Node<'_>, doc: String) -> Option<Class> {
    let name = node
        .child_by_field_name("name")
        .or_else(|| first_direct(node, &["identifier"]))
        .map(|node| trimmed(src, node).to_owned())?;
    if name.is_empty() {
        return None;
    }
    let mut class = Class {
        name,
        type_params: type_parameters(src, node),
        anns: annotations(src, node),
        doc,
        ..Class::default()
    };
    if let Some(parameters) = node
        .child_by_field_name("parameters")
        .or_else(|| first_direct(node, &["formal_parameters"]))
    {
        for child in named_children(parameters) {
            if matches!(child.kind(), "formal_parameter" | "spread_parameter")
                && let Some(field) = record_component(src, child)
            {
                class.fields.push(field);
            }
        }
    }
    if let Some(body) = first_direct(
        node,
        &[
            "class_body",
            "interface_body",
            "enum_body",
            "annotation_type_body",
        ],
    ) {
        parse_body(src, body, &mut class);
    }
    Some(class)
}

fn record_component(src: &str, node: Node<'_>) -> Option<Field> {
    let name = component_name(src, node)?;
    let ty = node
        .child_by_field_name("type")
        .map(|node| trimmed(src, node).to_owned())
        .filter(|ty| !ty.is_empty())
        .or_else(|| {
            let raw = type_before_name(src, node, name.as_str())?;
            (!raw.is_empty()).then_some(raw)
        })?;
    Some(Field {
        name,
        ty,
        anns: annotations(src, node),
        doc: String::new(),
        value: None,
    })
}

fn parse_body(src: &str, body: Node<'_>, class: &mut Class) {
    let mut pending_doc: Option<String> = None;
    for child in named_children(body) {
        match child.kind() {
            "block_comment" | "line_comment" => {
                if let Some(doc) = doc_comment(text(src, child)) {
                    pending_doc = Some(doc);
                }
            }
            "field_declaration" | "constant_declaration" => {
                let doc = pending_doc.take().unwrap_or_default();
                class.fields.extend(field_decl(src, child, doc));
            }
            "method_declaration" => {
                let doc = pending_doc.take().unwrap_or_default();
                if let Some(method) = method_decl(src, child, doc) {
                    class.methods.push(method);
                }
            }
            kind if is_type_decl(kind) => {
                let doc = pending_doc.take().unwrap_or_default();
                if let Some(inner) = type_decl(src, child, doc) {
                    class.nested.push(inner);
                }
            }
            _ => pending_doc = None,
        }
    }
}

fn field_decl(src: &str, node: Node<'_>, doc: String) -> Vec<Field> {
    let Some(ty_node) = node.child_by_field_name("type") else {
        return Vec::new();
    };
    let ty = trimmed(src, ty_node).to_owned();
    if ty.is_empty() {
        return Vec::new();
    }
    let anns = annotations(src, node);
    let mut out = Vec::new();
    for declarator in direct_children(node, "variable_declarator") {
        let Some(name) = declarator.child_by_field_name("name") else {
            continue;
        };
        let name = trimmed(src, name).to_owned();
        if name.is_empty() {
            continue;
        }
        let value = declarator
            .child_by_field_name("value")
            .and_then(|value| initializer_expr(src, value));
        out.push(Field {
            name,
            ty: ty.clone(),
            anns: anns.clone(),
            doc: doc.clone(),
            value,
        });
    }
    out
}

fn initializer_expr(src: &str, node: Node<'_>) -> Option<String> {
    let raw = text(src, node);
    if node.kind() == "string_literal" {
        return Some(raw_string_value(raw));
    }
    let expr = raw.trim();
    if expr.is_empty() {
        return None;
    }
    let foldable = expr.contains('+')
        || expr
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '"' | ' '));
    foldable.then(|| expr.to_owned())
}

fn method_decl(src: &str, node: Node<'_>, doc: String) -> Option<Method> {
    let name_node = node
        .child_by_field_name("name")
        .or_else(|| first_direct(node, &["identifier"]))?;
    let name = trimmed(src, name_node).to_owned();
    if name.is_empty() {
        return None;
    }
    let ret = node
        .child_by_field_name("type")
        .map(|node| trimmed(src, node).to_owned())
        .unwrap_or_default();
    let params = node
        .child_by_field_name("parameters")
        .or_else(|| first_direct(node, &["formal_parameters"]))
        .map(|node| formal_parameters(src, node))
        .unwrap_or_default();
    Some(Method {
        name,
        anns: annotations(src, node),
        ret,
        params,
        doc,
        at: name_node.start_byte(),
    })
}

fn formal_parameters(src: &str, node: Node<'_>) -> Vec<Param> {
    let mut out = Vec::new();
    for child in named_children(node) {
        if !matches!(child.kind(), "formal_parameter" | "spread_parameter") {
            continue;
        }
        let anns = annotations(src, child);
        let Some(name_node) = child
            .child_by_field_name("name")
            .or_else(|| last_direct_identifier(child))
        else {
            continue;
        };
        let name = trimmed(src, name_node).to_owned();
        if name.is_empty() {
            continue;
        }
        let ty = child
            .child_by_field_name("type")
            .map(|node| trimmed(src, node).to_owned())
            .or_else(|| type_before_name(src, child, &name))
            .unwrap_or_default();
        if ty.is_empty() {
            continue;
        }
        out.push(Param {
            name,
            ty,
            anns,
            doc: String::new(),
        });
    }
    out
}

fn component_name(src: &str, node: Node<'_>) -> Option<String> {
    node.child_by_field_name("name")
        .or_else(|| last_direct_identifier(node))
        .map(|node| trimmed(src, node).to_owned())
        .filter(|name| !name.is_empty())
}

fn last_direct_identifier(node: Node<'_>) -> Option<Node<'_>> {
    named_children(node)
        .into_iter()
        .rfind(|child| child.kind() == "identifier")
}

/// Best-effort type text for grammar nodes without a `type` field (spread
/// parameters, receiver-style forms): the span of direct non-modifier,
/// non-name named children.
fn type_before_name(src: &str, node: Node<'_>, name: &str) -> Option<String> {
    let children: Vec<Node<'_>> = named_children(node)
        .into_iter()
        .filter(|child| {
            child.kind() != "modifiers"
                && child.kind() != "variable_declarator"
                && !(child.kind() == "identifier" && trimmed(src, *child) == name)
        })
        .collect();
    let first = children.iter().min_by_key(|node| node.start_byte())?;
    let last = children.iter().max_by_key(|node| node.end_byte())?;
    let raw = src
        .get(first.start_byte()..last.end_byte())
        .unwrap_or("")
        .trim();
    (!raw.is_empty()).then(|| raw.to_owned())
}

fn type_parameters(src: &str, node: Node<'_>) -> Vec<String> {
    let Some(list) = first_direct(node, &["type_parameters"]) else {
        return Vec::new();
    };
    direct_children(list, "type_parameter")
        .into_iter()
        .filter_map(|param| {
            first_descendant(param, &["type_identifier", "identifier"])
                .map(|node| trimmed(src, node).to_owned())
                .filter(|name| !name.is_empty())
        })
        .collect()
}

fn annotations(src: &str, node: Node<'_>) -> Vec<Ann> {
    let Some(modifiers) = first_direct(node, &["modifiers"]) else {
        return Vec::new();
    };
    named_children(modifiers)
        .into_iter()
        .filter(|child| matches!(child.kind(), "annotation" | "marker_annotation"))
        .filter_map(|child| annotation(src, child))
        .collect()
}

fn annotation(src: &str, node: Node<'_>) -> Option<Ann> {
    let mut name = None;
    let mut args = Vec::new();
    for child in named_children(node) {
        match child.kind() {
            "annotation_argument_list" => args = annotation_args(src, child),
            "identifier" | "scoped_identifier" if name.is_none() => {
                name = Some(simple_name(text(src, child)));
            }
            _ => {}
        }
    }
    let name = name.or_else(|| {
        first_descendant(node, &["identifier", "scoped_identifier"])
            .map(|child| simple_name(text(src, child)))
    })?;
    if name.is_empty() {
        return None;
    }
    Some(Ann {
        name,
        args,
        at: node.start_byte(),
    })
}

fn annotation_args(src: &str, list: Node<'_>) -> Vec<Arg> {
    let mut out = Vec::new();
    for child in named_children(list) {
        if child.kind() == "element_value_pair" {
            let parts = named_children(child);
            let Some(key_node) = parts.first() else {
                continue;
            };
            let key = trimmed(src, *key_node).to_owned();
            let value = parts.get(1).copied();
            let mut arg = Arg {
                key,
                strings: Vec::new(),
                idents: Vec::new(),
            };
            if let Some(value) = value {
                collect_arg_values(src, value, &mut arg);
            }
            out.push(arg);
        } else {
            let mut arg = Arg {
                key: "value".to_owned(),
                strings: Vec::new(),
                idents: Vec::new(),
            };
            collect_arg_values(src, child, &mut arg);
            out.push(arg);
        }
    }
    out
}

fn named_children<'a>(node: Node<'a>) -> Vec<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spring::Language;

    #[test]
    fn parses_a_controller_shape() {
        let src = r#"
            package com.acme.pay;
            import com.acme.dto.*;
            /** Controller doc */
            @RestController
            @RequestMapping(value = {"/api/pay", "/pay"})
            public class PayController {
                private static final String PATH = "/list" + PREFIX;
                /** list wallets */
                @GetMapping(PATH)
                public Result<WalletDto> list(@RequestParam(value = "q", required = false) String q) { return null; }
            }
        "#;
        let model = parse(src);
        assert_eq!(model.package, "com.acme.pay");
        assert_eq!(model.imports, vec!["com.acme.dto.*"]);
        let class = &model.classes[0];
        assert_eq!(class.name, "PayController");
        assert_eq!(class.doc, "Controller doc");
        assert_eq!(class.fields[0].name, "PATH");
        assert_eq!(class.fields[0].value.as_deref(), Some("\"/list\" + PREFIX"));
        let method = &class.methods[0];
        assert_eq!(method.name, "list");
        assert_eq!(method.ret, "Result<WalletDto>");
        assert_eq!(method.doc, "list wallets");
        assert_eq!(method.params[0].name, "q");
        assert_eq!(method.params[0].ty, "String");
        let eps = crate::spring::endpoints(&model, src);
        assert_eq!(eps.len(), 2);
        assert_eq!(eps[0].at, class.methods[0].anns[0].at);
        assert_eq!(
            crate::spring::Language::from_path("A.java"),
            Some(Language::Java)
        );
    }

    #[test]
    fn nested_types_are_flattened_depth_first_with_their_outer_path() {
        let src = r#"
            public class Outer {
                public static class Middle {
                    public static class Request { private String id; }
                }
                private String name;
            }
        "#;
        let model = parse(src);
        let names: Vec<&str> = model
            .classes
            .iter()
            .map(|class| class.name.as_str())
            .collect();
        assert_eq!(names, vec!["Outer", "Middle", "Request"]);
        assert_eq!(model.classes[1].outer, "Outer");
        assert_eq!(model.classes[2].outer, "Outer::Middle");
        assert_eq!(model.classes[2].fields[0].name, "id");
        assert_eq!(
            model.classes[0].fields[0].name, "name",
            "nested declarations are not fields of the outer class"
        );
    }

    #[test]
    fn annotations_decode_arrays_and_escapes() {
        let src = r#"
            @RestController
            @RequestMapping({"/api/a", "/api/b"})
            public class EscapeController {
                @Operation(summary = "line\nnext")
                @GetMapping(value = {"/x", "/y"}, produces = "application/json")
                public String list() { return null; }
            }
        "#;
        let model = parse(src);
        let class = &model.classes[0];
        assert_eq!(class.anns[1].name, "RequestMapping");
        assert_eq!(class.anns[1].strings("value"), vec!["/api/a", "/api/b"]);
        let method = &class.methods[0];
        assert_eq!(method.anns[0].strings("summary"), vec!["line\nnext"]);
        assert_eq!(method.anns[1].strings("value"), vec!["/x", "/y"]);
        assert_eq!(method.anns[1].strings("produces"), vec!["application/json"]);
    }

    #[test]
    fn a_truncated_source_does_not_panic_and_keeps_what_parses() {
        let src = "package demo;\n@RestController\n@GetMapping(\"/ok\")\npublic class Broken {\n    @GetMapping(\"/partial\")\n    public String partial() { return null;\n";
        let model = parse(src);
        assert_eq!(model.package, "demo");
        // Recovery is grammar-dependent; the contract is best-effort output,
        // never a panic or an aborted scan.
        let _ = crate::spring::endpoints(&model, src);
    }
}
