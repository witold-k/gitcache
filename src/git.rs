// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

//! Git command construction, execution policy and output interpretation.
use crate::{CacheError, CacheOptions, CommandOptions, CommandResult, runcommand};
use std::{ffi::OsStr, path::Path};

fn execute(args: &[&OsStr]) -> Result<CommandResult, CacheError> {
    execute_with_options(args, &CacheOptions::default())
}

fn execute_with_options(args: &[&OsStr], options: &CacheOptions) -> Result<CommandResult, CacheError> {
    let global = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let env = [
        (OsStr::new("GIT_CONFIG_NOSYSTEM"), OsStr::new("1")),
        (OsStr::new("GIT_CONFIG_GLOBAL"), options.upstream_config.as_deref().map(Path::as_os_str).unwrap_or(OsStr::new(global))),
        (OsStr::new("GIT_CONFIG_COUNT"), OsStr::new("0")),
        (OsStr::new("GIT_TERMINAL_PROMPT"), OsStr::new("0")),
    ];
    let remove = ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG", "GIT_PREFIX", "GIT_NAMESPACE", "GIT_SHALLOW_FILE", "GIT_QUARANTINE_PATH",
        "GIT_GRAFT_FILE", "GIT_REPLACE_REF_BASE", "GIT_IMPLICIT_WORK_TREE"];
    let output = runcommand::run_with_removed_env(OsStr::new("git"), args, &env, &remove,
        CommandOptions { cwd: None, timeout: Some(options.timeout) }, crate::CaptureOptions::default())?;
    if output.timed_out {
        return Err(CacheError::Git { url: "git".into(),
            message: format!("command timed out after {:?}: {}", output.duration,
                String::from_utf8_lossy(&output.stderr)) });
    }
    if output.stdout_truncated || output.stderr_truncated {
        return Err(CacheError::Git { url: "git".into(), message: "command output exceeded capture limit".into() });
    }
    Ok(output)
}

fn checked_with_options(url: &str, args: &[&OsStr], options: &CacheOptions) -> Result<(), CacheError> {
    let output = execute_with_options(args, options)?;
    if !output.status.success() {
        return Err(CacheError::Git {
            url: url.into(),
            message: format!(
                "{}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        });
    }
    Ok(())
}

pub fn is_bare(path: &Path) -> Result<bool, CacheError> {
    let output = execute(&[
        OsStr::new("-C"), path.as_os_str(),
        OsStr::new("rev-parse"), OsStr::new("--is-bare-repository"),
    ])?;
    Ok(output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "true")
}

pub fn clone_mirror(url: &str, path: &Path) -> Result<(), CacheError> {
    clone_mirror_with_options(url, path, &CacheOptions::default())
}
pub fn clone_mirror_with_options(url: &str, path: &Path, options: &CacheOptions) -> Result<(), CacheError> {
    checked_with_options(url, &[
        OsStr::new("clone"), OsStr::new("--mirror"), OsStr::new("--"),
        OsStr::new(url), path.as_os_str(),
    ], options)
}

pub fn fetch_mirror(url: &str, path: &Path) -> Result<(), CacheError> {
    fetch_mirror_with_options(url, path, &CacheOptions::default())
}
pub fn fetch_mirror_with_options(url: &str, path: &Path, options: &CacheOptions) -> Result<(), CacheError> {
    if config_value(path, "remote.origin.url")?.as_deref() != Some(url)
        || config_value(path, "remote.origin.fetch")?.as_deref() != Some("+refs/*:refs/*") {
        return Err(CacheError::InvalidCache(format!("origin or mirror refspec mismatch: {}", path.display())));
    }
    checked_with_options(url, &[
        OsStr::new("-C"), path.as_os_str(), OsStr::new("remote"),
        OsStr::new("update"), OsStr::new("--prune"), OsStr::new("origin"),
    ], options)
}

use crate::Repository;
use std::{collections::BTreeMap, path::PathBuf};

fn clean_segment(s: &str) -> Result<&str, CacheError> {
    if s.is_empty() || matches!(s, "." | "..") || s.starts_with('-')
        || s.chars().any(|c| matches!(c, '\\' | ':' | '?' | '#' | '%' | '@' | '\0') || c.is_control())
    {
        return Err(CacheError::InvalidUrl(format!("unsafe path component '{s}'")));
    }
    Ok(s)
}

// Preserve host/namespace/repository.git under the cache root.
pub fn repository_for(url: &str) -> Result<Repository, CacheError> {
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        if !matches!(scheme, "http" | "https" | "ssh" | "git") {
            return Err(CacheError::InvalidUrl(format!("unsupported protocol '{scheme}'")));
        }
        let (authority, path) = rest.split_once('/')
            .ok_or_else(|| CacheError::InvalidUrl("missing repository path".into()))?;
        let hostname = authority.rsplit('@').next().unwrap_or("");
        if hostname.contains(':') || hostname.is_empty() {
            return Err(CacheError::InvalidUrl("unsupported or empty hostname".into()));
        }
        (hostname, path)
    } else if let Some((authority, path)) = url.split_once(':') {
        let (user, hostname) = authority.split_once('@')
            .ok_or_else(|| CacheError::InvalidUrl("unsupported URL".into()))?;
        if user.is_empty() || hostname.is_empty() {
            return Err(CacheError::InvalidUrl("invalid SCP-style URL".into()));
        }
        (hostname, path)
    } else {
        return Err(CacheError::InvalidUrl("expected absolute Git URL".into()));
    };

    clean_segment(host)?;
    if matches!(host, ".gitcache" | "gitconfig" | ".gitcache-publish-lock") {
        return Err(CacheError::InvalidUrl("reserved cache namespace".into()));
    }
    let path = path.trim_end_matches('/');
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() < 2 {
        return Err(CacheError::InvalidUrl("expected namespace/repository".into()));
    }
    let mut relative = PathBuf::from(host);
    for (i, segment) in segments.iter().enumerate() {
        let final_name;
        let segment = if i == segments.len() - 1 {
            let stem = segment.strip_suffix(".git").unwrap_or(segment);
            clean_segment(stem)?;
            final_name = format!("{stem}.git");
            final_name.as_str()
        } else { segment };
        relative.push(clean_segment(segment)?);
    }
    Ok(Repository { url: url.to_owned(), relative_path: relative })
}

fn git_quoted(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

// Generate an include-ready Git config mapping each source URL to its bare mirror.
pub fn gitconfig(root: &Path, urls: &[String]) -> Result<String, CacheError> {
    let entries: Vec<_> = urls.iter().map(|url| crate::ManifestEntry { url: url.clone(), aliases: Vec::new() }).collect();
    gitconfig_entries(root, &entries)
}

pub fn gitconfig_entries(root: &Path, entries: &[crate::ManifestEntry]) -> Result<String, CacheError> {
    crate::manifest::validate_entries(entries)?;
    let root = root.canonicalize()?;
    let mut rules = BTreeMap::new();
    for entry in entries {
        let repo = repository_for(&entry.url)?;
        let local = file_url(&root.join(repo.relative_path))?;
        for url in std::iter::once(&entry.url).chain(&entry.aliases) {
            rules.insert(url.clone(), local.clone());
        }
    }
    let mut config = String::from("# Generated by gitcache; include in your Git configuration.\n");
    for (original, local) in rules {
        config.push_str(&format!(
            "[url {}]\n\tinsteadOf = {}\n",
            git_quoted(&local), git_quoted(&original)
        ));
    }
    Ok(config)
}


/// Read a Git configuration value without applying URL rewrite rules.
pub fn config_value(path: &Path, key: &str) -> Result<Option<String>, CacheError> {
    let output = execute(&[
        OsStr::new("-C"), path.as_os_str(), OsStr::new("config"),
        OsStr::new("--local"), OsStr::new("--get"), OsStr::new(key),
    ])?;
    if output.status.code() == Some(1) { return Ok(None); }
    if !output.status.success() {
        return Err(CacheError::Git { url: path.display().to_string(),
            message: String::from_utf8_lossy(&output.stderr).into_owned() });
    }
    let value = String::from_utf8(output.stdout)
        .map_err(|e| CacheError::Manifest(e.to_string()))?;
    Ok(Some(value.trim_end_matches(['\r', '\n']).to_owned()))
}

/// Return (path, URL) pairs declared in a working tree's .gitmodules.
pub fn submodule_entries(path: &Path) -> Result<Vec<(PathBuf, String)>, CacheError> {
    if !path.join(".gitmodules").exists() { return Ok(Vec::new()); }
    let output = execute(&[
        OsStr::new("-C"), path.as_os_str(), OsStr::new("config"),
        OsStr::new("--null"), OsStr::new("--file"), OsStr::new(".gitmodules"),
        OsStr::new("--get-regexp"), OsStr::new(r"^submodule\..*\.(path|url)$"),
    ])?;
    if output.status.code() == Some(1) { return Ok(Vec::new()); }
    if !output.status.success() {
        return Err(CacheError::Git { url: path.display().to_string(),
            message: String::from_utf8_lossy(&output.stderr).into_owned() });
    }
    let data = String::from_utf8(output.stdout)
        .map_err(|e| CacheError::Manifest(e.to_string()))?;
    let mut entries = BTreeMap::<String, (Option<PathBuf>, Option<String>)>::new();
    for record in data.split('\0').filter(|s| !s.is_empty()) {
        let (key, value) = record.split_once('\n')
            .ok_or_else(|| CacheError::Manifest("invalid git config record".into()))?;
        let (name, field) = key.rsplit_once('.')
            .ok_or_else(|| CacheError::Manifest("invalid submodule key".into()))?;
        let entry = entries.entry(name.to_owned()).or_default();
        match field {
            "path" => entry.0 = Some(PathBuf::from(value)),
            "url" => entry.1 = Some(value.to_owned()),
            _ => {}
        }
    }
    entries.into_iter().map(|(name, (p, u))| {
        match (p, u) {
            (Some(p), Some(u)) => Ok((p, u)),
            _ => Err(CacheError::Manifest(format!("incomplete submodule {name}"))),
        }
    }).collect()
}

pub fn file_url(path: &Path) -> Result<String, CacheError> {
    if !path.is_absolute() {
        return Err(CacheError::InvalidCache("file URL requires an absolute path".into()));
    }
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = path.to_str().ok_or_else(|| CacheError::InvalidCache("non-Unicode path".into()))?
        .replace('\\', "/").into_bytes();
    let mut url = String::from("file://");
    if !bytes.starts_with(b"/") { url.push('/'); }
    for b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~' | b':') {
            url.push(b as char);
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(url)
}

fn checkout_query(path: &Path, args: &[&str]) -> Result<CommandResult, CacheError> {
    let mut command = vec![OsStr::new("-C"), path.as_os_str()];
    command.extend(args.iter().map(OsStr::new));
    execute(&command)
}

/// Require a valid working tree rooted at exactly this directory.
pub fn validate_checkout(path: &Path) -> Result<(), CacheError> {
    let output = checkout_query(path, &["rev-parse", "--show-toplevel"])?;
    if !output.status.success() {
        return Err(CacheError::InvalidCache(format!("invalid Git checkout: {}", path.display())));
    }
    let bytes = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
    #[cfg(unix)]
    let actual = { use std::os::unix::ffi::OsStrExt; PathBuf::from(OsStr::from_bytes(bytes)) };
    #[cfg(not(unix))]
    let actual = PathBuf::from(String::from_utf8_lossy(bytes).as_ref());
    if actual.canonicalize()? != path.canonicalize()? {
        return Err(CacheError::InvalidCache(format!("not a checkout root: {}", path.display())));
    }
    Ok(())
}

/// Use the current branch's configured remote, otherwise origin.
/// A missing remote URL is returned as None; callers decide whether a fallback is valid.
pub fn default_remote_url(path: &Path) -> Result<Option<String>, CacheError> {
    let branch = checkout_query(path, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    let remote = if branch.status.success() {
        let name = String::from_utf8(branch.stdout).map_err(|e| CacheError::Manifest(e.to_string()))?;
        config_value(path, &format!("branch.{}.remote", name.trim_end_matches('\n')))?
            .unwrap_or_else(|| "origin".into())
    } else if branch.status.code() == Some(1) { "origin".into() }
    else { return Err(CacheError::InvalidCache("cannot determine current branch".into())); };
    if remote == "." { return Err(CacheError::InvalidUrl("local default remote is unsupported".into())); }
    config_value(path, &format!("remote.{remote}.url"))
}
