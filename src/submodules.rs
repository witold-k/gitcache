// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

//! Recursive submodule discovery and cache manifest serialization.
use crate::{CacheError, git};
use std::{collections::{BTreeMap, HashSet}, path::{Component, Path}};

/// Resolve Git's ./ and ../ submodule URLs relative to the parent remote.
pub fn resolve_url(parent: &str, child: &str) -> Result<String, CacheError> {
    if !child.starts_with("./") && !child.starts_with("../") {
        return Ok(child.to_owned());
    }
    let (prefix, path) = if let Some((scheme, rest)) = parent.split_once("://") {
        let (host, path) = rest.split_once('/')
            .ok_or_else(|| CacheError::InvalidUrl(parent.into()))?;
        (format!("{scheme}://{host}/"), path)
    } else {
        let (host, path) = parent.split_once(':')
            .ok_or_else(|| CacheError::InvalidUrl(parent.into()))?;
        (format!("{host}:"), path)
    };
    let mut parts: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    for part in child.split('/') {
        match part {
            "." | "" => {},
            ".." => { if parts.pop().is_none() {
                return Err(CacheError::InvalidUrl(child.into()));
            } },
            value => parts.push(value),
        }
    }
    Ok(format!("{prefix}{}", parts.join("/")))
}

/// Discover all submodules in an initialized recursive checkout.
/// Fail rather than silently omit descendants of an uninitialized submodule.
pub fn collect(root: &Path) -> Result<Vec<String>, CacheError> {
    let root = root.canonicalize()?;
    git::validate_checkout(&root)?;
    let parent = git::default_remote_url(&root)?;
    let mut seen = HashSet::new();
    let mut urls = BTreeMap::new();
    visit(&root, parent.as_deref(), &mut seen, &mut urls)?;
    let mut entries: Vec<_> = urls.into_iter().collect();
    entries.sort_by(|(a, _), (b, _)| compare_paths(a, b));
    Ok(entries.into_iter().map(|(_, url)| url).collect())
}

fn visit(
    root: &Path, parent: Option<&str>, seen: &mut HashSet<std::path::PathBuf>,
    urls: &mut BTreeMap<std::path::PathBuf, String>,
) -> Result<(), CacheError> {
    if !seen.insert(root.canonicalize()?) {
        return Err(CacheError::InvalidCache(format!("repeated submodule checkout: {}", root.display())));
    }
    for (path, raw) in git::submodule_entries(root)? {
        if path.as_os_str().is_empty() || !path.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(CacheError::InvalidCache(format!("unsafe submodule path: {}", path.display())));
        }
        let url = if raw.starts_with("./") || raw.starts_with("../") {
            resolve_url(parent.ok_or_else(|| CacheError::InvalidUrl("relative submodule URL without parent origin".into()))?, &raw)?
        } else { raw };
        let repo = git::repository_for(&url)?;
        if let Some(previous) = urls.insert(repo.relative_path, url.clone())
            && previous != url
        {
            return Err(CacheError::InvalidUrl(format!("conflicting cache aliases: {previous} and {url}")));
        }
        let checkout = root.join(path);
        if !checkout.join(".git").exists() || !checkout.canonicalize()?.starts_with(root) {
            return Err(CacheError::InvalidCache(format!(
                "submodule not initialized or outside checkout: {}; run git submodule update --init --recursive",
                checkout.display()
            )));
        }
        git::validate_checkout(&checkout)?;
        let effective = git::default_remote_url(&checkout)?;
        visit(&checkout, effective.as_deref().or(Some(&url)), seen, urls)?;
    }
    Ok(())
}

pub(crate) fn quote(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c <= '\u{1f}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Serialize URLs using the same schema as parse_manifest.
pub fn to_json(urls: &[String]) -> String {
    let entries: Vec<_> = urls.iter().map(|u| format!("  {{ \"url\": {} }}", quote(u))).collect();
    format!("[\n{}\n]\n", entries.join(",\n"))
}

/// Compare paths alphabetically from the leaf towards the root.
pub fn compare_paths(a: &Path, b: &Path) -> std::cmp::Ordering {
    a.components().rev().cmp(b.components().rev())
}
