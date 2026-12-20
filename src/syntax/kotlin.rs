//! `tree-sitter-kotlin-ng` → `FileModel`. Mirrors the Java adapter's output:
//! classes, DTO fields/properties, methods, parameters, annotations and docs.

use tree_sitter::{Node, Parser};

use super::common::{
    collect_kotlin_arg_values, direct_children, doc_comment, first_descendant, first_direct,
    raw_string_value, simple_name, text, trimmed,
};
use crate::spring::{Ann, Arg, Class, Field, FileModel, Method, Param};

pub fn parse(src: &str) -> FileModel {
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_kotlin_ng::LANGUAGE.into())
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
    let mut pending_anns: Vec<Ann> = Vec::new();
    let mut top_fields: Vec<Field> = Vec::new();
    for child in named_children(root) {
        match child.kind() {
            "package_header" => {
                model.package = declaration_body(src, child, "package");
                pending_doc = None;
                pending_anns.clear();
            }
            "import" => {
                if let Some(import) = import_name(src, child) {
                    model.imports.push(import);
                }
                pending_doc = None;
                pending_anns.clear();
            }
            "block_comment" | "line_comment" => {
                if let Some(doc) = doc_comment(text(src, child)) {
                    pending_doc = Some(doc);
                }
            }
            "annotation" => {
                if let Some(ann) = annotation(src, child) {
                    pending_anns.push(ann);
                }
            }
            "annotated_expression" => {
                let mut tmp = Vec::new();
                if collect_leading_annotations(src, child, &mut tmp) {
                    pending_anns.extend(tmp);
                } else {
                    pending_doc = None;
                    pending_anns.clear();
                }
            }
            kind if is_type_decl(kind) => {
                let leading = std::mem::take(&mut pending_anns);
                if let Some(mut class) =
                    type_decl(src, child, pending_doc.take().unwrap_or_default(), leading)
                {
                    let owner = class.name.clone();
                    let children = std::mem::take(&mut class.nested);
                    model.classes.push(class);
                    flatten(&mut model.classes, children, &owner);
                }
            }
            "property_declaration" => {
                pending_doc = None;
                pending_anns.clear();
                if let Some(mut field) =
                    property_field_mode(src, child, String::new(), Vec::new(), true, true)
                {
                    field.ty.clear();
                    top_fields.push(field);
                }
            }
            _ => {
                pending_doc = None;
                pending_anns.clear();
            }
        }
    }
    // Top-level `const val`s are visible to every class in the Kotlin file.
    // Hang their values off the first parsed class as empty-typed fields (so
    // DTO schemas ignore them) and let the route-constant resolver read them
    // by bare name or through the class's constant table.
    if !top_fields.is_empty()
        && let Some(holder) = model.classes.first_mut()
    {
        holder.fields.extend(top_fields);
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
    matches!(kind, "class_declaration" | "object_declaration")
}

fn declaration_body(src: &str, node: Node<'_>, keyword: &str) -> String {
    let raw = text(src, node).trim();
    let body = raw.strip_prefix(keyword).unwrap_or(raw).trim();
    body.trim_end_matches(';').trim().to_owned()
}

fn import_name(src: &str, node: Node<'_>) -> Option<String> {
    let raw = declaration_body(src, node, "import");
    // Kotlin aliases (`import a.B as C`) still import `a.B`; the host-side
    // import index only cares about the qualified path.
    let path = raw
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches('`');
    (!path.is_empty() && path != "as").then(|| path.to_owned())
}

fn type_decl(src: &str, node: Node<'_>, doc: String, leading_anns: Vec<Ann>) -> Option<Class> {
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
        anns: merged_annotations(src, node, leading_anns),
        doc,
        ..Class::default()
    };
    if let Some(constructor) = first_direct(node, &["primary_constructor"])
        && let Some(parameters) = first_direct(constructor, &["class_parameters"])
    {
        for parameter in direct_children(parameters, "class_parameter") {
            if let Some(field) = class_parameter_field(src, parameter, Vec::new()) {
                class.fields.push(field);
            }
        }
    }
    if let Some(body) = first_direct(node, &["class_body", "enum_class_body"]) {
        // Object/companion constants (and route constants in Kotlin objects)
        // are commonly untyped `const val`s; keep their values for the route
        // resolver. Ordinary class properties still require a declared type
        // so inferred non-constant state does not become DTO fields.
        parse_body_mode(
            src,
            body,
            &mut class,
            node.kind() == "object_declaration",
            false,
        );
    }
    Some(class)
}

fn parse_body_mode(
    src: &str,
    body: Node<'_>,
    class: &mut Class,
    allow_untyped_constants: bool,
    only_const_properties: bool,
) {
    let mut pending_doc: Option<String> = None;
    let mut pending_anns: Vec<Ann> = Vec::new();
    for child in named_children(body) {
        match child.kind() {
            "block_comment" | "line_comment" => {
                if let Some(doc) = doc_comment(text(src, child)) {
                    pending_doc = Some(doc);
                }
            }
            "annotation" => {
                if let Some(ann) = annotation(src, child) {
                    pending_anns.push(ann);
                }
            }
            "annotated_expression" => {
                let mut tmp = Vec::new();
                if collect_leading_annotations(src, child, &mut tmp) {
                    pending_anns.extend(tmp);
                } else {
                    pending_doc = None;
                    pending_anns.clear();
                }
            }
            "function_declaration" => {
                let doc = pending_doc.take().unwrap_or_default();
                let leading = std::mem::take(&mut pending_anns);
                if let Some(method) = method_decl(src, child, doc, leading) {
                    class.methods.push(method);
                }
            }
            "property_declaration" => {
                let doc = pending_doc.take().unwrap_or_default();
                let leading = std::mem::take(&mut pending_anns);
                if let Some(field) = property_field_mode(
                    src,
                    child,
                    doc,
                    leading,
                    allow_untyped_constants,
                    only_const_properties,
                )
                {
                    class.fields.push(field);
                }
            }
            "companion_object" => {
                pending_doc = None;
                pending_anns.clear();
                if let Some(body) = first_direct(child, &["class_body"]) {
                    let mut companion = Class::default();
                    parse_body_mode(src, body, &mut companion, true, true);
                    // Only `const val`s travel: type their fields empty so
                    // `keep_field` never leaks companion state into a DTO
                    // schema, while the route-constant resolver still sees
                    // their values.
                    for mut field in companion.fields {
                        field.ty.clear();
                        class.fields.push(field);
                    }
                }
            }
            kind if is_type_decl(kind) => {
                let doc = pending_doc.take().unwrap_or_default();
                let leading = std::mem::take(&mut pending_anns);
                if let Some(inner) = type_decl(src, child, doc, leading) {
                    class.nested.push(inner);
                }
            }
            _ => {
                pending_doc = None;
                pending_anns.clear();
            }
        }
    }
}

fn class_parameter_field(src: &str, node: Node<'_>, leading_anns: Vec<Ann>) -> Option<Field> {
    let children = all_children(node);
    let is_property = children
        .iter()
        .any(|child| child.kind() == "val" || child.kind() == "var");
    if !is_property {
        return None;
    }
    let name_node = first_direct(node, &["identifier"])?;
    let name = trimmed(src, name_node).to_owned();
    if name.is_empty() {
        return None;
    }
    let ty = type_after_colon(src, node)?;
    let value = value_after_equals(src, node);
    Some(Field {
        name,
        ty,
        anns: merged_annotations(src, node, leading_anns),
        doc: String::new(),
        value,
    })
}

fn property_field_mode(
    src: &str,
    node: Node<'_>,
    doc: String,
    leading_anns: Vec<Ann>,
    allow_untyped_constants: bool,
    only_const_properties: bool,
) -> Option<Field> {
    let is_const = is_const_property(src, node);
    if only_const_properties && !is_const {
        return None;
    }
    let declaration = first_direct(node, &["variable_declaration"])?;
    let name_node = first_direct(declaration, &["identifier"])?;
    let name = trimmed(src, name_node).to_owned();
    if name.is_empty() {
        return None;
    }
    // Untyped class properties (`val client = Client()`) stay out of the DTO
    // fields: without a declared type there is no schema type to emit. Inside
    // a companion object, however, `const val BASE = "/api"` has no explicit
    // type yet is a route constant; keep its value (with an empty schema type
    // that `keep_field` filters if the outer class is ever resolved as a DTO).
    let ty = type_after_colon(src, declaration);
    let value = value_after_equals(src, node);
    if ty.is_none() && !(allow_untyped_constants && is_const) {
        return None;
    }
    if ty.is_none() && value.is_none() {
        return None;
    }
    Some(Field {
        name,
        ty: ty.unwrap_or_default(),
        anns: merged_annotations(src, node, leading_anns),
        doc,
        value,
    })
}

fn is_const_property(src: &str, node: Node<'_>) -> bool {
    first_direct(node, &["modifiers"]).is_some_and(|modifiers| {
        named_children(modifiers).iter().any(|child| {
            child.kind() == "property_modifier" && trimmed(src, *child) == "const"
        })
    })
}

/// The first named child after the anonymous `:` token, rendered from source.
fn type_after_colon(src: &str, node: Node<'_>) -> Option<String> {
    let mut seen_colon = false;
    for child in all_children(node) {
        if child.kind() == ":" && !child.is_named() {
            seen_colon = true;
            continue;
        }
        if seen_colon && child.is_named() {
            let ty = trimmed(src, child).to_owned();
            return (!ty.is_empty()).then_some(ty);
        }
    }
    None
}

/// The expression directly after a property's `=` token, if it has one.
fn value_after_equals(src: &str, node: Node<'_>) -> Option<String> {
    let mut seen_equals = false;
    for child in all_children(node) {
        if child.kind() == "=" && !child.is_named() {
            seen_equals = true;
            continue;
        }
        if seen_equals && child.is_named() {
            if matches!(child.kind(), "getter" | "setter") {
                return None;
            }
            return initializer_expr(src, child);
        }
    }
    None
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

fn method_decl(src: &str, node: Node<'_>, doc: String, leading_anns: Vec<Ann>) -> Option<Method> {
    let params_node = first_direct(node, &["function_value_parameters"]);
    let name_node = node.child_by_field_name("name").or_else(|| {
        let end = params_node.map_or(node.end_byte(), |params| params.start_byte());
        named_children(node)
            .into_iter()
            .rfind(|child| child.kind() == "identifier" && child.start_byte() < end)
    })?;
    let name = trimmed(src, name_node).to_owned();
    if name.is_empty() {
        return None;
    }
    let params = params_node
        .map(|node| kotlin_parameters(src, node))
        .unwrap_or_default();
    let ret = return_type(src, node, params_node);
    Some(Method {
        name,
        anns: merged_annotations(src, node, leading_anns),
        ret,
        params,
        doc,
        at: name_node.start_byte(),
    })
}

fn return_type(src: &str, node: Node<'_>, params_node: Option<Node<'_>>) -> String {
    let Some(params_node) = params_node else {
        return String::new();
    };
    let mut after_params = false;
    let mut seen_colon = false;
    for child in all_children(node) {
        if child.start_byte() < params_node.end_byte() {
            continue;
        }
        if !after_params {
            after_params = true;
        }
        if !seen_colon {
            if child.kind() == ":" && !child.is_named() {
                seen_colon = true;
                continue;
            }
            if matches!(child.kind(), "function_body" | "block") {
                break;
            }
            continue;
        }
        if child.is_named() {
            return trimmed(src, child).to_owned();
        }
    }
    String::new()
}

fn kotlin_parameters(src: &str, node: Node<'_>) -> Vec<Param> {
    let mut out = Vec::new();
    let mut pending_anns: Vec<Ann> = Vec::new();
    for child in named_children(node) {
        match child.kind() {
            "parameter_modifiers" => pending_anns.extend(direct_annotations(src, child)),
            "parameter" => {
                let mut anns = std::mem::take(&mut pending_anns);
                anns.extend(annotations(src, child));
                if let Some(param) = kotlin_parameter(src, child, anns) {
                    out.push(param);
                }
            }
            _ => {}
        }
    }
    out
}

fn kotlin_parameter(src: &str, node: Node<'_>, anns: Vec<Ann>) -> Option<Param> {
    let name_node = first_direct(node, &["identifier"])?;
    let name = trimmed(src, name_node).to_owned();
    if name.is_empty() {
        return None;
    }
    let ty = type_after_colon(src, node)?;
    Some(Param {
        name,
        ty,
        anns,
        doc: String::new(),
    })
}

fn type_parameters(src: &str, node: Node<'_>) -> Vec<String> {
    let Some(list) = first_direct(node, &["type_parameters"]) else {
        return Vec::new();
    };
    direct_children(list, "type_parameter")
        .into_iter()
        .filter_map(|param| {
            first_direct(param, &["identifier"])
                .or_else(|| first_descendant(param, &["identifier"]))
                .map(|node| trimmed(src, node).to_owned())
                .filter(|name| !name.is_empty())
        })
        .collect()
}

fn annotations(src: &str, node: Node<'_>) -> Vec<Ann> {
    let Some(modifiers) = first_direct(node, &["modifiers"]) else {
        return Vec::new();
    };
    direct_annotations(src, modifiers)
}

fn merged_annotations(src: &str, node: Node<'_>, mut leading: Vec<Ann>) -> Vec<Ann> {
    leading.extend(annotations(src, node));
    leading
}

/// tree-sitter-kotlin-ng can choose an `annotated_expression` parse for
/// annotations written before a declaration (seen with a class-level
/// `@RequestMapping` followed by a simple positional path). The annotation
/// and its parenthesized arguments become sibling nodes there; recover the
/// same `Ann` shape so leading annotations still reach the declaration.
fn collect_leading_annotations(src: &str, node: Node<'_>, out: &mut Vec<Ann>) -> bool {
    match node.kind() {
        "annotation" => {
            if let Some(ann) = annotation(src, node) {
                out.push(ann);
                true
            } else {
                false
            }
        }
        "annotated_expression" => {
            let children = named_children(node);
            let Some(first) = children.first().copied() else {
                return false;
            };
            if first.kind() != "annotation" {
                return false;
            }
            let Some(mut ann) = annotation(src, first) else {
                return false;
            };
            // Keep declaration order: this annotation precedes anything its
            // nested annotated-expression siblings contribute.
            let mut nested = Vec::new();
            for child in &children[1..] {
                match child.kind() {
                    "annotated_expression" => {
                        if !collect_leading_annotations(src, *child, &mut nested) {
                            return false;
                        }
                    }
                    "parenthesized_expression" => {
                        if ann.args.is_empty() {
                            ann.args = parenthesized_args(src, *child);
                        }
                    }
                    _ => return false,
                }
            }
            out.push(ann);
            out.extend(nested);
            true
        }
        _ => false,
    }
}

fn parenthesized_args(src: &str, node: Node<'_>) -> Vec<Arg> {
    let mut out = Vec::new();
    for child in named_children(node) {
        let named = named_children(child);
        let has_equals = all_children(child)
            .iter()
            .any(|part| part.kind() == "=" && !part.is_named());
        if has_equals && named.len() >= 2 {
            let key = trimmed(src, named[0]).to_owned();
            let mut arg = Arg { key, ..Arg::default() };
            collect_kotlin_arg_values(src, named[1], &mut arg);
            out.push(arg);
        } else {
            let mut arg = Arg {
                key: "value".to_owned(),
                ..Arg::default()
            };
            collect_kotlin_arg_values(src, child, &mut arg);
            out.push(arg);
        }
    }
    out
}

fn direct_annotations(src: &str, node: Node<'_>) -> Vec<Ann> {
    named_children(node)
        .into_iter()
        .filter(|child| child.kind() == "annotation")
        .filter_map(|child| annotation(src, child))
        .collect()
}

fn annotation(src: &str, node: Node<'_>) -> Option<Ann> {
    let mut name = None;
    let mut args = Vec::new();
    for child in named_children(node) {
        match child.kind() {
            "constructor_invocation" => {
                if name.is_none()
                    && let Some(user_type) = first_direct(child, &["user_type"])
                {
                    name = Some(simple_name(text(src, user_type)));
                }
                if let Some(arguments) = first_direct(child, &["value_arguments"]) {
                    args = value_arguments(src, arguments);
                }
            }
            "user_type" => {
                if name.is_none() {
                    name = Some(simple_name(text(src, child)));
                }
            }
            "value_arguments" => args = value_arguments(src, child),
            _ => {}
        }
    }
    let name = name.or_else(|| {
        first_descendant(node, &["user_type"]).map(|child| simple_name(text(src, child)))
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

fn value_arguments(src: &str, node: Node<'_>) -> Vec<Arg> {
    let mut out = Vec::new();
    for argument in direct_children(node, "value_argument") {
        let named = named_children(argument);
        let Some(first) = named.first().copied() else {
            continue;
        };
        let has_equals = all_children(argument)
            .iter()
            .any(|child| child.kind() == "=" && !child.is_named());
        let (key, value) = if has_equals && named.len() >= 2 {
            (trimmed(src, first).to_owned(), named[1])
        } else {
            ("value".to_owned(), first)
        };
        let mut arg = Arg { key, ..Arg::default() };
        collect_kotlin_arg_values(src, value, &mut arg);
        out.push(arg);
    }
    out
}

fn named_children<'a>(node: Node<'a>) -> Vec<Node<'a>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn all_children<'a>(node: Node<'a>) -> Vec<Node<'a>> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kotlin_controller_and_data_class_shapes() {
        let src = r#"
package com.acme.order

@RestController
@RequestMapping("/api/v1")
class OrderController(private val service: Service) {
    private val client = Client()
    /** 订单详情。 */
    @GetMapping(["/orders/{id}"])
    fun order(@PathVariable("id") id: Long, @RequestParam q: String?): Result<OrderDto> {
        return null
    }
    @PostMapping("/orders")
    fun create(@RequestBody body: CreateOrder) {
    }
}

@Api(tags = ["钱包"])
data class CreateOrder(
    @JsonProperty("user_id") val userId: Long,
    val tags: List<String> = emptyList()
)
"#;
        let model = parse(src);
        assert_eq!(model.package, "com.acme.order");
        let ctrl = &model.classes[0];
        assert_eq!(ctrl.name, "OrderController");
        assert_eq!(ctrl.methods.len(), 2);
        assert_eq!(ctrl.methods[0].ret, "Result<OrderDto>");
        assert_eq!(ctrl.methods[0].doc, "订单详情。");
        assert_eq!(ctrl.methods[0].params[0].name, "id");
        assert_eq!(ctrl.methods[0].params[0].ty, "Long");
        assert_eq!(ctrl.methods[0].params[1].ty, "String?");
        let data = &model.classes[1];
        assert_eq!(data.name, "CreateOrder");
        assert_eq!(data.fields[0].name, "userId");
        assert_eq!(data.fields[0].anns[0].strings("value"), vec!["user_id"]);
        assert_eq!(data.fields[1].ty, "List<String>");
        let eps = crate::spring::endpoints(&model, src);
        assert_eq!(eps.len(), 2);
    }

    #[test]
    fn named_annotation_arrays_and_class_tags_keep_all_values() {
        let src = r#"
@RestController
@RequestMapping(value = ["/api/kt", "/kt"], produces = ["application/json"])
class TaggedController {
    @Api(tags = ["钱包", "支付"])
    @GetMapping(["/a", "/b"])
    fun list(@RequestParam(name = "q", required = false) query: String?): List<String>? = null
}
"#;
        let model = parse(src);
        let class = &model.classes[0];
        assert_eq!(class.anns[1].strings("value"), vec!["/api/kt", "/kt"]);
        assert_eq!(class.anns[1].strings("produces"), vec!["application/json"]);
        let method = &class.methods[0];
        assert_eq!(method.anns[0].strings("tags"), vec!["钱包", "支付"]);
        assert_eq!(method.anns[1].strings("value"), vec!["/a", "/b"]);
        assert_eq!(method.params[0].ty, "String?");
        assert_eq!(method.ret, "List<String>?");
    }

    #[test]
    fn nested_kotlin_classes_are_flattened_with_outer_paths() {
        let src = r#"
            class Outer {
                val name: String = ""
                class Middle {
                    class Request { val id: Long = 0 }
                }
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
    }

    #[test]
    fn fixture_controller_keeps_class_level_request_mapping() {
        let src = include_str!(
            "../../fixtures/spring-demo/src/main/kotlin/com/example/KotlinController.kt"
        );
        let model = parse(src);
        let controller = model
            .classes
            .iter()
            .find(|class| class.name == "KotlinController")
            .expect("the controller is parsed");
        assert!(
            controller
                .anns
                .iter()
                .any(|ann| ann.name == "RequestMapping"
                    && ann.strings("value") == vec!["/api/kotlin"]),
            "class annotations: {:?}",
            controller.anns
        );
        let paths: Vec<String> = crate::spring::endpoints(&model, src)
            .into_iter()
            .map(|endpoint| endpoint.path)
            .collect();
        assert!(
            paths.contains(&"/api/kotlin/health".to_owned()),
            "{paths:?}"
        );
        assert!(
            paths.contains(&"/api/kotlin/orders/{id}".to_owned()),
            "{paths:?}"
        );
    }

    #[test]
    fn a_truncated_kotlin_source_does_not_panic() {
        let src = "package demo\n@RestController\nclass Broken {\n    @GetMapping(\"/partial\")\n    fun partial(: String {";
        let model = parse(src);
        assert_eq!(model.package, "demo");
        let _ = crate::spring::endpoints(&model, src);
    }

    #[test]
    fn companion_constants_keep_values_without_leaking_typed_state() {
        let src = r#"
            data class PayDto(val id: Long) {
                val state: String = ""
                companion object {
                    const val BASE = "/api/pay"
                    const val LIMIT: Int = 5
                    val helper: String = "not a constant"
                }
            }
        "#;
        let model = parse(src);
        let fields = &model.classes[0].fields;
        let names: Vec<&str> = fields.iter().map(|field| field.name.as_str()).collect();
        assert_eq!(names, vec!["id", "state", "BASE", "LIMIT"]);
        for field in fields.iter().filter(|field| matches!(field.name.as_str(), "BASE" | "LIMIT")) {
            assert!(field.ty.is_empty(), "companion constants must not become DTO properties: {field:?}");
            assert!(field.value.is_some());
        }
    }
}
