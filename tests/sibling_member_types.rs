//! Review round 6 on PR 363: two member types with the same name in one file.
//!
//! `Outer.Create.Request` and `Outer.Update.Request` share a simple name and a
//! file, so the file lookup succeeds but the class match took the first
//! declaration — B got Create's `alpha` instead of Update's `beta`.

use std::collections::BTreeMap;

use openidea_apimocktle::i18n::Lang;
use openidea_apimocktle::scan::{self, Options};
use openidea_apimocktle::yapi;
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

fn schema(scanned: &scan::ScanResult, path: &str, key: &str) -> String {
    let endpoint = scanned
        .endpoints
        .iter()
        .find(|e| e.path == path)
        .unwrap_or_else(|| panic!("no endpoint for {path}"));
    let doc = yapi::api_doc(endpoint, &scanned.dto, 4, Lang::En);
    doc[key].as_str().unwrap_or_default().to_owned()
}

fn outer() -> (&'static str, String) {
    (
        "src/com/dto/Outer.java",
        concat!(
            "package com.dto;\n\n",
            "public class Outer {\n",
            "    public static class Create {\n",
            "        public static class Request {\n",
            "            private String alpha;\n",
            "        }\n",
            "    }\n",
            "    public static class Update {\n",
            "        public static class Request {\n",
            "            private String beta;\n",
            "        }\n",
            "    }\n",
            "}\n",
        )
        .to_owned(),
    )
}

fn check(scanned: &scan::ScanResult, context: &str) {
    let a = schema(scanned, "/a", "req_body_other");
    let a_res = schema(scanned, "/a", "res_body");
    let b = schema(scanned, "/b", "req_body_other");
    let b_res = schema(scanned, "/b", "res_body");
    println!("{context}: /a={a} /b={b}");
    assert!(a.contains("alpha"), "{context}: /a is Outer.Create.Request: {a}");
    assert!(!a.contains("beta"), "{context}: /a must not use Update: {a}");
    assert!(b.contains("beta"), "{context}: /b is Outer.Update.Request: {b}");
    assert!(!b.contains("alpha"), "{context}: /b must not use Create: {b}");
    assert!(a_res.contains("alpha"), "{context}: /a response: {a_res}");
    assert!(b_res.contains("beta"), "{context}: /b response: {b_res}");
}

/// Direct imports of two same-named sibling member types.
#[test]
fn directly_imported_sibling_members() {
    let files = vec![
        (
            "src/com/web/AController.java",
            "package com.web;\n\nimport com.dto.Outer.Create.Request;\n\n@RestController\npublic class AController {\n    @PostMapping(\"/a\")\n    public Request save(@RequestBody Request form) { return null; }\n}\n".to_owned(),
        ),
        (
            "src/com/web/BController.java",
            "package com.web;\n\nimport com.dto.Outer.Update.Request;\n\n@RestController\npublic class BController {\n    @PostMapping(\"/b\")\n    public Request save(@RequestBody Request form) { return null; }\n}\n".to_owned(),
        ),
        outer(),
    ];
    let scanned = scan(files);
    check(&scanned, "import");
}

/// The same two types written fully qualified.
#[test]
fn fully_qualified_sibling_members() {
    let files = vec![
        (
            "src/com/web/AController.java",
            "package com.web;\n\n@RestController\npublic class AController {\n    @PostMapping(\"/a\")\n    public com.dto.Outer.Create.Request save(@RequestBody com.dto.Outer.Create.Request form) { return null; }\n}\n".to_owned(),
        ),
        (
            "src/com/web/BController.java",
            "package com.web;\n\n@RestController\npublic class BController {\n    @PostMapping(\"/b\")\n    public com.dto.Outer.Update.Request save(@RequestBody com.dto.Outer.Update.Request form) { return null; }\n}\n".to_owned(),
        ),
        outer(),
    ];
    let scanned = scan(files);
    check(&scanned, "qualified");
}
