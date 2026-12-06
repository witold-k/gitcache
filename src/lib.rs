// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

//! Public types, module declarations and API re-exports.
use std::{io, path::PathBuf};

pub mod cache;
mod error;
pub mod git;
pub mod manifest;
pub mod fetcher_modules;
pub mod runcommand;
pub mod submodules;

pub use cache::{sync_all, sync_one};
pub use git::{gitconfig, repository_for};
pub use manifest::{load_manifest, parse_manifest, load_entries, parse_entries};

#[derive(Debug)]
pub enum CacheError {
    Io(io::Error),
    Manifest(String),
    InvalidUrl(String),
    InvalidCache(String),
    Pool(String),
    Git { url: String, message: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Repository {
    pub url: String,
    pub relative_path: PathBuf,
}

#[derive(Debug)]
pub struct SyncResult {
    pub url: String,
    pub result: Result<(), CacheError>,
}

pub(crate) struct Parser<'a> { pub(crate) input: &'a [u8], pub(crate) pos: usize }

#[derive(Clone, Copy, Debug, Default)]
pub struct CommandOptions<'a> {
    pub cwd: Option<&'a std::path::Path>,
    pub timeout: Option<std::time::Duration>,
}

#[derive(Debug)]
pub struct CommandResult {
    pub status: std::process::ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub duration: std::time::Duration,
    pub timed_out: bool,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputStream {
    Stdout,
    Stderr,
}

pub type OutputCallback<'a> = dyn Fn(OutputStream, &[u8]) + Sync + 'a;

#[derive(Clone, Copy)]
pub struct CaptureOptions<'a> {
    pub max_bytes_per_stream: usize,
    pub on_output: Option<&'a OutputCallback<'a>>,
}

struct CapturedOutput {
    bytes: Vec<u8>,
    truncated: bool,
}

#[derive(Clone, Debug)]
pub struct CacheOptions {
    pub workers: usize,
    pub timeout: std::time::Duration,
    pub upstream_config: Option<PathBuf>,
}

struct CacheLock {
    _file: std::fs::File,
}

struct StagingDirectory {
    path: PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestEntry {
    pub url: String,
    pub aliases: Vec<String>,
}

#[doc(hidden)]
pub mod cli;
