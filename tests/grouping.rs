//! Grouping: module → controller → method, with the controller labelled by the
//! name the project gives it rather than its class name.
//!
//! Swagger 2 spells it `@Api(tags = "…")`; Swagger 3 spells it `@Tag(name = "…")`.
//! Both have to work, and both have to fall back to the class name.

use std::collections::BTreeMap;

use openidea_apimocktle::model::Endpoint;
use openidea_apimocktle::scan::{self, Options};
use openidea_plugin::mock::MockHost;
use openidea_plugin::{Error, HttpRequest, HttpResponse, Location, Position, Range, TextQuery, TextMatch, TextSearch};

const ROOT: &str = "/proj";

fn declaration_name(pattern: &str) -> Option<String> {
    let rest = pattern.strip_prefix("(class|interface|record)")?;
    let rest = rest.trim_start().strip_prefix(r"\s+")?;
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    (!name.is_empty()).then_some(name)
}

fn scan(files: Vec<(&'static str, String)>) -> scan::ScanResult {
    let host = MockHost::install().with_capabilities(&["project.read", "storage"]);
    host.add_project(ROOT);
    host.set_project_root(Some(ROOT));
    host.on_fetch(|_: &HttpRequest| -> Result<HttpResponse, Error> {
        Err(Error::Failed("no network in this test".into()))
    });
    let mut indexed: BTreeMap<String, String> = BTreeMap::new();
    for (rel, text) in &files {
        let path = format!("{ROOT}/{rel}");
        host.add_file(&path, text);
        indexed.insert(path, text.clone());
    }
    host.on_search(move |q: &TextQuery, _l| {
        let d = declaration_name(&q.pattern);
        let mut matches = Vec::new();
        for (path, text) in &indexed {
            if !path.ends_with(".java") {
                continue;
            }
            let hit = match &d {
                Some(name) => text.contains(&format!("class {name} ")),
                None => text.contains("@RestController"),
            };
            if hit {
                matches.push(TextMatch {
                    location: Location {
                        path: path.clone(),
                        range: Range::new(Position::new(0, 0), Position::new(0, 1)),
                    },
                    line: String::new(),
                });
            }
        }
        Ok(TextSearch { matches, limit_hit: false })
    });
    let project = host.invocation().project().expect("a project");
    scan::scan(&project, &Options::default()).expect("a scan")
}

fn scan_with(files: Vec<(&'static str, String)>, options: Options) -> scan::ScanResult {
    let host = MockHost::install().with_capabilities(&["project.read", "storage"]);
    host.add_project(ROOT);
    host.set_project_root(Some(ROOT));
    host.on_fetch(|_: &HttpRequest| -> Result<HttpResponse, Error> {
        Err(Error::Failed("no network in this test".into()))
    });
    let mut indexed: BTreeMap<String, String> = BTreeMap::new();
    for (rel, text) in &files {
        let path = format!("{ROOT}/{rel}");
        host.add_file(&path, text);
        indexed.insert(path, text.clone());
    }
    host.on_search(move |q: &TextQuery, _l| {
        let d = declaration_name(&q.pattern);
        let mut matches = Vec::new();
        for (path, text) in &indexed {
            if !path.ends_with(".java") && !path.ends_with(".kt") {
                continue;
            }
            let hit = match &d {
                Some(name) => text.contains(&format!("class {name} ")) || text.contains(&format!("class {name}(")),
                None => text.contains("@RestController"),
            };
            if hit {
                matches.push(TextMatch {
                    location: Location {
                        path: path.clone(),
                        range: Range::new(Position::new(0, 0), Position::new(0, 1)),
                    },
                    line: String::new(),
                });
            }
        }
        Ok(TextSearch { matches, limit_hit: false })
    });
    let project = host.invocation().project().expect("a project");
    scan::scan(&project, &options).expect("a scan")
}

fn find<'a>(scanned: &'a scan::ScanResult, path: &str) -> &'a Endpoint {
    scanned
        .endpoints
        .iter()
        .find(|e| e.path == path)
        .unwrap_or_else(|| panic!("no endpoint for {path}"))
}

/// Swagger 2: `@Api(tags = "微信支付回调V2")`.
#[test]
fn swagger2_api_tags_names_the_controller() {
    let files = vec![(
        "src/cn/acme/pay/controller/PayCallbackController.java",
        "package cn.acme.pay.controller;\n\n@Api(tags = \"微信支付回调V2\")\n@RestController\npublic class PayCallbackController {\n    @ApiOperation(\"支付回调\")\n    @PostMapping(\"/callback\")\n    public String callback() { return null; }\n}\n"
            .to_owned(),
    )];
    let scanned = scan(files);
    let endpoint = find(&scanned, "/callback");
    println!("swagger2 display={:?} module={:?}", endpoint.display_name, endpoint.module);
    assert_eq!(endpoint.display_name, "微信支付回调V2");
    assert_eq!(endpoint.class_name, "PayCallbackController", "the class name stays for go-to-source");
}

/// Swagger 3: `@Tag(name = "微信支付回调V2")`.
#[test]
fn swagger3_tag_names_the_controller() {
    let files = vec![(
        "src/cn/acme/pay/controller/PayCallbackController.java",
        "package cn.acme.pay.controller;\n\n@Tag(name = \"微信支付回调V2\")\n@RestController\npublic class PayCallbackController {\n    @Operation(summary = \"支付回调\")\n    @PostMapping(\"/callback\")\n    public String callback() { return null; }\n}\n"
            .to_owned(),
    )];
    let scanned = scan(files);
    let endpoint = find(&scanned, "/callback");
    println!("swagger3 display={:?} module={:?}", endpoint.display_name, endpoint.module);
    assert_eq!(endpoint.display_name, "微信支付回调V2");
}

/// Swagger 2 with an array of tags: the first one names the class folder.
#[test]
fn swagger2_api_tags_array_uses_the_first_tag() {
    let files = vec![(
        "src/cn/acme/pay/controller/PayCallbackController.java",
        "package cn.acme.pay.controller;\n\n@Api(tags = {\"微信支付回调V2\", \"支付\"})\n@RestController\npublic class PayCallbackController {\n    @PostMapping(\"/callback\")\n    public String callback() { return null; }\n}\n"
            .to_owned(),
    )];
    let scanned = scan(files);
    let endpoint = find(&scanned, "/callback");
    println!("swagger2 array display={:?}", endpoint.display_name);
    assert_eq!(endpoint.display_name, "微信支付回调V2");
}

/// Without a tag the class name is the label.
#[test]
fn a_controller_without_a_tag_uses_the_class_name() {
    let files = vec![(
        "src/cn/acme/pay/controller/PayController.java",
        "package cn.acme.pay.controller;\n\n@RestController\npublic class PayController {\n    @PostMapping(\"/pay\")\n    public String pay() { return null; }\n}\n"
            .to_owned(),
    )];
    let scanned = scan(files);
    let endpoint = find(&scanned, "/pay");
    println!("no-tag display={:?}", endpoint.display_name);
    assert_eq!(endpoint.display_name, "PayController");
}

/// The module is the package area the controllers share removed, so two feature
/// packages in one project read as `pay` and `user`.
#[test]
fn the_module_is_the_feature_package() {
    let files = vec![
        (
            "src/cn/acme/module/pay/controller/PayController.java",
            "package cn.acme.module.pay.controller;\n\n@Api(tags = \"支付\")\n@RestController\npublic class PayController {\n    @PostMapping(\"/pay\")\n    public String pay() { return null; }\n}\n".to_owned(),
        ),
        (
            "src/cn/acme/module/user/controller/UserController.java",
            "package cn.acme.module.user.controller;\n\n@Api(tags = \"用户\")\n@RestController\npublic class UserController {\n    @PostMapping(\"/user\")\n    public String user() { return null; }\n}\n".to_owned(),
        ),
    ];
    let scanned = scan(files);
    let pay = find(&scanned, "/pay");
    let user = find(&scanned, "/user");
    println!("pay module={:?} user module={:?}", pay.module, user.module);
    assert_eq!(pay.module, "pay");
    assert_eq!(user.module, "user");
}

/// A single-package project has no shared prefix to strip, so the label falls
/// back to the package itself rather than an empty string.
#[test]
fn a_single_package_project_still_gets_a_module() {
    let files = vec![(
        "src/cn/acme/pay/controller/PayController.java",
        "package cn.acme.pay.controller;\n\n@RestController\npublic class PayController {\n    @PostMapping(\"/pay\")\n    public String pay() { return null; }\n}\n"
            .to_owned(),
    )];
    let scanned = scan(files);
    let endpoint = find(&scanned, "/pay");
    println!("single module={:?}", endpoint.module);
    assert!(!endpoint.module.is_empty(), "a module label is always present");
}

/// Swagger 2 and 3 controllers in one project, which real projects have during a
/// migration.
#[test]
fn swagger2_and_swagger3_coexist() {
    let files = vec![
        (
            "src/cn/acme/module/pay/controller/PayController.java",
            "package cn.acme.module.pay.controller;\n\n@Api(tags = \"支付V2\")\n@RestController\npublic class PayController {\n    @PostMapping(\"/pay\")\n    public String pay() { return null; }\n}\n".to_owned(),
        ),
        (
            "src/cn/acme/module/user/controller/UserController.java",
            "package cn.acme.module.user.controller;\n\n@Tag(name = \"用户V3\")\n@RestController\npublic class UserController {\n    @PostMapping(\"/user\")\n    public String user() { return null; }\n}\n".to_owned(),
        ),
    ];
    let scanned = scan(files);
    let pay = find(&scanned, "/pay");
    let user = find(&scanned, "/user");
    println!("mixed pay={:?} user={:?}", pay.display_name, user.display_name);
    assert_eq!(pay.display_name, "支付V2");
    assert_eq!(user.display_name, "用户V3");
}

/// A yudao-style package: the module is one feature level, not the whole tail.
#[test]
fn the_module_is_one_feature_level() {
    let files = vec![
        (
            "src/cn/acme/module/ai/controller/admin/chat/AiChatController.java",
            "package cn.acme.module.ai.controller.admin.chat;\n\n@Api(tags = \"管理后台 - AI 对话\")\n@RestController\npublic class AiChatController {\n    @PostMapping(\"/ai/chat\")\n    public String chat() { return null; }\n}\n".to_owned(),
        ),
        (
            "src/cn/acme/module/pay/controller/admin/order/PayOrderController.java",
            "package cn.acme.module.pay.controller.admin.order;\n\n@Api(tags = \"管理后台 - 支付订单\")\n@RestController\npublic class PayOrderController {\n    @PostMapping(\"/pay/order\")\n    public String order() { return null; }\n}\n".to_owned(),
        ),
    ];
    let scanned = scan(files);
    let chat = find(&scanned, "/ai/chat");
    let order = find(&scanned, "/pay/order");
    println!("ai module={:?} pay module={:?}", chat.module, order.module);
    assert_eq!(chat.module, "ai", "the module is the feature level");
    assert_eq!(order.module, "pay");
    assert_eq!(chat.display_name, "管理后台 - AI 对话");
    assert_eq!(order.display_name, "管理后台 - 支付订单");
}

/// A Kotlin controller has no trailing semicolon after its package, so the
/// package read must stop at the line break instead of swallowing the imports.
#[test]
fn a_kotlin_package_stops_at_the_line_break() {
    let files = vec![(
        "src/main/kotlin/com/example/pay/PayController.kt",
        "package com.example.pay\n\nimport org.springframework.web.bind.annotation.PostMapping\nimport org.springframework.web.bind.annotation.RequestMapping\nimport org.springframework.web.bind.annotation.RestController\n\n@RestController\n@RequestMapping(\"/pay\")\nclass PayController {\n    @PostMapping(\"/callback\")\n    fun pay(): String = \"ok\"\n}\n".to_owned(),
    )];
    // Kotlin scanning is opt-in (`Options::include_kotlin`), off by default.
    let scanned = scan_with(
        files,
        Options {
            include_kotlin: true,
            ..Options::default()
        },
    );
    let endpoint = find(&scanned, "/pay/callback");
    println!("kotlin module={:?} package={:?}", endpoint.module, endpoint.package);
    assert_eq!(endpoint.package, "com.example.pay", "the imports must not join the package");
    assert_eq!(endpoint.module, "pay");
}
/// The method title follows the same Swagger 2 / 3 split as the class tag.
#[test]
fn method_summaries_accept_both_swagger_generations() {
    let files = vec![
        (
            "src/cn/acme/pay/PayController.java",
            "package cn.acme.pay;\n\n@Api(tags = \"支付\")\n@RestController\npublic class PayController {\n    @ApiOperation(\"支付回调\")\n    @PostMapping(\"/pay/callback\")\n    public String callback() { return null; }\n}\n".to_owned(),
        ),
        (
            "src/cn/acme/user/UserController.java",
            "package cn.acme.user;\n\n@Tag(name = \"用户\")\n@RestController\npublic class UserController {\n    @Operation(summary = \"用户列表\")\n    @PostMapping(\"/user/list\")\n    public String list() { return null; }\n}\n".to_owned(),
        ),
    ];
    let scanned = scan(files);
    let callback = find(&scanned, "/pay/callback");
    let list = find(&scanned, "/user/list");
    println!("swagger2 summary={:?} swagger3 summary={:?}", callback.summary, list.summary);
    assert_eq!(callback.summary, "支付回调", "Swagger 2 writes @ApiOperation(\"…\")");
    assert_eq!(list.summary, "用户列表", "Swagger 3 writes @Operation(summary = \"…\")");
}

fn java_controller(class: &str, mapping: &str, path: &str) -> String {
    format!(
        "package com.acme.wallet.controller;\n\n@RestController\n@RequestMapping(\"/{mapping}\")\npublic class {class} {{\n    @GetMapping(\"{path}\")\n    public String list() {{ return null; }}\n}}\n"
    )
}

/// Spring Cloud services often reuse the same package and route shape. The
/// module label comes from each module's POM artifactId (directory name when
/// that POM is absent), and the controller/method names keep their camelCase.
#[test]
fn spring_cloud_modules_label_same_routes_and_keep_camel_case() {
    let files = vec![
        (
            "finance-owner-wallet-log-controller/pom.xml",
            "<project><parent><artifactId>acme-parent</artifactId></parent><artifactId>finance-owner-wallet-log</artifactId></project>".to_owned(),
        ),
        (
            "finance-owner-wallet-log-controller/src/main/java/com/acme/wallet/controller/FinanceOwnerWalletLogController.java",
            java_controller("FinanceOwnerWalletLogController", "walletLog", "/list"),
        ),
        (
            "finance-wallet-log-controller/pom.xml",
            "<project><artifactId>finance-wallet-log</artifactId></project>".to_owned(),
        ),
        (
            "finance-wallet-log-controller/src/main/java/com/acme/wallet/controller/FinanceWalletLogController.java",
            java_controller("FinanceWalletLogController", "walletLog", "/list"),
        ),
        (
            "manage-elevator-api/src/main/java/com/acme/wallet/controller/ManageElevatorApi.java",
            java_controller("ManageElevatorApi", "walletLog", "/list"),
        ),
    ];
    let scanned = scan(files);
    assert_eq!(scanned.endpoints.len(), 3, "all three modules keep the same route");
    let by_class = |name: &str| {
        scanned
            .endpoints
            .iter()
            .find(|endpoint| endpoint.class_name == name)
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    let owner = by_class("FinanceOwnerWalletLogController");
    let wallet = by_class("FinanceWalletLogController");
    let elevator = by_class("ManageElevatorApi");
    assert_eq!(owner.path, "/walletLog/list");
    assert_eq!(wallet.path, "/walletLog/list");
    assert_eq!(elevator.path, "/walletLog/list");
    assert_eq!(owner.project_module, "finance-owner-wallet-log", "POM artifactId wins over the directory and the parent artifactId");
    assert_eq!(wallet.project_module, "finance-wallet-log");
    assert_eq!(elevator.project_module, "manage-elevator-api", "a missing POM falls back to the module directory");
    assert_eq!(owner.display_name, "FinanceOwnerWalletLogController");
    assert_eq!(owner.handler(), "FinanceOwnerWalletLogController#list");
    assert_eq!(wallet.handler(), "FinanceWalletLogController#list");
}

#[test]
fn same_named_controllers_in_two_modules_are_both_kept() {
    let files = vec![
        (
            "wallet-service-a/src/main/java/com/acme/wallet/controller/WalletController.java",
            java_controller("WalletController", "walletLog", "/list"),
        ),
        (
            "wallet-service-b/src/main/java/com/acme/wallet/controller/WalletController.java",
            java_controller("WalletController", "walletLog", "/list"),
        ),
    ];
    let scanned = scan(files);
    assert_eq!(scanned.endpoints.len(), 2, "cross-module same class and route must not be deduped");
    let labels: Vec<&str> = scanned.endpoints.iter().map(|e| e.project_module.as_str()).collect();
    assert!(labels.contains(&"wallet-service-a"));
    assert!(labels.contains(&"wallet-service-b"));
    assert!(scanned.endpoints.iter().all(|e| e.class_name == "WalletController"));
}

#[test]
fn duplicate_routes_inside_one_controller_are_still_deduped() {
    let files = vec![(
        "src/main/java/com/acme/wallet/DupController.java",
        "package com.acme.wallet;\n\n@RestController\npublic class DupController {\n    @GetMapping(\"/dup\")\n    public String first() { return null; }\n    @GetMapping(\"/dup\")\n    public String second() { return null; }\n}\n".to_owned(),
    )];
    let scanned = scan(files);
    assert_eq!(scanned.endpoints.len(), 1, "same file/class duplicate annotations still collapse");
}

#[test]
fn root_module_reads_the_root_pom_and_falls_back_to_empty_without_one() {
    let with_pom = scan(vec![
        (
            "pom.xml",
            "<project><artifactId>root-app</artifactId></project>".to_owned(),
        ),
        (
            "src/main/java/com/acme/RootController.java",
            "package com.acme;\n\n@RestController\npublic class RootController {\n    @GetMapping(\"/root\")\n    public String root() { return null; }\n}\n".to_owned(),
        ),
    ]);
    assert_eq!(with_pom.endpoints[0].project_module, "root-app");

    let without_pom = scan(vec![(
        "src/main/java/com/acme/RootController.java",
        "package com.acme;\n\n@RestController\npublic class RootController {\n    @GetMapping(\"/root\")\n    public String root() { return null; }\n}\n".to_owned(),
    )]);
    assert_eq!(without_pom.endpoints[0].project_module, "", "a root module without a POM has no module label");
}
