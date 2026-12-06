// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use gitcache::fetcher_modules::{collect, parse, to_json};
use std::{fs, path::PathBuf, sync::atomic::{AtomicUsize, Ordering}};

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "gitcache-fetcher-test-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn entry(dir: &str, url: &str) -> String {
    format!(
        r#"{{"dir":"{dir}","url":"{url}","tool":"git","branch":"main","commit":"abc123","freeze":false,"sm":true}}"#
    )
}

#[test]
fn legacy_fetcher_schema_round_trip() {
    let source = format!("[{},{}]", entry("alpha", "https://example.com/a.git"), entry("beta", "https://example.com/org/b.git"));
    let parsed = parse(&source).unwrap();
    assert_eq!(parsed.len(), 2);
    assert!(parsed[0].recurse_submodules);
    assert_eq!(parse(&to_json(&parsed)).unwrap(), parsed);
    assert_eq!(parse("[]").unwrap().len(), 0);
    assert!(!parse(r#"[{"dir":"a","url":"u","tool":"git","branch":"b","commit":"c","freeze":false}]"#)
        .unwrap()[0].recurse_submodules);
    assert!(parse(r#"[{"dir":"a","url":"u","tool":"git","branch":"b","commit":"c","freeze":false,"sm":"true"}]"#)
        .unwrap()[0].recurse_submodules);
}

#[test]
fn reject_invalid_and_duplicate_fields() {
    assert!(parse(r#"[{"dir":"a","dir":"b"}]"#).is_err());
    assert!(parse(r#"[{"dir":"a","url":"u","tool":"git","branch":"b","commit":"c","freeze":"false"}]"#).is_err());
    assert!(parse(r#"[{"dir":"a","url":"u","tool":"bad","branch":"b","commit":"c","freeze":false}]"#).is_err());
    assert!(parse("[{},]").is_err());
}

#[test]
fn recursive_merge_is_sorted_and_deduplicated() {
    let root = Fixture::new();
    fs::create_dir_all(root.0.join("child/grandchild")).unwrap();
    let a = entry("z", "https://example.com/org/z.git");
    let b = entry("a", "https://example.com/a.git");
    fs::write(root.0.join("one.module"), format!("[{a}]")).unwrap();
    fs::write(root.0.join("child/two.modules"), format!("[{b}]")).unwrap();
    fs::write(root.0.join("child/grandchild/three.module"), format!("[{a}]")).unwrap();
    fs::write(root.0.join("ignored.json"), "[broken").unwrap();
    let merged = collect(&root.0).unwrap();
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].dir, "a");
    assert_eq!(merged[1].dir, "z");
    let output = root.0.join("merged.json");
    assert_eq!(gitcache::fetcher_modules::export(&root.0, &output).unwrap(), 2);
    assert_eq!(gitcache::load_manifest(&output).unwrap(), vec!["https://example.com/a.git", "https://example.com/org/z.git"]);
}

#[test]
fn conflicting_metadata_does_not_block_manifest_export() {
    let root = Fixture::new();
    fs::write(root.0.join("one.module"), format!("[{}]", entry("x", "https://example.com/a.git"))).unwrap();
    fs::write(root.0.join("two.modules"), format!("[{}]", entry("x", "https://example.com/a.git").replace("\"sm\":true", "\"sm\":false"))).unwrap();
    let output = root.0.join("merged.json");
    fs::write(&output, "existing").unwrap();
    assert!(collect(&root.0).is_err());
    assert_eq!(gitcache::fetcher_modules::export(&root.0, &output).unwrap(), 1);
    assert_eq!(gitcache::load_manifest(&output).unwrap(), vec!["https://example.com/a.git"]);
    fs::write(root.0.join("three.module"), format!("[{}]", entry("x", "git@example.com:a.git"))).unwrap();
    let before = fs::read(&output).unwrap();
    assert!(gitcache::fetcher_modules::export(&root.0, &output).is_err());
    assert_eq!(fs::read(output).unwrap(), before);
}

#[test]
fn symlink_directories_are_not_followed() {
    use std::os::unix::fs::symlink;
    let root = Fixture::new();
    let target = Fixture::new();
    fs::write(target.0.join("outside.module"), format!("[{}]", entry("outside", "https://example.com/org/out.git"))).unwrap();
    symlink(&target.0, root.0.join("link")).unwrap();
    assert!(collect(&root.0).unwrap().is_empty());
}

#[test]
fn unicode_and_quotes_survive_serialization() {
    let source = r#"[{"dir":"a\u002fb \"é","url":"https://example.com/a.git","tool":"git","branch":"main","commit":"","freeze":false,"sm":false}]"#;
    let entries = parse(source).unwrap();
    assert_eq!(parse(&to_json(&entries)).unwrap(), entries);
}

#[test]
fn unrelated_module_files_are_ignored() {
    let root = Fixture::new();
    fs::write(root.0.join("eleven.module"), "# p11-kit fixture\nmodule: eleven.so\n").unwrap();
    fs::write(root.0.join("other.modules"), r#"[{"name":"unrelated","url":"example"}]"#).unwrap();
    fs::write(root.0.join("binary.module"), [0xff, 0xfe, 0x00]).unwrap();
    fs::write(root.0.join("empty.module"), "").unwrap();
    fs::write(root.0.join("valid.module"), format!("\u{feff}[{}]", entry("valid", "https://example.com/a.git"))).unwrap();
    let entries = collect(&root.0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].dir, "valid");
}

#[test]
fn recognizable_malformed_fetcher_is_not_ignored() {
    let root = Fixture::new();
    fs::write(root.0.join("broken.modules"), r#"[{"dir":"a","url":"u","tool":"git","freeze":}]"#).unwrap();
    assert!(collect(&root.0).is_err());
}

#[test]
fn export_projects_only_unique_git_urls() {
    let root = Fixture::new();
    let a = entry("first", "https://example.com/a.git");
    let b = entry("second", "https://example.com/a.git").replace("abc123", "def456");
    let non_git = entry("archive", "https://example.com/org/archive.tar").replace("\"git\"", "\"wget\"");
    fs::write(root.0.join("sources.modules"), format!("[{a},{b},{non_git}]")).unwrap();
    let output = root.0.join("repos.json");
    assert_eq!(gitcache::fetcher_modules::export(&root.0, &output).unwrap(), 1);
    assert_eq!(gitcache::load_manifest(&output).unwrap(), vec!["https://example.com/a.git"]);
}
