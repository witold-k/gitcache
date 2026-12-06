// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

//! Read buildscripts FetcherList JSON files and export native Git cache manifests.
use crate::{CacheError, Parser};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

/// A buildscripts FetcherEntry. Fields are deliberately distinct from cache ManifestEntry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FetcherEntry {
    pub dir: String,
    pub url: String,
    pub tool: String,
    pub branch: String,
    pub commit: String,
    pub freeze: bool,
    pub recurse_submodules: bool,
}

/// Parse the JSON array consumed by buildscripts/python/lib/fetcher.py.
pub fn parse(input: &str) -> Result<Vec<FetcherEntry>, CacheError> {
    let mut p = Parser { input: input.as_bytes(), pos: 0 };
    p.expect(b'[')?;
    p.space();
    let mut result = Vec::new();
    if p.take(b']') {
        p.finish()?;
        return Ok(result);
    }
    loop {
        p.expect(b'{')?;
        let mut dir = None;
        let mut url = None;
        let mut tool = None;
        let mut branch = None;
        let mut commit = None;
        let mut freeze = None;
        let mut sm = None;
        loop {
            let key = p.string()?;
            p.expect(b':')?;
            match key.as_str() {
                "dir" if dir.is_none() => dir = Some(p.string()?),
                "url" if url.is_none() => url = Some(p.string()?),
                "tool" if tool.is_none() => tool = Some(p.string()?),
                "branch" if branch.is_none() => branch = Some(p.string()?),
                "commit" if commit.is_none() => commit = Some(p.string()?),
                "freeze" if freeze.is_none() => freeze = Some(parse_bool(&mut p)?),
                "sm" if sm.is_none() => sm = Some(parse_bool_or_string(&mut p)?),
                _ => return Err(p.err("unknown or duplicate fetcher entry field")),
            }
            p.space();
            if p.take(b'}') {
                break;
            }
            p.expect(b',')?;
        }
        let entry = FetcherEntry {
            dir: dir.ok_or_else(|| p.err("missing dir"))?,
            url: url.ok_or_else(|| p.err("missing url"))?,
            tool: tool.ok_or_else(|| p.err("missing tool"))?,
            branch: branch.ok_or_else(|| p.err("missing branch"))?,
            commit: commit.ok_or_else(|| p.err("missing commit"))?,
            freeze: freeze.ok_or_else(|| p.err("missing freeze"))?,
            recurse_submodules: sm.unwrap_or(false),
        };
        if !matches!(entry.tool.as_str(), "." | "git" | "hg" | "svn" | "wget" | "rsync" | "(None)") {
            return Err(p.err("unknown fetcher tool"));
        }
        result.push(entry);
        p.space();
        if p.take(b']') {
            break;
        }
        p.expect(b',')?;
    }
    p.finish()?;
    Ok(result)
}

fn parse_bool(p: &mut Parser<'_>) -> Result<bool, CacheError> {
    p.space();
    if take_literal(p, b"true") {
        Ok(true)
    } else if take_literal(p, b"false") {
        Ok(false)
    } else {
        Err(p.err("expected JSON boolean"))
    }
}

fn parse_bool_or_string(p: &mut Parser<'_>) -> Result<bool, CacheError> {
    p.space();
    if p.input.get(p.pos) == Some(&b'"') {
        match p.string()?.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(p.err("expected boolean or boolean string")),
        }
    } else {
        parse_bool(p)
    }
}

fn take_literal(p: &mut Parser<'_>, literal: &[u8]) -> bool {
    if p.input.get(p.pos..p.pos + literal.len()) == Some(literal) {
        p.pos += literal.len();
        true
    } else {
        false
    }
}

fn quote(value: &str) -> String {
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

/// Emit the same top-level array and field names expected by buildscripts FetcherList.fromJson.
pub fn to_json(entries: &[FetcherEntry]) -> String {
    let mut out = String::from("[\n");
    for (index, entry) in entries.iter().enumerate() {
        if index != 0 {
            out.push_str(",\n");
        }
        out.push_str(&format!(
            "  {{\"dir\": {}, \"url\": {}, \"tool\": {}, \"branch\": {}, \"commit\": {}, \"freeze\": {}, \"sm\": {}}}",
            quote(&entry.dir),
            quote(&entry.url),
            quote(&entry.tool),
            quote(&entry.branch),
            quote(&entry.commit),
            entry.freeze,
            entry.recurse_submodules
        ));
    }
    out.push_str("\n]\n");
    out
}

/// Recognize fetcher arrays by their characteristic field names.
/// This is a conservative signature, not a substitute for strict parsing.
fn looks_like_fetcher(data: &str) -> bool {
    let data = data.trim_start();
    if !data.starts_with('[') {
        return false;
    }
    let fields = ["dir", "url", "tool", "branch", "commit", "freeze", "sm"];
    let count = fields.iter().filter(|field| {
        let key = format!("\"{field}\"");
        data.match_indices(&key).any(|(index, _)| {
            data[index + key.len()..].trim_start().starts_with(':')
        })
    }).count();
    count >= 3
}

/// Collect both .module (requested) and .modules (legacy buildscripts output).
/// Directory symlinks are not traversed. Identical records are deduplicated and
/// differing metadata for the same (dir, url, branch, commit) identity causes an error.
fn visit_entries(root: &Path, mut visit: impl FnMut(FetcherEntry, &Path) -> Result<(), CacheError>) -> Result<(), CacheError> {
    if !root.is_dir() {
        return Err(CacheError::Manifest(format!("not a directory: {}", root.display())));
    }
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let ty = item.file_type()?;
            let path = item.path();
            if ty.is_dir() {
                dirs.push(path);
            } else if ty.is_file() {
                let name = path.file_name().and_then(OsStr::to_str).unwrap_or("");
                if name.ends_with(".module") || name.ends_with(".modules") {
                    files.push(path);
                }
            }
        }
    }
    files.sort();
    for path in files {
        let bytes = fs::read(&path)?;
        let Ok(data) = std::str::from_utf8(&bytes) else { continue; };
        let data = data.strip_prefix('\u{feff}').unwrap_or(data);
        let entries = match parse(data) {
            Ok(entries) => entries,
            Err(e) if looks_like_fetcher(data) => {
                return Err(CacheError::Manifest(format!("{}: {e}", path.display())));
            }
            Err(_) => continue,
        };
        for entry in entries {
            if entry.tool == "git" {
                crate::repository_for(&entry.url).map_err(|e| CacheError::Manifest(
                    format!("{}: Git URL {:?}: {e}", path.display(), entry.url)
                ))?;
            }
            visit(entry, &path)?;
        }
    }
    Ok(())
}

/// Collect full fetcher records, retaining strict metadata conflict detection.
pub fn collect(root: &Path) -> Result<Vec<FetcherEntry>, CacheError> {
    let mut merged: BTreeMap<(String, String, String, String), (FetcherEntry, PathBuf)> = BTreeMap::new();
    visit_entries(root, |entry, path| {
        let key = (entry.dir.clone(), entry.url.clone(), entry.branch.clone(), entry.commit.clone());
        match merged.get(&key) {
            Some((existing, _)) if existing == &entry => {},
            Some((_, source)) => return Err(CacheError::Manifest(format!(
                "conflicting fetcher record {:?}: {} and {}", key, source.display(), path.display()
            ))),
            None => { merged.insert(key, (entry, path.to_path_buf())); }
        }
        Ok(())
    })?;
    Ok(merged.into_values().map(|(entry, _)| entry).collect())
}

/// Project Git URLs independently of fetcher checkout metadata.
pub fn manifest_entries(root: &Path) -> Result<Vec<crate::ManifestEntry>, CacheError> {
    let mut urls = std::collections::BTreeSet::new();
    visit_entries(root, |entry, _| {
        if entry.tool == "git" { urls.insert(entry.url); }
        Ok(())
    })?;
    crate::manifest::sorted_entries(urls.into_iter()
        .map(|url| crate::ManifestEntry { url, aliases: Vec::new() }).collect())
}

pub fn export(root: &Path, output: &Path) -> Result<usize, CacheError> {
    let entries = manifest_entries(root)?;
    crate::manifest::write_entries(output, &entries)?;
    Ok(entries.len())
}
