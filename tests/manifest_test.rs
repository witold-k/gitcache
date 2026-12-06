// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use gitcache::manifest::parse_manifest;

#[test]
fn parses_and_rejects_invalid_manifests() {
    assert_eq!(parse_manifest(r#"[{"url":"https://host/a.git"}]"#).unwrap(), vec!["https://host/a.git"]);
    assert!(parse_manifest(r#"[{"wrong":"x"}]"#).is_err());
}

#[test]
fn explicit_aliases_and_conflicts() {
    use gitcache::{parse_entries, manifest::validate_entries};
    let entries = parse_entries(r#"[{"aliases":["git@host:org/repo.git","https://host/org/repo"],"url":"https://host/org/repo.git"}]"#).unwrap();
    assert_eq!(entries[0].aliases.len(), 2);
    validate_entries(&entries).unwrap();
    let mut conflicting = entries.clone();
    conflicting.push(gitcache::ManifestEntry { url: "https://host/other/repo.git".into(), aliases: entries[0].aliases.clone() });
    assert!(validate_entries(&conflicting).is_err());
    assert!(parse_entries(r#"[{"url":"x","aliases":["y",]}]"#).is_err());
    assert!(parse_entries(r#"[{"url":"x","url":"y"}]"#).is_err());
}

#[test]
fn aliases_rewrite_to_primary_mirror() {
    let entries = gitcache::parse_entries(r#"[{"url":"https://host/org/repo.git","aliases":["git@host:org/repo.git","https://host/org/repo"]}]"#).unwrap();
    let config = gitcache::git::gitconfig_entries(&std::env::temp_dir(), &entries).unwrap();
    assert_eq!(config.matches("/host/org/repo.git\"]").count(), 3);
    assert!(config.contains("insteadOf = \"git@host:org/repo.git\""));
}


#[test]
fn sort_merges_aliases_and_orders_by_repository_name() {
    use gitcache::manifest::{parse_entries, sorted_entries, entries_to_json};
    let entries = parse_entries(r#"[
        {"url":"https://host/a/z.git"},
        {"url":"https://host/z/a.git","aliases":["git@host:z/a.git"]},
        {"url":"https://host/z/a.git","aliases":["https://host/z/a","git@host:z/a.git","https://host/z/a.git"]}
    ]"#).unwrap();
    let sorted = sorted_entries(entries).unwrap();
    assert_eq!(sorted.len(), 2);
    assert_eq!(sorted[0].url, "https://host/z/a.git");
    assert_eq!(sorted[0].aliases, vec!["git@host:z/a.git", "https://host/z/a"]);
    assert_eq!(parse_entries(&entries_to_json(&sorted)).unwrap(), sorted);
    assert_eq!(sorted_entries(sorted.clone()).unwrap(), sorted);
}

#[test]
fn sort_rejects_ambiguous_primary_urls() {
    use gitcache::manifest::{parse_entries, sorted_entries};
    let entries = parse_entries(r#"[{"url":"https://host/org/a.git"},{"url":"git@host:org/a.git"}]"#).unwrap();
    assert!(sorted_entries(entries).is_err());
}

#[test]
fn sort_cli_is_offline_and_preserves_invalid_input() {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("gitcache-sort-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("repos.json");
    fs::write(&path, r#"[{"url":"https://host/org/a.git"},{"url":"https://host/org/a.git"}]"#).unwrap();
    let run = || Command::new(env!("CARGO_BIN_EXE_gitcache")).arg("--sort").arg(&path).env("PATH", "").output().unwrap();
    assert!(run().status.success());
    assert_eq!(gitcache::load_entries(&path).unwrap().len(), 1);
    fs::write(&path, "invalid JSON").unwrap();
    assert!(!run().status.success());
    assert_eq!(fs::read_to_string(&path).unwrap(), "invalid JSON");
    fs::remove_dir_all(dir).unwrap();
}
