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
