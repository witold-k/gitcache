// SPDX-License-Identifier: Apache-2.0
use std::{fs, process::Command};

#[test]
fn help_is_available_without_io() {
    for bin in [env!("CARGO_BIN_EXE_gitcache"), env!("CARGO_BIN_EXE_gitsm2json"), env!("CARGO_BIN_EXE_gitmodules2json")] {
        for flag in ["-h", "--help"] {
            let out = Command::new(bin).arg(flag).env("PATH", "").output().unwrap();
            assert!(out.status.success());
            assert!(String::from_utf8_lossy(&out.stdout).contains("Usage:"));
            assert!(out.stderr.is_empty());
        }
    }
}

#[test]
fn exporters_share_output_options() {
    let root = std::env::temp_dir().join(format!("gitcache-cli-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    assert!(Command::new("git").arg("init").arg(&root).output().unwrap().status.success());
    for bin in [env!("CARGO_BIN_EXE_gitsm2json"), env!("CARGO_BIN_EXE_gitmodules2json")] {
        let run = |args: &[&str]| Command::new(bin).current_dir(&root).args(args).output().unwrap();
        let stdout = run(&[]);
        assert!(stdout.status.success(), "{:?}", stdout);
        assert!(gitcache::parse_entries(std::str::from_utf8(&stdout.stdout).unwrap()).unwrap().is_empty());
        for args in [[".", "-o", "out.json"], ["-o", "out.json", "."]] {
            let out = run(&args);
            assert!(out.status.success(), "{:?}", out);
            assert!(out.stdout.is_empty());
            assert_eq!(fs::read(root.join("out.json")).unwrap(), stdout.stdout);
        }
        for args in [vec!["-o"], vec!["-o", "--help"], vec![".", "out.json"], vec!["--unknown"], vec!["-o", "a", "-o", "b"]] {
            assert!(!run(&args).status.success(), "{args:?}");
        }
    }
    fs::remove_dir_all(root).unwrap();
}
