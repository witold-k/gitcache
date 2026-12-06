// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use std::{io::{self, Write}, process};

fn main() {
    if let Err(e) = run() {
        eprintln!("gitmodules2json: {e}");
        process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let Some(args) = gitcache::cli::export_args("gitmodules2json", "Recursively export buildscripts Git modules as a cache manifest.")? else { return Ok(()); };
    if let Some(output) = args.output {
        let count = gitcache::fetcher_modules::export(&args.root, &output)?;
        eprintln!("gitmodules2json: exported {count} entries to {}", output.display());
    } else {
        let entries = gitcache::fetcher_modules::manifest_entries(&args.root)?;
        io::stdout().lock().write_all(gitcache::manifest::entries_to_json(&entries).as_bytes())?;
    }
    Ok(())
}
