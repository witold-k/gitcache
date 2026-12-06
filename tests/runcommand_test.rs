// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use gitcache::runcommand::run;
use std::ffi::OsStr;

#[test]
fn captures_stdout_and_success() {
    let output = run(OsStr::new("git"), &[OsStr::new("--version")], &[]).unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("git version"));
}

#[test]
fn preserves_nonzero_status_and_stderr() {
    let output = run(
        OsStr::new("git"),
        &[OsStr::new("--gitcache-invalid-option")],
        &[],
    ).unwrap();
    assert!(!output.status.success());
    assert!(!output.stderr.is_empty());
}

#[test]
fn reports_missing_program() {
    assert!(run(OsStr::new("gitcache-nonexistent-program-9f7e"), &[], &[]).is_err());
}

#[cfg(unix)]
#[test]
fn timeout_captures_partial_output() {
    use gitcache::{CommandOptions, runcommand::run_with_options};
    use std::time::Duration;
    let result = run_with_options(OsStr::new("sh"),
        &[OsStr::new("-c"), OsStr::new("printf ready; sleep 30")], &[],
        CommandOptions { cwd: None, timeout: Some(Duration::from_secs(1)) }).unwrap();
    assert!(result.timed_out);
    assert_eq!(result.stdout, b"ready");
    assert!(result.duration < Duration::from_secs(5));
}

#[test]
fn working_directory_and_environment() {
    use gitcache::{CommandOptions, runcommand::run_with_options};
    let cwd = std::env::temp_dir();
    let result = run_with_options(OsStr::new("git"),
        &[OsStr::new("config"), OsStr::new("--get"), OsStr::new("test.runner")],
        &[(OsStr::new("GIT_CONFIG_COUNT"), OsStr::new("1")),
          (OsStr::new("GIT_CONFIG_KEY_0"), OsStr::new("test.runner")),
          (OsStr::new("GIT_CONFIG_VALUE_0"), OsStr::new("ok"))],
        CommandOptions { cwd: Some(&cwd), timeout: None }).unwrap();
    assert!(result.status.success());
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), "ok");
}

#[cfg(unix)]
#[test]
fn limits_returned_output() {
    let output = run(OsStr::new("head"), &[OsStr::new("-c"), OsStr::new("17000000"), OsStr::new("/dev/zero")], &[]).unwrap();
    assert!(output.status.success());
    assert!(output.stdout_truncated);
    assert_eq!(output.stdout.len(), 16 * 1024 * 1024);
}

#[cfg(target_os = "linux")]
#[test]
fn streams_and_bounds_both_outputs() {
    use gitcache::{CaptureOptions, CommandOptions, OutputStream, runcommand::run_with_capture};
    use std::sync::Mutex;
    let seen = Mutex::new(Vec::new());
    let callback = |stream, bytes: &[u8]| seen.lock().unwrap().push((stream, bytes.to_vec()));
    let output = run_with_capture(OsStr::new("sh"),
        &[OsStr::new("-c"), OsStr::new("printf abcdef; printf ghijkl >&2")], &[],
        CommandOptions::default(), CaptureOptions { max_bytes_per_stream: 3, on_output: Some(&callback) }).unwrap();
    assert_eq!(output.stdout, b"abc");
    assert_eq!(output.stderr, b"ghi");
    assert!(output.stdout_truncated && output.stderr_truncated);
    let seen = seen.into_inner().unwrap();
    for (stream, expected) in [(OutputStream::Stdout, b"abcdef"), (OutputStream::Stderr, b"ghijkl")] {
        let actual: Vec<u8> = seen.iter().filter(|(s, _)| *s == stream).flat_map(|(_, b)| b.iter().copied()).collect();
        assert_eq!(&actual, expected);
    }
}
