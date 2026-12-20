//! A Feign interface whose mapping path is a constant chain.
//!
//! `@PostMapping(PREFIX + "/create")` where `PREFIX` itself is
//! `RpcConstants.INFRA_PREFIX + "/api-access-log"` and `INFRA_PREFIX` is another
//! constant. The scan resolves route constants before building endpoints; a chain
//! that spans files must resolve too, or the interface disappears from the list
//! (its path would be `/create`, which is not what the code says).

use std::collections::BTreeMap;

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
                Some(name) => {
                    text.contains(&format!("class {name} "))
                        || text.contains(&format!("interface {name} "))
                }
                None => text.contains("@FeignClient") || text.contains("@RestController"),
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

fn show(scanned: &scan::ScanResult) {
    if scanned.endpoints.is_empty() {
        println!("  <no endpoints>");
    }
    for e in &scanned.endpoints {
        println!(
            "  {} {} => display={:?}",
            e.method.clone().unwrap_or("ANY".into()),
            e.path,
            e.display_name
        );
    }
}

#[test]
fn a_feign_interface_with_a_constant_path_chain() {
    let files = vec![
        (
            "src/cn/acme/enums/RpcConstants.java",
            "package cn.acme.enums;\n\npublic interface RpcConstants {\n    String RPC_API_PREFIX = \"/rpc-api\";\n    String INFRA_PREFIX = RPC_API_PREFIX + \"/infra\";\n}\n".to_owned(),
        ),
        (
            "src/cn/acme/logger/ApiAccessLogCommonApi.java",
            concat!(
                "package cn.acme.logger;\n\n",
                "import cn.acme.enums.RpcConstants;\n",
                "import io.swagger.v3.oas.annotations.tags.Tag;\n\n",
                "@FeignClient(name = RpcConstants.INFRA_NAME)\n",
                "@Tag(name = \"RPC 服务 - API 访问日志\")\n",
                "public interface ApiAccessLogCommonApi {\n",
                "    String PREFIX = RpcConstants.INFRA_PREFIX + \"/api-access-log\";\n\n",
                "    @PostMapping(PREFIX + \"/create\")\n",
                "    Boolean create();\n",
                "}\n",
            )
            .to_owned(),
        ),
    ];
    let scanned = scan(files);
    println!("constant chain:");
    show(&scanned);
    let paths: Vec<&str> = scanned.endpoints.iter().map(|e| e.path.as_str()).collect();
    assert!(
        paths.iter().any(|p| p.contains("api-access-log")),
        "the constant chain must resolve, got {paths:?}"
    );
    assert!(
        scanned.endpoints.iter().any(|e| e.display_name == "RPC 服务 - API 访问日志"),
        "the @Tag label must reach the endpoint"
    );
}

/// The same interface with a literal path, as a control.
#[test]
fn a_feign_interface_with_a_literal_path() {
    let files = vec![(
        "src/cn/acme/logger/ApiAccessLogCommonApi.java",
        concat!(
            "package cn.acme.logger;\n\n",
            "@FeignClient(name = \"infra-server\", path = \"/rpc-api/infra\")\n",
            "@Tag(name = \"RPC 服务 - API 访问日志\")\n",
            "public interface ApiAccessLogCommonApi {\n",
            "    @PostMapping(\"/api-access-log/create\")\n",
            "    Boolean create();\n",
            "}\n",
        )
        .to_owned(),
    )];
    let scanned = scan(files);
    println!("literal path:");
    show(&scanned);
    assert!(
        scanned.endpoints.iter().any(|e| e.display_name == "RPC 服务 - API 访问日志"),
        "the @Tag label must reach the endpoint"
    );
}
