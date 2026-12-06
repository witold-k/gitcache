// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

//! Cache synchronization and parallel scheduling.
use crate::{CacheError, CacheOptions, CacheLock, StagingDirectory, Repository, SyncResult, git, repository_for};
use std::{collections::HashSet, fs, io, path::{Component, Path}, sync::{Arc, Mutex}};
use threadpool::ThreadPool;

fn ensure_no_symlinks(root: &Path, relative: &Path) -> Result<(), CacheError> {
    if relative.as_os_str().is_empty() { return Err(CacheError::InvalidCache("empty cache path".into())); }
    let mut p = root.to_path_buf();
    for part in relative.components() {
        if let Component::Normal(name) = part {
            p.push(name);
            match fs::symlink_metadata(&p) {
                Ok(m) if m.file_type().is_symlink() => {
                    return Err(CacheError::InvalidCache(format!("symlink in cache path: {}", p.display())))
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        } else {
            return Err(CacheError::InvalidCache("non-relative cache path".into()));
        }
    }
    Ok(())
}

// The repository argument may be constructed by repository_for or manually by library users.
pub fn sync_one(root: &Path, repo: &Repository) -> Result<(), CacheError> {
    sync_one_with_options(root, repo, &CacheOptions::default())
}

pub fn sync_one_with_options(root: &Path, repo: &Repository, options: &CacheOptions) -> Result<(), CacheError> {
    ensure_no_symlinks(root, &repo.relative_path)?;
    if repo.relative_path.components().next().is_some_and(|p| matches!(p.as_os_str().to_str(), Some(".gitcache" | "gitconfig" | ".gitcache-publish-lock"))) {
        return Err(CacheError::InvalidCache("reserved cache namespace".into()));
    }
    let dest = root.join(&repo.relative_path);
    let parent = dest.parent().ok_or_else(|| CacheError::InvalidCache("missing cache parent".into()))?;
    fs::create_dir_all(parent)?;
    let mut lock_relative = std::path::PathBuf::from(".gitcache/locks");
    // A directory per component and a fixed terminal filename avoid suffix collisions.
    for part in repo.relative_path.components() {
        let Component::Normal(name) = part else { unreachable!() };
        let mut encoded = std::ffi::OsString::from("p-");
        encoded.push(name);
        lock_relative.push(encoded);
    }
    lock_relative.push("lock");
    ensure_no_symlinks(root, &lock_relative)?;
    fs::create_dir_all(root.join(lock_relative.parent().unwrap()))?;
    let _lock = CacheLock::acquire(&root.join(lock_relative))?;
    if dest.exists() {
        if !dest.is_dir() {
            return Err(CacheError::InvalidCache(format!("not a directory: {}", dest.display())));
        }
        if !git::is_bare(&dest)? {
            return Err(CacheError::InvalidCache(format!("not a bare Git repository: {}", dest.display())));
        }
        git::fetch_mirror_with_options(&repo.url, &dest, options)?;
    } else {
        let parent = dest.parent()
            .ok_or_else(|| CacheError::InvalidCache("missing cache parent".into()))?;
        fs::create_dir_all(parent)?;
        let staging = StagingDirectory::new(parent)?;
        git::clone_mirror_with_options(&repo.url, &staging.path, options)?;
        if !git::is_bare(&staging.path)? { return Err(CacheError::InvalidCache("clone is not bare".into())); }
        fs::rename(&staging.path, &dest)?;
    }
    Ok(())
}

// Run independent syncs with the external threadpool crate; preserve manifest order.
pub fn sync_all(root: &Path, urls: &[String], workers: usize) -> Result<Vec<SyncResult>, CacheError> {
    sync_with_options(root, urls, &CacheOptions { workers, ..Default::default() }, |_| {})
}

pub fn sync_with_options<F>(root: &Path, urls: &[String], options: &CacheOptions, progress: F) -> Result<Vec<SyncResult>, CacheError>
where F: Fn(&SyncResult) + Send + Sync + 'static {
    if options.workers == 0 { return Err(CacheError::Pool("workers must be positive".into())); }
    let mut repositories = Vec::new();
    let mut destinations = HashSet::new();
    for url in urls {
        let repo = repository_for(url)?;
        if destinations.iter().any(|p: &std::path::PathBuf| p.starts_with(&repo.relative_path) || repo.relative_path.starts_with(p)) || !destinations.insert(repo.relative_path.clone()) {
            return Err(CacheError::InvalidCache(format!(
                "duplicate destination: {}", repo.relative_path.display()
            )));
        }
        repositories.push(repo);
    }

    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    if repositories.is_empty() { return Ok(Vec::new()); }
    let results = Arc::new(Mutex::new(Vec::new()));
    let pool = ThreadPool::new(options.workers).map_err(|e| CacheError::Pool(e.to_string()))?;
    let progress = Arc::new(progress);
    for (index, repo) in repositories.into_iter().enumerate() {
        let results = Arc::clone(&results);
        let root = root.clone();
        let options = options.clone();
        let progress = Arc::clone(&progress);
        pool.execute(move || {
            let result = sync_one_with_options(&root, &repo, &options);
            let item = SyncResult { url: repo.url, result };
            progress(&item);
            results.lock().unwrap().push((index, item));
        }).map_err(|e| CacheError::Pool(e.to_string()))?;
    }
    pool.join().map_err(|e| CacheError::Pool(e.to_string()))?;
    let mut results = Arc::try_unwrap(results)
        .map_err(|_| CacheError::Pool("result queue still shared".into()))?
        .into_inner().map_err(|_| CacheError::Pool("result queue poisoned".into()))?;
    results.sort_by_key(|(i, _)| *i);
    Ok(results.into_iter().map(|(_, r)| r).collect())
}


impl Default for CacheOptions {
    fn default() -> Self {
        Self { workers: 16, timeout: std::time::Duration::from_secs(1800), upstream_config: None }
    }
}

impl CacheLock {
    fn acquire(path: &Path) -> Result<Self, CacheError> {
        let file = fs::OpenOptions::new().read(true).write(true).create(true)
            .truncate(false).open(path)?;
        file.try_lock().map_err(|e| CacheError::InvalidCache(
            format!("cannot acquire lock {}: {e}", path.display())))?;
        Ok(Self { _file: file })
    }
}
impl Drop for CacheLock {
    fn drop(&mut self) {
        // Explicitly release the advisory lock even if a concurrent fork
        // temporarily inherited the open file description.
        let _ = self._file.unlock();
    }
}
impl StagingDirectory {
    fn new(parent: &Path) -> Result<Self, CacheError> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        loop {
            let path = parent.join(format!(".gitcache-stage-{}-{}", std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
}
impl Drop for StagingDirectory {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.path); }
}

/// Synchronize and publish the configuration only if all jobs succeed.
pub fn populate<F>(root: &Path, urls: &[String], options: &CacheOptions, progress: F)
    -> Result<Vec<SyncResult>, CacheError>
where F: Fn(&SyncResult) + Send + Sync + 'static {
    let entries: Vec<_> = urls.iter().map(|url| crate::ManifestEntry { url: url.clone(), aliases: Vec::new() }).collect();
    populate_entries(root, &entries, options, progress)
}

pub fn populate_entries<F>(root: &Path, entries: &[crate::ManifestEntry], options: &CacheOptions, progress: F)
    -> Result<Vec<SyncResult>, CacheError>
where F: Fn(&SyncResult) + Send + Sync + 'static {
    crate::manifest::validate_entries(entries)?;
    let urls: Vec<_> = entries.iter().map(|entry| entry.url.clone()).collect();
    fs::create_dir_all(root)?;
    ensure_no_symlinks(root, Path::new(".gitcache/publish.lock"))?;
    fs::create_dir_all(root.join(".gitcache"))?;
    let _lock = CacheLock::acquire(&root.join(".gitcache/publish.lock"))?;
    let results = sync_with_options(root, &urls, options, progress)?;
    if results.iter().all(|r| r.result.is_ok()) {
        let staging = StagingDirectory::new(root)?;
        let file = staging.path.join("gitconfig");
        fs::write(&file, git::gitconfig_entries(root, entries)?)?;
        fs::rename(file, root.join("gitconfig"))?;
    }
    Ok(results)
}
