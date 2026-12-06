// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use gitcache::CacheError;

#[test]
fn formats_manifest_error() {
    assert_eq!(CacheError::Manifest("bad".into()).to_string(), "manifest: bad");
}

#[test]
fn converts_io_error() {
    let error = CacheError::from(std::io::Error::from(std::io::ErrorKind::NotFound));
    assert!(matches!(error, CacheError::Io(_)));
}
