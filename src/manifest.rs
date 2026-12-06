// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

//! JSON manifest parsing and file loading.
use crate::{CacheError, ManifestEntry, Parser};
use std::{fs, path::Path};

/// Legacy URL-only API; reject aliases rather than silently dropping them.
pub fn parse_manifest(input: &str) -> Result<Vec<String>, CacheError> {
    parse_entries(input)?.into_iter().map(|entry| {
        if entry.aliases.is_empty() { Ok(entry.url) }
        else { Err(CacheError::Manifest("use parse_entries for manifests with aliases".into())) }
    }).collect()
}

pub fn parse_entries(input: &str) -> Result<Vec<ManifestEntry>, CacheError> {
    let mut p = Parser { input: input.as_bytes(), pos: 0 };
    p.expect(b'[')?;
    p.space();
    let mut entries = Vec::new();
    if p.take(b']') { p.finish()?; return Ok(entries); }
    loop {
        p.expect(b'{')?;
        let mut url = None;
        let mut aliases = None;
        loop {
            let key = p.string()?;
            p.expect(b':')?;
            match key.as_str() {
                "url" if url.is_none() => url = Some(p.string()?),
                "aliases" if aliases.is_none() => {
                    p.expect(b'[')?;
                    p.space();
                    let mut values = Vec::new();
                    if !p.take(b']') {
                        loop {
                            values.push(p.string()?);
                            p.space();
                            if p.take(b']') { break; }
                            p.expect(b',')?;
                        }
                    }
                    aliases = Some(values);
                }
                _ => return Err(p.err("unknown or duplicate manifest field")),
            }
            p.space();
            if p.take(b'}') { break; }
            p.expect(b',')?;
        }
        entries.push(ManifestEntry { url: url.ok_or_else(|| p.err("missing url"))?,
            aliases: aliases.unwrap_or_default() });
        p.space();
        if p.take(b']') { break; }
        p.expect(b',')?;
    }
    p.finish()?;
    Ok(entries)
}

pub fn load_entries(path: &Path) -> Result<Vec<ManifestEntry>, CacheError> {
    parse_entries(&fs::read_to_string(path)?)
}

/// Validate explicit aliases and reject ambiguous rewrite ownership before I/O.
pub fn validate_entries(entries: &[ManifestEntry]) -> Result<(), CacheError> {
    let mut owners = std::collections::BTreeMap::new();
    let mut paths = Vec::<std::path::PathBuf>::new();
    for entry in entries {
        let repo = crate::repository_for(&entry.url)?;
        if paths.iter().any(|p| p.starts_with(&repo.relative_path) || repo.relative_path.starts_with(p)) {
            return Err(CacheError::InvalidCache("overlapping primary cache destinations".into()));
        }
        paths.push(repo.relative_path.clone());
        for url in std::iter::once(&entry.url).chain(&entry.aliases) {
            crate::repository_for(url)?;
            if owners.insert(url, &entry.url).is_some() {
                return Err(CacheError::Manifest(format!("duplicate rewrite URL: {url}")));
            }
        }
    }
    Ok(())
}

impl Parser<'_> {
    pub(crate) fn err(&self, message: &str) -> CacheError {
        CacheError::Manifest(format!("{message} at byte {}", self.pos))
    }
    pub(crate) fn space(&mut self) {
        while self.pos < self.input.len() && self.input[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
    pub(crate) fn take(&mut self, b: u8) -> bool {
        if self.input.get(self.pos) == Some(&b) { self.pos += 1; true } else { false }
    }
    pub(crate) fn expect(&mut self, b: u8) -> Result<(), CacheError> {
        self.space();
        if self.take(b) { Ok(()) } else { Err(self.err(&format!("expected '{}'", b as char))) }
    }
    pub(crate) fn finish(&mut self) -> Result<(), CacheError> {
        self.space();
        if self.pos == self.input.len() { Ok(()) } else { Err(self.err("trailing content")) }
    }
    pub(crate) fn string(&mut self) -> Result<String, CacheError> {
        self.space();
        if !self.take(b'"') { return Err(self.err("expected JSON string")); }
        let mut out = String::new();
        loop {
            let start = self.pos;
            while let Some(&b) = self.input.get(self.pos) {
                if b == b'"' || b == b'\\' || b < 0x20 { break; }
                self.pos += 1;
            }
            let chunk = std::str::from_utf8(&self.input[start..self.pos])
                .map_err(|_| self.err("invalid UTF-8"))?;
            out.push_str(chunk);
            let Some(&b) = self.input.get(self.pos) else { return Err(self.err("unterminated string")); };
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let Some(&escaped) = self.input.get(self.pos) else { return Err(self.err("unfinished escape")); };
                    self.pos += 1;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let x = self.hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&x) {
                                if !self.take(b'\\') || !self.take(b'u') {
                                    return Err(self.err("missing low surrogate"));
                                }
                                let y = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&y) {
                                    return Err(self.err("invalid low surrogate"));
                                }
                                0x10000 + (((x - 0xD800) as u32) << 10) + (y - 0xDC00) as u32
                            } else if (0xDC00..=0xDFFF).contains(&x) {
                                return Err(self.err("unexpected low surrogate"));
                            } else { x as u32 };
                            out.push(char::from_u32(code).ok_or_else(|| self.err("invalid Unicode codepoint"))?);
                        }
                        _ => return Err(self.err("invalid string escape")),
                    }
                }
                _ => return Err(self.err("unescaped control character")),
            }
        }
    }
    fn hex4(&mut self) -> Result<u16, CacheError> {
        let mut value = 0u16;
        for _ in 0..4 {
            let Some(&b) = self.input.get(self.pos) else {
                return Err(self.err("short Unicode escape"));
            };
            self.pos += 1;
            value = (value << 4) |
                (b as char).to_digit(16).ok_or_else(|| self.err("invalid Unicode escape"))? as u16;
        }
        Ok(value)
    }
}

pub fn load_manifest(path: &Path) -> Result<Vec<String>, CacheError> {
    parse_manifest(&fs::read_to_string(path)?)
}


/// Merge identical primary URLs and their explicitly declared aliases.
/// Reject ambiguous cache destinations rather than guessing equivalence.
pub fn sorted_entries(entries: Vec<ManifestEntry>) -> Result<Vec<ManifestEntry>, CacheError> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut merged = BTreeMap::<String, BTreeSet<String>>::new();
    for entry in entries {
        let aliases = merged.entry(entry.url.clone()).or_default();
        aliases.extend(entry.aliases.into_iter().filter(|alias| alias != &entry.url));
    }
    let mut keyed = Vec::new();
    for (url, aliases) in merged {
        let path = crate::repository_for(&url)?.relative_path;
        keyed.push((path, ManifestEntry { url, aliases: aliases.into_iter().collect() }));
    }
    keyed.sort_by(|(a, x), (b, y)| crate::submodules::compare_paths(a, b).then_with(|| x.url.cmp(&y.url)));
    let entries: Vec<_> = keyed.into_iter().map(|(_, entry)| entry).collect();
    validate_entries(&entries)?;
    Ok(entries)
}

/// Serialize the native cache manifest, retaining explicit aliases.
pub fn entries_to_json(entries: &[ManifestEntry]) -> String {
    use crate::submodules::quote;
    let rows: Vec<_> = entries.iter().map(|entry| {
        if entry.aliases.is_empty() {
            format!("  {{ \"url\": {} }}", quote(&entry.url))
        } else {
            let aliases = entry.aliases.iter().map(|alias| quote(alias)).collect::<Vec<_>>().join(", ");
            format!("  {{ \"url\": {}, \"aliases\": [{}] }}", quote(&entry.url), aliases)
        }
    }).collect();
    format!("[\n{}\n]\n", rows.join(",\n"))
}

/// Normalize an existing native manifest without performing any Git operations.
pub fn sort_file(path: &Path) -> Result<(usize, usize), CacheError> {
    use std::io::Write;
    let path = path.canonicalize()?;
    let entries = load_entries(&path)?;
    let before = entries.len();
    let entries = sorted_entries(entries)?;
    let json = entries_to_json(&entries);
    let permissions = fs::metadata(&path)?.permissions();
    let parent = path.parent().ok_or_else(|| CacheError::Manifest("missing output parent".into()))?;
    for index in 0..1024 {
        let temp = parent.join(format!(".gitcache-sort-{}-{index}.tmp", std::process::id()));
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        };
        let result = file.write_all(json.as_bytes())
            .and_then(|_| file.set_permissions(permissions.clone()))
            .and_then(|_| file.sync_all());
        drop(file);
        if let Err(e) = result.and_then(|_| fs::rename(&temp, &path)) {
            let _ = fs::remove_file(&temp);
            return Err(e.into());
        }
        return Ok((before, entries.len()));
    }
    Err(CacheError::Manifest("cannot allocate temporary sort output".into()))
}


/// Publish a validated native manifest atomically in the destination directory.
pub fn write_entries(output: &Path, entries: &[ManifestEntry]) -> Result<(), CacheError> {
    use std::io::Write;
    validate_entries(entries)?;
    let json = entries_to_json(entries);
    let parent = output.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    for index in 0..1024 {
        let temp = parent.join(format!(".gitcache-export-{}-{index}.tmp", std::process::id()));
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        };
        let result = file.write_all(json.as_bytes()).and_then(|_| file.sync_all());
        drop(file);
        if let Err(e) = result.and_then(|_| fs::rename(&temp, output)) {
            let _ = fs::remove_file(&temp);
            return Err(e.into());
        }
        return Ok(());
    }
    Err(CacheError::Manifest("cannot allocate temporary output".into()))
}
