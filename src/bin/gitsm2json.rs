// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use std::{env, fs, path::PathBuf, process};

fn main() {
    if let Err(e) = run() {
        eprintln!("gitsm2json: {e}");
        process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let root = PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    let output = args.next();
    if args.next().is_some() {
        return Err("usage: gitsm2json [repository-dir] [output.json]".into());
    }
    let json = gitcache::submodules::to_json(&gitcache::submodules::collect(&root)?);
    if let Some(path) = output { fs::write(path, json)?; } else { print!("{json}"); }
    Ok(())
}
