// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use gitcache::{parse_manifest, submodules::{resolve_url, to_json}};

#[test]
fn relative_urls() {
    assert_eq!(resolve_url("https://github.com/org/main.git", "../child.git").unwrap(),
        "https://github.com/org/child.git");
    assert_eq!(resolve_url("git@github.com:org/main.git", "../child.git").unwrap(),
        "git@github.com:org/child.git");
}

#[test]
fn manifest_roundtrip() {
    let urls = vec!["https://host/org/a.git".to_owned(), "a\"\\\n".to_owned()];
    assert_eq!(parse_manifest(&to_json(&urls)).unwrap(), urls);
}

#[test]
fn leaf_first_order() {
    use std::path::Path;
    use gitcache::submodules::compare_paths;
    let mut paths = ["a/b/c/f", "a/b/c/e", "a/b/a/f", "a/b/a/e"];
    paths.sort_by(|a, b| compare_paths(Path::new(a), Path::new(b)));
    assert_eq!(paths, ["a/b/a/e", "a/b/c/e", "a/b/a/f", "a/b/c/f"]);
}

#[test]
fn recursively_discovers_checked_out_modules() {
    use std::{fs, process::Command};
    let root = std::env::temp_dir().join(format!("gitcache-sm-{}-{:?}",
        std::process::id(), std::thread::current().id()));
    let _ = fs::remove_dir_all(&root);
    for path in [&root, &root.join("child"), &root.join("child/nested")] {
        fs::create_dir_all(path).unwrap();
        assert!(Command::new("git").arg("init").arg(path).output().unwrap().status.success());
    }
    assert!(Command::new("git").arg("-C").arg(&root)
        .args(["remote", "add", "origin", "https://host/org/root.git"])
        .output().unwrap().status.success());
    fs::write(root.join(".gitmodules"),
        "[submodule \"child\"]\n path = child\n url = ../z.git\n").unwrap();
    fs::write(root.join("child/.gitmodules"),
        "[submodule \"nested\"]\n path = nested\n url = ../a.git\n").unwrap();
    assert_eq!(gitcache::submodules::collect(&root).unwrap(),
        vec!["https://host/org/a.git", "https://host/org/z.git"]);
    fs::remove_dir_all(root.join("child/nested/.git")).unwrap();
    assert!(gitcache::submodules::collect(&root).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn effective_remote_and_invalid_checkout() {
    use std::{fs, process::Command};
    let root = std::env::temp_dir().join(format!("gitcache-remotes-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let git = |args: &[&str]| {
        assert!(Command::new("git").arg("-C").arg(&root).args(args).output().unwrap().status.success());
    };
    fs::create_dir_all(&root).unwrap();
    git(&["init", "-b", "main"]);
    git(&["remote", "add", "origin", "https://host/old/root.git"]);
    git(&["remote", "add", "upstream", "https://host/new/root.git"]);
    git(&["config", "branch.main.remote", "upstream"]);
    fs::create_dir(root.join("child")).unwrap();
    fs::write(root.join(".gitmodules"), "[submodule \"child\"]\n path = child\n url = ../child.git\n").unwrap();
    fs::write(root.join("child/.git"), "invalid").unwrap();
    assert!(gitcache::submodules::collect(&root).is_err());
    fs::remove_file(root.join("child/.git")).unwrap();
    git(&["init", "child"]);
    assert_eq!(gitcache::submodules::collect(&root).unwrap(), vec!["https://host/new/child.git"]);
    fs::remove_dir_all(root).unwrap();
}
