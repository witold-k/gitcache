// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use gitcache::cache::sync_all;
use std::path::Path;

#[test]
fn rejects_duplicate_destinations_before_io() {
    let urls = vec!["https://host/a.git".to_owned(); 2];
    assert!(sync_all(Path::new("unused"), &urls, 1).is_err());
}

#[cfg(unix)]
#[test]
fn file_url_escapes_special_characters() {
    assert_eq!(gitcache::git::file_url(Path::new("/tmp/a b%#")).unwrap(),
        "file:///tmp/a%20b%25%23");
}

#[test]
fn persistent_lock_is_reusable() {
    use std::{fs, time::{SystemTime, UNIX_EPOCH}};
    let root = std::env::temp_dir().join(format!("gitcache-lock-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(root.join(".gitcache")).unwrap();
    let path = root.join(".gitcache/publish.lock");
    let file = fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).unwrap();
    file.try_lock().unwrap();
    let options = gitcache::CacheOptions::default();
    assert!(gitcache::cache::populate(&root, &[], &options, |_| {}).is_err());
    file.unlock().expect("release test publication lock");
    drop(file);
    gitcache::cache::populate(&root, &[], &options, |_| {}).expect("reacquire released publication lock");
    assert!(path.exists());
    gitcache::cache::populate(&root, &[], &options, |_| {}).expect("reuse publication lock after cache drop");
    fs::remove_dir_all(root).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn offline_population_alias_clone_and_failed_refresh() {
    use gitcache::{CacheOptions, ManifestEntry, cache::populate_entries};
    use std::{fs, process::Command, time::{SystemTime, UNIX_EPOCH}};
    let base = std::env::temp_dir().join(format!("gitcache-e2e-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir_all(&base).unwrap();
    let git = |args: &[&str], config: &Path| {
        let out = Command::new("git").args(args)
            .env("GIT_CONFIG_GLOBAL", config).env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_COUNT", "0").env("GIT_TERMINAL_PROMPT", "0")
            .output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        out.stdout
    };
    let work = base.join("source");
    let empty = base.join("empty-config");
    fs::write(&empty, "").unwrap();
    git(&["init", "-b", "main", work.to_str().unwrap()], &empty);
    fs::write(work.join("sample"), "cached content").unwrap();
    git(&["-C", work.to_str().unwrap(), "add", "sample"], &empty);
    git(&["-C", work.to_str().unwrap(), "-c", "user.name=Test", "-c",
        "user.email=test@example.invalid", "commit", "-m", "initial"], &empty);
    let primary = "https://cache-test.invalid/org/repo.git";
    let alias = "git@cache-test.invalid:org/repo.git";
    let upstream = base.join("upstream-config");
    fs::write(&upstream, format!("[url \"{}\"]\n insteadOf = {}\n",
        gitcache::git::file_url(&work).unwrap(), primary)).unwrap();
    let root = base.join("cache with space");
    let entries = vec![ManifestEntry { url: primary.into(), aliases: vec![alias.into()] }];
    let options = CacheOptions { workers: 2, upstream_config: Some(upstream.clone()), ..Default::default() };
    let results = populate_entries(&root, &entries, &options, |_| {}).unwrap();
    assert_eq!(results.len(), 1);
    assert!(results[0].result.is_ok(), "{:?}", results[0].result);
    let config = root.join("gitconfig");
    let before = fs::read(&config).unwrap();
    for (i, url) in [primary, alias].into_iter().enumerate() {
        let checkout = base.join(format!("checkout-{i}"));
        git(&["clone", url, checkout.to_str().unwrap()], &config);
        assert_eq!(fs::read_to_string(checkout.join("sample")).unwrap(), "cached content");
    }
    // Make the configured upstream unavailable without accessing the network.
    fs::rename(&work, base.join("unavailable")).unwrap();
    let results = populate_entries(&root, &entries, &options, |_| {}).unwrap();
    assert!(results[0].result.is_err());
    assert_eq!(fs::read(&config).unwrap(), before);
    assert!(root.join("cache-test.invalid/org/repo.git/HEAD").exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn reserved_cache_namespaces() {
    for host in [".gitcache", "gitconfig", ".gitcache-publish-lock"] {
        assert!(gitcache::repository_for(&format!("https://{host}/org/repo.git")).is_err());
    }
}

#[test]
fn git_environment_isolation() {
    use std::process::Command;
    // Run the existing offline integration test in a separate process so the
    // hostile environment cannot race with other tests.
    if std::env::var_os("GITCACHE_ISOLATION_CHILD").is_some() { return; }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "isolated_checkout_probe"])
        .env("GITCACHE_ISOLATION_CHILD", "1")
        .env("GIT_DIR", "/nonexistent/gitcache-test")
        .env("GIT_CONFIG_PARAMETERS", "'invalid'")
        .output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
}

#[test]
fn isolated_checkout_probe() {
    if std::env::var_os("GITCACHE_ISOLATION_CHILD").is_none() { return; }
    let root = std::env::temp_dir().join(format!("gitcache-isolation-{}", std::process::id()));
    gitcache::runcommand::run_with_removed_env(
        std::ffi::OsStr::new("git"),
        &[std::ffi::OsStr::new("init"), root.as_os_str()], &[],
        &["GIT_DIR", "GIT_CONFIG_PARAMETERS"],
        Default::default(), Default::default()).unwrap();
    gitcache::git::validate_checkout(&root).unwrap();
    std::fs::remove_dir_all(root).unwrap();
}


#[test]
fn concurrent_cache_writer_is_rejected() {
    use std::{fs, process::Command, time::{SystemTime, UNIX_EPOCH}};
    let root = std::env::temp_dir().join(format!("gitcache-contention-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir_all(root.join(".gitcache")).unwrap();
    let lock = fs::OpenOptions::new().read(true).write(true).create_new(true)
        .open(root.join(".gitcache/publish.lock")).unwrap();
    lock.try_lock().unwrap();
    let manifest = root.join("repos.json");
    fs::write(&manifest, "[]").unwrap();
    let run = || Command::new(env!("CARGO_BIN_EXE_gitcache")).arg(&manifest).arg(&root).output().unwrap();
    let blocked = run();
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("cannot acquire lock"));
    assert!(!root.join("gitconfig").exists());
    lock.unlock().unwrap();
    drop(lock);
    let allowed = run();
    assert!(allowed.status.success(), "{:?}", allowed);
    assert!(root.join("gitconfig").exists());
    fs::remove_dir_all(root).unwrap();
}
