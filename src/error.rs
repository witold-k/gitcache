// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

//! Cache error implementations.
use crate::CacheError;
use std::{error::Error, fmt, io};

impl fmt::Display for CacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O: {e}"),
            Self::Manifest(e) => write!(f, "manifest: {e}"),
            Self::InvalidUrl(e) => write!(f, "URL: {e}"),
            Self::InvalidCache(e) => write!(f, "cache: {e}"),
            Self::Pool(e) => write!(f, "threadpool: {e}"),
            Self::Git { url, message } => write!(f, "git {url}: {message}"),
        }
    }
}
impl Error for CacheError {}
impl From<io::Error> for CacheError {
    fn from(value: io::Error) -> Self { Self::Io(value) }
}

