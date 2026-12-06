// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

use std::{io::{self, Write}, process};

fn main() {
    if let Err(e) = run() {
        eprintln!("gitsm2json: {e}");
        process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let Some(args) = gitcache::cli::export_args("gitsm2json", "Recursively export initialized Git submodules as a cache manifest.")? else { return Ok(()); };
    let entries = gitcache::manifest::sorted_entries(gitcache::submodules::collect(&args.root)?
        .into_iter().map(|url| gitcache::ManifestEntry { url, aliases: Vec::new() }).collect())?;
    if let Some(path) = args.output { gitcache::manifest::write_entries(&path, &entries)?; }
    else { io::stdout().lock().write_all(gitcache::manifest::entries_to_json(&entries).as_bytes())?; }
    Ok(())
}
