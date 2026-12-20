//! Shared parsed model and language-neutral endpoint semantics.
//!
//! The Java and Kotlin tree-sitter adapters in `syntax` produce `FileModel`;
//! this module turns that model into routes, parameter kinds, summaries and
//! source locations. It no longer contains a tokenizer or a hand-written
//! parser.

/// One annotation: its simple name and its arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ann {
    pub name: String,
    pub args: Vec<Arg>,
    /// Byte offset of the `@` in the source.
    pub at: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arg {
    pub key: String,
    pub strings: Vec<String>,
    pub idents: Vec<String>,
    /// Ordered pieces of the annotation value: one inner vector per scalar
    /// value (or array element), each holding string literals and qualified
    /// identifier references in source order. `strings`/`idents` remain the
    /// flattened views used by annotation readers; route-constant folding uses
    /// this structure so `"api/" + PREFIX` and `Routes.PREFIX + "/x"` keep
    /// their order and qualified names.
    pub values: Vec<Vec<ArgPart>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgPart {
    Str(String),
    Ident(Vec<String>),
}

impl Ann {
    pub fn strings(&self, key: &str) -> Vec<&str> {
        self.args
            .iter()
            .filter(|a| a.key == key)
            .flat_map(|a| a.strings.iter().map(String::as_str))
            .collect()
    }

    pub fn idents(&self, key: &str) -> Vec<&str> {
        self.args
            .iter()
            .filter(|a| a.key == key)
            .flat_map(|a| a.idents.iter().map(String::as_str))
            .collect()
    }

    pub fn flag(&self, key: &str) -> Option<bool> {
        self.args
            .iter()
            .filter(|a| a.key == key)
            .flat_map(|a| a.idents.iter())
            .next()
            .map(|v| v == "true")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    Path,
    Query,
    Header,
    Body,
    Cookie,
    Form,
}

#[derive(Clone, Debug)]
pub struct RawParam {
    pub name: String,
    pub ty: String,
    pub kind: ParamKind,
    pub required: bool,
    pub summary: String,
}

#[derive(Clone, Debug)]
pub struct RawEndpoint {
    pub framework: &'static str,
    /// `None` accepts any method (`@RequestMapping` without `method`).
    pub http_method: Option<String>,
    pub path: String,
    pub class_name: String,
    /// `@Api(tags = "…")` on the class when present, else the class name.
    pub display_name: String,
    pub method_name: String,
    pub package: String,
    /// Byte offset of the first annotation, or of the method name when it has
    /// no annotations, for the source location.
    pub at: usize,
    pub summary: String,
    pub description: String,
    pub params: Vec<RawParam>,
    pub body_type: Option<String>,
    pub return_type: String,
}

#[derive(Clone, Debug)]
pub struct Method {
    pub name: String,
    pub anns: Vec<Ann>,
    pub ret: String,
    pub params: Vec<Param>,
    pub doc: String,
    /// Byte offset of the method name.
    pub at: usize,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub ty: String,
    pub anns: Vec<Ann>,
    pub doc: String,
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub ty: String,
    pub anns: Vec<Ann>,
    pub doc: String,
    /// The string a `static final String` initializer assigns. Annotations
    /// such as `@PostMapping(RouteConstant.ITEM_QUERY)` name a constant
    /// instead of writing the route, so the value has to travel with the field.
    pub value: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Class {
    pub name: String,
    /// Declared type parameters: `class Result<T>` yields `["T"]`. The schema
    /// generator needs them to substitute the arguments of `Result<X>`.
    pub type_params: Vec<String>,
    pub anns: Vec<Ann>,
    pub methods: Vec<Method>,
    pub fields: Vec<Field>,
    pub doc: String,
    /// Types declared inside this one (`class Outer { static class Inner {} }`).
    ///
    /// A nested type is a type in its own right: `@RequestBody Inner` needs it
    /// resolved exactly like a top-level one, and it lives in its declaring
    /// class's file, so the file-name index cannot find it by name. Collected
    /// here and surfaced into `FileModel::classes` by the caller.
    pub nested: Vec<Class>,
    /// The type that declares this one, empty for a top-level type.
    ///
    /// Two controllers can each declare a `Request`, and those are different
    /// types. The scan needs the nesting to give each one a distinct identity:
    /// resolving both to one entry builds one endpoint's schema from the other's
    /// fields. `parse` fills this in while flattening `nested`.
    pub outer: String,
}

#[derive(Clone, Debug, Default)]
pub struct FileModel {
    pub package: String,
    pub imports: Vec<String>,
    pub classes: Vec<Class>,
}

/// The source language a file is parsed as. `.kt` is the only Kotlin form the
/// scanner admits; script files (`.kts`) remain outside the language set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Java,
    Kotlin,
}

impl Language {
    /// Case-insensitive extension sniffing; returns `None` for other files.
    pub fn from_path(path: &str) -> Option<Self> {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".java") {
            Some(Self::Java)
        } else if lower.ends_with(".kt") {
            Some(Self::Kotlin)
        } else {
            None
        }
    }
}

/// Parses one source file with the tree-sitter grammar for `language`.
pub fn parse(language: Language, src: &str) -> FileModel {
    match language {
        Language::Java => crate::syntax::java::parse(src),
        Language::Kotlin => crate::syntax::kotlin::parse(src),
    }
}

fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('@'))
        .unwrap_or("")
        .to_owned()
}

/// The display name a class gives itself: `@Api(tags = "…")` (Springfox),
/// `@Tag(name = "…")` (springdoc), or a Kotlin `@Api(tags = ["…"])`.
///
/// The first tag wins: a list is ordered by importance and the dashboard groups
/// by the controller's name, so one label has to be chosen.
fn class_tag(anns: &[Ann]) -> Option<String> {
    annotation_text(anns, "Api", "tags")
        .or_else(|| annotation_text(anns, "Tag", "name"))
        .filter(|text| !text.is_empty())
}

/// The author's own title for a route: `@Operation(summary = "…")` (Swagger 3)
/// or `@ApiOperation("…")` / `@ApiOperation(value = "…")` (Swagger 2).
///
/// Swagger 2 writes the title as the bare value (`@ApiOperation("支付回调")`), which
/// the annotation-argument adapter stores under the default key `value`.
fn method_title(anns: &[Ann]) -> Option<String> {
    annotation_text(anns, "Operation", "summary")
        .or_else(|| annotation_text(anns, "ApiOperation", "value"))
}

/// A string attribute of a named annotation: `@Operation(summary = "…")`.
fn annotation_text(anns: &[Ann], name: &str, key: &str) -> Option<String> {
    anns.iter()
        .filter(|ann| ann.name == name)
        .flat_map(|ann| ann.strings(key))
        .find(|text| !text.is_empty())
        .map(str::to_owned)
}

/// The one-line summary of a Javadoc block, for field descriptions.
pub fn summary_of(text: &str) -> String {
    first_line(text)
}

// ---------------------------------------------------------------- mapping ---

fn class_prefix(anns: &[Ann]) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for ann in anns {
        // `@FeignClient(value = "index12306-pay-service")` names a service for
        // service discovery, not a path; only its `path` attribute prefixes
        // the route.
        if ann.name == "FeignClient" {
            let declared = ann.strings("path");
            if declared.is_empty() {
                paths.push(String::new());
            } else {
                paths.extend(declared.into_iter().map(str::to_owned));
            }
            continue;
        }
        if !matches!(ann.name.as_str(), "RequestMapping" | "Path") {
            continue;
        }
        let value: Vec<&str> = ann.strings("value");
        let path: Vec<&str> = ann.strings("path");
        let chosen: Vec<&str> = if !value.is_empty() {
            value
        } else if !path.is_empty() {
            path
        } else {
            Vec::new()
        };
        if chosen.is_empty() {
            paths.push(String::new());
        } else {
            paths.extend(chosen.into_iter().map(str::to_owned));
        }
    }
    if paths.is_empty() {
        paths.push(String::new());
    }
    paths
}

/// The HTTP verb an annotation declares, if it declares one (`RequestMapping`
/// without `method` yields `Some(None)`).
fn verb_of(ann: &Ann) -> Option<Option<String>> {
    const VERBS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];
    if let Some(suffix) = ann.name.strip_suffix("Mapping") {
        let verb = suffix.to_uppercase();
        if VERBS.contains(&verb.as_str()) {
            return Some(Some(verb));
        }
    }
    if VERBS.contains(&ann.name.as_str()) {
        return Some(Some(ann.name.clone()));
    }
    if ann.name == "RequestMapping" {
        let method = ann.idents("method").last().map(|m| m.to_uppercase()).filter(|m| !m.is_empty());
        return Some(method);
    }
    None
}

/// The path an annotation contributes, if it contributes one.
fn path_values(ann: &Ann) -> Option<Vec<String>> {
    const VERBS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];
    let mapping = ann.name == "RequestMapping"
        || ann.name == "Path"
        || ann.name.ends_with("Mapping")
        || VERBS.contains(&ann.name.as_str());
    if mapping { Some(mapping_paths(ann)) } else { None }
}

fn mapping_paths(ann: &Ann) -> Vec<String> {
    let value = ann.strings("value");
    let path = ann.strings("path");
    let chosen = if !value.is_empty() {
        value
    } else if !path.is_empty() {
        path
    } else {
        Vec::new()
    };
    if chosen.is_empty() {
        vec![String::new()]
    } else {
        chosen.into_iter().map(str::to_owned).collect()
    }
}

fn join_path(prefix: &str, sub: &str) -> String {
    let mut out = String::new();
    let a = prefix.trim().trim_end_matches('/');
    let b = sub.trim().trim_start_matches('/');
    if a.is_empty() && b.is_empty() {
        return "/".to_owned();
    }
    if !a.is_empty() {
        out.push_str(a);
    }
    if !b.is_empty() {
        if !out.starts_with('/') {
            out.insert(0, '/');
        }
        out.push('/');
        out.push_str(b);
    }
    if out.is_empty() {
        out.push('/');
    }
    if !out.starts_with('/') {
        out.insert(0, '/');
    }
    // Collapse repeated slashes outside of `://`-style content (there is none).
    while out.contains("//") {
        out = out.replace("//", "/");
    }
    out
}

fn framework_of(class: &Class) -> Option<&'static str> {
    let has = |names: &[&str]| class.anns.iter().any(|a| names.contains(&a.name.as_str()));
    if has(&["FeignClient"]) {
        return Some("Feign");
    }
    if has(&["RestController", "Controller"]) {
        return Some("Spring");
    }
    if class.methods.iter().any(|m| m.anns.iter().any(|a| verb_of(a).is_some())) {
        if has(&["Path"]) {
            return Some("JAX-RS");
        }
        return Some("Spring");
    }
    None
}

fn param_kind(param: &Param) -> (ParamKind, Option<String>, bool) {
    for ann in &param.anns {
        let name = ann.strings("value")
            .into_iter()
            .chain(ann.strings("name"))
            .next()
            .map(str::to_owned);
        let required = ann.flag("required").unwrap_or(true);
        let kind = match ann.name.as_str() {
            "PathVariable" | "PathParam" => ParamKind::Path,
            "RequestParam" | "QueryParam" => ParamKind::Query,
            "RequestHeader" | "HeaderParam" => ParamKind::Header,
            "RequestBody" => ParamKind::Body,
            "CookieValue" | "CookieParam" => ParamKind::Cookie,
            "RequestPart" | "FormParam" | "ModelAttribute" => ParamKind::Form,
            _ => continue,
        };
        return (kind, name, required);
    }
    // A Spring controller parameter without an annotation is bound from the
    // query string; a JAX-RS one is a body parameter, which the caller cannot
    // tell apart here, so it stays a query parameter.
    (ParamKind::Query, None, true)
}

/// The endpoints one parsed file declares.
pub fn endpoints(model: &FileModel, _src: &str) -> Vec<RawEndpoint> {
    let mut out = Vec::new();
    for class in &model.classes {
        let Some(framework) = framework_of(class) else { continue };
        let prefixes = class_prefix(&class.anns);
        let class_summary = first_line(&class.doc);
        // A project names its controllers for humans in `@Api(tags = "微信支付回调V2")`,
        // and that is the label a reader recognises — the class name is often an
        // abbreviation or a legacy `XxxController`. Fall back to the class name.
        let display_name = class_tag(&class.anns).unwrap_or_else(|| class.name.clone());
        for method in &class.methods {
            let Some(http_method) = method.anns.iter().find_map(verb_of) else {
                continue;
            };
            // JAX-RS splits verb and path across two annotations (`@GET` and
            // `@Path`); Spring keeps both in one. Joining every path annotation
            // covers both shapes.
            let mut subs: Vec<String> = vec![String::new()];
            for ann in &method.anns {
                let Some(values) = path_values(ann) else { continue };
                if values.len() == 1 && values[0].is_empty() {
                    continue;
                }
                let mut next = Vec::new();
                for base in &subs {
                    for value in &values {
                        let tail = if value.starts_with('/') { value.clone() } else { format!("/{value}") };
                        next.push(format!("{}{}", base.trim_end_matches('/'), tail));
                    }
                }
                subs = next;
            }
            // A Swagger annotation is the author's own title for the route; the
            // Javadoc and then the method name are the fallbacks.
            let mut summary = method_title(&method.anns)
                .unwrap_or_else(|| first_line(&method.doc));
            if summary.is_empty() {
                summary = method.name.clone();
            }
            let described = annotation_text(&method.anns, "Operation", "description")
                .or_else(|| annotation_text(&method.anns, "ApiOperation", "notes"))
                .unwrap_or_else(|| method.doc.clone());
            let description = if described.is_empty() {
                if class_summary.is_empty() {
                    format!("{}#{}", class.name, method.name)
                } else {
                    format!("{class_summary}\n\n{}#{}", class.name, method.name)
                }
            } else {
                described
            };
            let mut params = Vec::new();
            let mut body_type: Option<String> = None;
            for param in &method.params {
                let (kind, declared, required) = param_kind(param);
                let name = declared.unwrap_or_else(|| param.name.clone());
                let summary = first_line(&param.doc);
                if kind == ParamKind::Body {
                    body_type = Some(param.ty.clone());
                }
                params.push(RawParam { name, ty: param.ty.clone(), kind, required, summary });
            }
            for prefix in &prefixes {
                for sub in &subs {
                    out.push(RawEndpoint {
                        framework,
                        http_method: http_method.clone(),
                        path: join_path(prefix, sub),
                        class_name: class.name.clone(),
                        display_name: display_name.clone(),
                        method_name: method.name.clone(),
                        package: model.package.clone(),
                        at: method.anns.first().map_or(method.at, |a| a.at),
                        summary: summary.clone(),
                        description: description.clone(),
                        params: params.clone(),
                        body_type: body_type.clone(),
                        return_type: method.ret.clone(),
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_java(src: &str) -> FileModel {
        parse(Language::Java, src)
    }

    fn parse_kotlin(src: &str) -> FileModel {
        parse(Language::Kotlin, src)
    }

    const SPRING: &str = r#"
package com.acme.user;

import org.springframework.web.bind.annotation.*;

/** 用户接口。 */
@RestController
@RequestMapping("/api/users")
public class UserController {

    /** 列表查询。 */
    @GetMapping("/list")
    public Result<List<UserDto>> list(@RequestParam(value = "q", required = false) String q,
                                      @RequestParam(defaultValue = "1") int page) {
        return null;
    }

    /** 详情。 */
    @GetMapping("/{id}")
    public Result<UserDto> detail(@PathVariable("id") Long id,
                                  @RequestHeader(value = "X-Token") String token) {
        return null;
    }

    @RequestMapping(value = "/create", method = RequestMethod.POST)
    public void create(@RequestBody CreateUser form) {
    }

    @PostMapping(value = {"/a", "/b"})
    public void multi() {
    }

    private static final String CONSTANT = "x";

    public void helper() {
        String local = "noise";
    }
}
"#;

    #[test]
    fn a_swagger_operation_names_the_route() {
        // A controller-level Javadoc must not become every route's title, and
        // `@Operation(summary)` is the author's own name for the endpoint.
        let src = r#"
package com.acme;

/** h5端调用接口 */
@RestController
@RequiredArgsConstructor
public class ItemController {
    @Operation(summary = "查询用户条目信息", description = "查询用户条目信息")
    @PostMapping("/qry")
    public String qry() { return null; }

    @PostMapping("/plain")
    public String plain() { return null; }
}
"#;
        let model = parse_java(src);
        let eps = endpoints(&model, src);
        assert_eq!(eps.len(), 2);
        let named = eps.iter().find(|e| e.path == "/qry").expect("the named route");
        assert_eq!(named.summary, "查询用户条目信息");
        assert_eq!(named.description, "查询用户条目信息");
        let plain = eps.iter().find(|e| e.path == "/plain").expect("the plain route");
        assert_eq!(plain.summary, "plain", "no doc: the method name, not the class title");
        assert!(plain.description.contains("ItemController#plain"), "{}", plain.description);
    }

    #[test]
    fn reads_spring_routes() {
        let model = parse_java(SPRING);
        assert_eq!(model.package, "com.acme.user");
        assert_eq!(model.classes.len(), 1);
        let eps = endpoints(&model, SPRING);
        let routes: Vec<(String, String)> = eps
            .iter()
            .map(|e| (e.http_method.clone().unwrap_or_else(|| "ANY".into()), e.path.clone()))
            .collect();
        assert_eq!(
            routes,
            vec![
                ("GET".to_string(), "/api/users/list".to_string()),
                ("GET".to_string(), "/api/users/{id}".to_string()),
                ("POST".to_string(), "/api/users/create".to_string()),
                ("POST".to_string(), "/api/users/a".to_string()),
                ("POST".to_string(), "/api/users/b".to_string()),
            ]
        );
        assert_eq!(eps[0].summary, "列表查询。");
        assert_eq!(eps[0].return_type, "Result<List<UserDto>>");
        assert_eq!(eps[0].class_name, "UserController");
        assert_eq!(eps[1].params[0].kind, ParamKind::Path);
        assert_eq!(eps[1].params[0].name, "id");
        assert_eq!(eps[1].params[1].kind, ParamKind::Header);
        assert!(!eps[0].params[0].required);
        assert_eq!(eps[2].body_type.as_deref(), Some("CreateUser"));
    }

    #[test]
    fn reads_fields_and_skips_locals() {
        let src = r#"
public class UserDto {
    /** 名字。 */
    private String name;
    private final Map<String, List<Long>> tags = new HashMap<>();
    public String getName() { return name; }
}
"#;
        let model = parse_java(src);
        let class = &model.classes[0];
        let names: Vec<&str> = class.fields.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"name"), "{names:?}");
        assert!(names.contains(&"tags"), "{names:?}");
        assert_eq!(class.fields[1].ty, "Map<String, List<Long>>");
        assert_eq!(class.fields[0].doc, "名字。");
    }

    #[test]
    fn reads_jax_rs() {
        let src = r#"
@Path("/orders")
public class OrderResource {
    @GET
    @Path("/{id}")
    public Order get(@PathParam("id") long id) { return null; }
}
"#;
        let model = parse_java(src);
        let eps = endpoints(&model, src);
        assert_eq!(eps.len(), 1);
        assert_eq!(eps[0].path, "/orders/{id}");
        assert_eq!(eps[0].http_method.as_deref(), Some("GET"));
        assert_eq!(eps[0].framework, "JAX-RS");
    }

    const KOTLIN: &str = r#"
package com.acme.order

@RestController
@RequestMapping("/api/v1")
class OrderController {

    /** 订单详情。 */
    @GetMapping("/orders/{id}")
    fun order(@PathVariable("id") id: Long, @RequestParam q: String): Result<OrderDto> {
        return null
    }

    @PostMapping("/orders")
    fun create(@RequestBody body: CreateOrder) {
    }

    val unused = "noise"
}
"#;

    #[test]
    fn reads_kotlin_controllers() {
        let model = parse_kotlin(KOTLIN);
        let eps = endpoints(&model, KOTLIN);
        assert_eq!(eps.len(), 2, "{eps:#?}");
        assert_eq!(eps[0].path, "/api/v1/orders/{id}");
        assert_eq!(eps[0].summary, "订单详情。");
        assert_eq!(eps[0].return_type, "Result<OrderDto>");
        assert_eq!(eps[0].params.len(), 2);
        assert_eq!((eps[0].params[0].name.as_str(), eps[0].params[0].ty.as_str()), ("id", "Long"));
        assert_eq!((eps[0].params[1].name.as_str(), eps[0].params[1].ty.as_str()), ("q", "String"));
        assert_eq!(eps[1].body_type.as_deref(), Some("CreateOrder"));
    }

    #[test]
    fn a_kotlin_property_initializer_does_not_swallow_the_methods_after_it() {
        // Kotlin has no `;`: the `=` of `private val client = Client()` used to
        // stay in the statement buffer, so every later `(` looked like a field
        // initializer and the whole class produced no endpoints.
        let src = r#"
            @RestController
            @RequestMapping("/k")
            class KotlinClient(private val service: Service) {
                private val client = Client()
                private val hits = Counter()

                @GetMapping("/a")
                fun a(): String = "x"

                @GetMapping("/b")
                fun b(@RequestParam("q") q: String): String {
                    return client.call(q)
                }
            }
        "#;
        let model = parse_kotlin(src);
        let eps = endpoints(&model, src);
        assert_eq!(eps.len(), 2, "{eps:#?}");
        assert_eq!(eps[0].path, "/k/a");
        assert_eq!(eps[1].path, "/k/b");
        assert_eq!(eps[1].return_type, "String");
        assert_eq!(eps[1].params[0].name, "q");
    }

    #[test]
    fn a_java_field_annotation_still_reaches_its_field() {
        // The Kotlin guard must not touch Java: a declaration there ends with
        // `;`, so nothing is pending when the annotation starts.
        let src = r#"
public class UserDto {
    @JsonIgnore
    private String secret;
}
"#;
        let model = parse_java(src);
        let fields = &model.classes[0].fields;
        assert_eq!(fields.len(), 1, "{fields:?}");
        assert_eq!(fields[0].name, "secret");
        assert_eq!(fields[0].ty, "String");
        assert_eq!(fields[0].anns[0].name, "JsonIgnore");
    }

    #[test]
    fn an_annotation_after_an_opening_brace_belongs_to_the_first_member() {
        let src = r#"
public class UserDto {
    @JsonProperty("user_name")
    private String name;
}
"#;
        let model = parse_java(src);
        let fields = &model.classes[0].fields;
        assert_eq!(fields.len(), 1, "{fields:?}");
        assert_eq!(fields[0].name, "name");
        assert_eq!(fields[0].ty, "String");
        assert_eq!(fields[0].anns[0].strings("value"), vec!["user_name"]);
    }

    #[test]
    fn stacked_annotations_land_on_one_declaration() {
        let src = r#"
public class UserDto {
    @JsonIgnore
    @JsonProperty("nick")
    private String nickname;
}
"#;
        let model = parse_java(src);
        let fields = &model.classes[0].fields;
        assert_eq!(fields.len(), 1, "{fields:?}");
        assert_eq!(fields[0].name, "nickname");
        let anns: Vec<&str> = fields[0].anns.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(anns, vec!["JsonIgnore", "JsonProperty"]);
    }

    #[test]
    fn a_kotlin_property_keeps_its_annotation_without_a_semicolon() {
        // Kotlin writes `@Ann val name: Type` with no `;`: the annotation is
        // stored for the property that follows it, not for the one before.
        let src = r#"
class Wallet {
    @JsonIgnore
    val secret: String = ""

    @JsonProperty("balance_value")
    val balance: Long = 0
}
"#;
        let model = parse_kotlin(src);
        let fields = &model.classes[0].fields;
        let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["secret", "balance"], "{fields:?}");
        assert_eq!(fields[0].ty, "String");
        assert_eq!(fields[0].anns[0].name, "JsonIgnore");
        assert_eq!(fields[1].ty, "Long");
        assert_eq!(fields[1].anns[0].strings("value"), vec!["balance_value"]);
    }

    #[test]
    fn a_type_annotation_inside_generics_keeps_the_field_type() {
        // `@NonNull` sits inside the type, so the statement does not end there:
        // cutting the buffer would leave the field typed `String >`.
        let src = r#"
public class UserDto {
    private List<@NonNull String> names;
}
"#;
        let model = parse_java(src);
        let fields = &model.classes[0].fields;
        assert_eq!(fields.len(), 1, "{fields:?}");
        assert_eq!(fields[0].name, "names");
        assert_eq!(fields[0].ty, "List<@NonNull String>");
    }

    #[test]
    fn an_unannotated_function_after_an_initializer_is_still_read() {
        // The initializer's `=` must not turn the next `fun` into a field
        // initializer, whether or not a mapping annotation precedes it.
        let src = r#"
@RestController
@RequestMapping("/k")
class Svc {
    private val client = Client()

    private fun helper(x: Int): Int = x

    @GetMapping("/ping")
    fun ping(): String = "pong"
}
"#;
        let model = parse_kotlin(src);
        let methods: Vec<&str> = model.classes[0].methods.iter().map(|m| m.name.as_str()).collect();
        assert!(methods.contains(&"helper"), "{methods:?}");
        assert!(methods.contains(&"ping"), "{methods:?}");
        let eps = endpoints(&model, src);
        assert_eq!(eps.len(), 1, "{eps:#?}");
        assert_eq!(eps[0].path, "/k/ping");
    }

    #[test]
    fn reads_record_components() {
        let src = r#"
public record UserDto(Long id, String name, @JsonProperty("user_age") int age) {}
"#;
        let model = parse_java(src);
        assert_eq!(model.classes.len(), 1);
        let class = &model.classes[0];
        assert_eq!(class.name, "UserDto");
        let names: Vec<&str> = class.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["id", "name", "age"]);
        assert_eq!(class.fields[2].ty, "int");
        assert_eq!(class.fields[2].anns[0].name, "JsonProperty");
    }

    #[test]
    fn kotlin_data_class_and_properties() {
        let src = r#"
data class CreateOrder(
    @JsonProperty("user_id") val userId: Long,
    val amount: Double
)

class Holder {
    private val tags: List<String> = emptyList()
    val count: Int
}
"#;
        let model = parse_kotlin(src);
        let data = &model.classes[0];
        assert_eq!(data.name, "CreateOrder");
        let names: Vec<&str> = data.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["userId", "amount"]);
        assert_eq!(data.fields[0].ty, "Long");
        let holder = &model.classes[1];
        let holder_names: Vec<&str> = holder.fields.iter().map(|f| f.name.as_str()).collect();
        assert!(holder_names.contains(&"tags"), "{holder_names:?}");
        assert!(holder_names.contains(&"count"), "{holder_names:?}");
    }

    #[test]
    fn reads_type_parameters() {
        let src = r#"
public class Result<T> { private T data; }
class Pair<K, V> { private K key; private V value; }
"#;
        let model = parse_java(src);
        assert_eq!(model.classes[0].type_params, vec!["T".to_owned()]);
        assert_eq!(model.classes[0].fields[0].ty, "T");
        assert_eq!(model.classes[1].type_params, vec!["K".to_owned(), "V".to_owned()]);
        assert_eq!(model.classes[1].fields[0].ty, "K");
        assert_eq!(model.classes[1].fields[1].ty, "V");
    }

    #[test]
    fn kotlin_type_parameter_bounds_are_dropped() {
        let src = r#"
data class Page<T : Any>(val list: List<T>)
"#;
        let model = parse_kotlin(src);
        let page = &model.classes[0];
        assert_eq!(page.name, "Page");
        assert_eq!(page.type_params, vec!["T".to_owned()], "the bound is not a parameter");
        assert_eq!(page.fields[0].name, "list");
        assert_eq!(page.fields[0].ty, "List<T>");
    }

    #[test]
    fn variance_and_annotations_do_not_hide_the_parameter_name() {
        // `out` and `T` are both identifiers, but only `T` is the parameter: a
        // wrong name here leaves `data: T` unsubstituted, which is worse than
        // the unwrapped response it replaced.
        let src = r#"
class ApiResult<out T : Any>(val data: T)
class Wrapped<@Ann T>(val value: T)
"#;
        let model = parse_kotlin(src);
        assert_eq!(model.classes[0].type_params, vec!["T".to_owned()]);
        assert_eq!(model.classes[0].fields[0].ty, "T");
        assert_eq!(model.classes[1].type_params, vec!["T".to_owned()]);
        assert_eq!(model.classes[1].fields[0].ty, "T");
    }
}
