// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use std::{env, path::PathBuf, process, sync::atomic::{AtomicUsize, Ordering}, time::Duration};
use gitcache::CacheOptions;

fn main() {
    if let Err(e) = run() {
        eprintln!("gitcache: {e}");
        process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let manifest = PathBuf::from(args.next().ok_or("usage: gitcache <manifest.json> <cache-dir> [workers] [timeout-seconds] [upstream-config]")?);
    let root = PathBuf::from(args.next().ok_or("missing cache-dir")?);
    let mut options = CacheOptions::default();
    if let Some(value) = args.next() { options.workers = value.to_str().ok_or("invalid workers")?.parse()?; }
    if let Some(value) = args.next() { options.timeout = Duration::from_secs(value.to_str().ok_or("invalid timeout")?.parse()?); }
    options.upstream_config = args.next().map(PathBuf::from);
    if args.next().is_some() { return Err("too many arguments".into()); }
    let urls = gitcache::load_entries(&manifest)?;
    let total = urls.len();
    let done = AtomicUsize::new(0);
    let results = gitcache::cache::populate_entries(&root, &urls, &options, move |item| {
        let n = done.fetch_add(1, Ordering::Relaxed) + 1;
        match &item.result {
            Ok(()) => eprintln!("[{n}/{total}] OK {}", item.url),
            Err(e) => eprintln!("[{n}/{total}] FAIL {}: {e}", item.url),
        }
    })?;
    let failed = results.iter().filter(|r| r.result.is_err()).count();
    if failed != 0 { return Err(format!("{failed} repositories failed; configuration not published").into()); }
    eprintln!("{} repositories; config: {}", results.len(), root.join("gitconfig").display());
    Ok(())
}
