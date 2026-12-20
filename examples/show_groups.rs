//! Prints the grouping labels a scan produces, so the shape can be eyeballed.
//!
//! Run with a project path:
//!   cargo run --release --example show_groups -- <project-dir>

use std::path::PathBuf;

use openidea_apimocktle::scan::{self, Options};
use openidea_plugin::mock::MockHost;
use openidea_plugin::{Error, HttpRequest, HttpResponse, Location, Position, Range, TextQuery, TextMatch, TextSearch};

fn declaration_name(pattern: &str) -> Option<String> {
    let rest = pattern.strip_prefix("(class|interface|record)")?;
    let rest = rest.trim_start().strip_prefix(r"\s+")?;
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    (!name.is_empty()).then_some(name)
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("fixtures/spring-demo"));
    let root = dir.display().to_string();

    let mut java = Vec::new();
    collect(&dir, &mut java);

    let host = MockHost::install().with_capabilities(&["project.read", "storage"]);
    host.add_project(&root);
    host.set_project_root(Some(&root));
    host.on_fetch(|_: &HttpRequest| -> Result<HttpResponse, Error> {
        Err(Error::Failed("offline".into()))
    });
    let mut indexed = std::collections::BTreeMap::new();
    for (path, text) in &java {
        host.add_file(path, text);
        indexed.insert(path.clone(), text.clone());
    }
    host.on_search(move |q: &TextQuery, _l| {
        let d = declaration_name(&q.pattern);
        let mut matches = Vec::new();
        for (path, text) in &indexed {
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
    let result = scan::scan(&project, &Options::default()).expect("a scan");

    let mut rows: Vec<(String, String, String)> = result
        .endpoints
        .iter()
        .map(|e| (e.module.clone(), e.display_name.clone(), e.label()))
        .collect();
    rows.sort();
    let mut last: Option<(String, String)> = None;
    for (module, display, label) in rows {
        if last.as_ref() != Some(&(module.clone(), display.clone())) {
            println!("\n[{module}] {display}");
            last = Some((module, display));
        }
        println!("    {label}");
    }
    println!("\n{} endpoints", result.endpoints.len());
}

fn collect(dir: &PathBuf, out: &mut Vec<(String, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "java" || e == "kt")
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            out.push((path.display().to_string(), text));
        }
    }
}
