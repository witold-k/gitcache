// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use gitcache::{parse_manifest, repository_for};
use std::path::PathBuf;

#[test]
fn json_read() {
    assert_eq!(
        parse_manifest(r#"[{"url":"https://github.com/x/a.git"},{"url":"ssh://git@host/y/b\u002egit"}]"#)
            .unwrap().len(),
        2
    );
    assert!(parse_manifest(r#"[{"url":42}]"#).is_err());
    assert!(parse_manifest(r#"[{"url":"a","other":1}]"#).is_err());
    assert!(parse_manifest(r#"[{"url":"\uD800"}]"#).is_err());
}
#[test]
fn url_layout() {
    assert_eq!(
        repository_for("https://github.com/org/myrepo").unwrap().relative_path,
        PathBuf::from("github.com/org/myrepo.git")
    );
    assert_eq!(
        repository_for("git@github.com:org/myrepo.git").unwrap().relative_path,
        PathBuf::from("github.com/org/myrepo.git")
    );
    for url in ["https://host/repo.git", "git@host:repo.git", "ssh://git@host/repo.git", "git://host/repo"] {
        assert_eq!(repository_for(url).unwrap().relative_path, PathBuf::from("host/repo.git"));
    }
    assert!(repository_for("https://host/").is_err());
    assert!(repository_for("https://host/.git").is_err());
    assert!(repository_for("https://host/org/../repo").is_err());
    assert!(repository_for("https://host/org/abc%2Fdef").is_err());
}

// SPDX-License-Identifier: Apache-2.0
use std::{fs, process::Command};

fn git(args: &[&str]) {
    let output = Command::new("git").args(args).output().unwrap();
    assert!(
        output.status.success(),
        "git {:?}: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn mirror_clone_fetch_and_config() {
    let base = std::env::temp_dir().join(format!(
        "gitcache-{}-{:?}", std::process::id(), std::thread::current().id()
    ));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();

    let source = base.join("source.git");
    let working = base.join("working");
    let cache = base.join("cache");
    fs::create_dir_all(&cache).unwrap();
    git(&["init", "--bare", source.to_str().unwrap()]);
    git(&["clone", source.to_str().unwrap(), working.to_str().unwrap()]);
    git(&["-C", working.to_str().unwrap(), "config", "user.name", "Test"]);
    git(&["-C", working.to_str().unwrap(), "config", "user.email", "test@example.invalid"]);

    fs::write(working.join("sample"), "first").unwrap();
    git(&["-C", working.to_str().unwrap(), "add", "sample"]);
    git(&["-C", working.to_str().unwrap(), "commit", "-m", "first"]);
    git(&["-C", working.to_str().unwrap(), "push", "origin", "HEAD"]);

    // The low-level library API accepts explicit paths and can test local file
    // sources without network access.
    let repo = gitcache::Repository {
        url: format!("file://{}", source.display()),
        relative_path: PathBuf::from("localhost/owner/sample.git"),
    };
    gitcache::sync_one(&cache, &repo).unwrap();
    let mirror = cache.join(&repo.relative_path);
    assert!(mirror.join("HEAD").exists());

    fs::write(working.join("sample"), "second").unwrap();
    git(&["-C", working.to_str().unwrap(), "commit", "-am", "second"]);
    git(&["-C", working.to_str().unwrap(), "push", "origin", "HEAD"]);
    gitcache::sync_one(&cache, &repo).unwrap();

    let output = Command::new("git")
        .args(["--git-dir", mirror.to_str().unwrap(), "show", "HEAD:sample"])
        .output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"second");

    let urls = vec!["https://github.com/acme/sample.git".to_owned()];
    let config = gitcache::gitconfig(&cache, &urls).unwrap();
    assert!(config.contains("insteadOf = \"https://github.com/acme/sample.git\""));
    assert!(config.contains("file://"));
    let mapped = gitcache::repository_for(&urls[0]).unwrap();
    assert_eq!(mapped.relative_path, PathBuf::from("github.com/acme/sample.git"));

    fs::remove_dir_all(base).unwrap();
}
