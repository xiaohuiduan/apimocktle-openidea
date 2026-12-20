//! Narrow the failure: the same constant chain inside one file, so the class is
//! certainly absorbed by the controller pass.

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

#[test]
fn a_chain_inside_the_controller_file() {
    let files = vec![(
        "src/cn/acme/Ctrl.java",
        concat!(
            "package cn.acme;\n\n",
            "@RestController\n",
            "public class Ctrl {\n",
            "    static final String ROOT = \"/api\";\n",
            "    static final String USER = ROOT + \"/user\";\n\n",
            "    @PostMapping(USER + \"/list\")\n",
            "    public String list() { return null; }\n",
            "}\n",
        )
        .to_owned(),
    )];
    let scanned = scan(files);
    for e in &scanned.endpoints {
        println!("  {} {}", e.method.clone().unwrap_or("ANY".into()), e.path);
    }
    assert!(
        scanned.endpoints.iter().any(|e| e.path == "/api/user/list"),
        "the chain must fold, got {:?}",
        scanned.endpoints.iter().map(|e| e.path.clone()).collect::<Vec<_>>()
    );
}

#[test]
fn a_single_constant_inside_the_controller_file() {
    let files = vec![(
        "src/cn/acme/Ctrl.java",
        concat!(
            "package cn.acme;\n\n",
            "@RestController\n",
            "public class Ctrl {\n",
            "    static final String USER = \"/api/user\";\n\n",
            "    @PostMapping(USER + \"/list\")\n",
            "    public String list() { return null; }\n",
            "}\n",
        )
        .to_owned(),
    )];
    let scanned = scan(files);
    for e in &scanned.endpoints {
        println!("  {} {}", e.method.clone().unwrap_or("ANY".into()), e.path);
    }
    assert!(
        scanned.endpoints.iter().any(|e| e.path == "/api/user/list"),
        "got {:?}",
        scanned.endpoints.iter().map(|e| e.path.clone()).collect::<Vec<_>>()
    );
}
