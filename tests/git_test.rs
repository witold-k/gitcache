// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use std::{fs, path::PathBuf, process::Command};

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
fn mirror_clone_and_fetch() {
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
    fs::create_dir_all(cache.join(&repo.relative_path).parent().unwrap()).unwrap();
    gitcache::git::clone_mirror(&repo.url, &cache.join(&repo.relative_path)).unwrap();
    let mirror = cache.join(&repo.relative_path);
    assert!(mirror.join("HEAD").exists());

    fs::write(working.join("sample"), "second").unwrap();
    git(&["-C", working.to_str().unwrap(), "commit", "-am", "second"]);
    git(&["-C", working.to_str().unwrap(), "push", "origin", "HEAD"]);
    gitcache::git::fetch_mirror(&repo.url, &mirror).unwrap();

    let output = Command::new("git")
        .args(["--git-dir", mirror.to_str().unwrap(), "show", "HEAD:sample"])
        .output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"second");

    assert!(gitcache::git::is_bare(&mirror).unwrap());
    fs::remove_dir_all(base).unwrap();
}
