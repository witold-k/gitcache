// SPDX-License-Identifier: Apache-2.0
use std::{env, path::PathBuf};

pub struct ExportArgs {
    pub root: PathBuf,
    pub output: Option<PathBuf>,
}

pub fn export_args(name: &str, description: &str) -> Result<Option<ExportArgs>, Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let mut root = None;
    let mut output = None;
    let mut positional = false;
    while let Some(arg) = args.next() {
        if !positional {
            if arg == "-h" || arg == "--help" {
                println!("Usage: {name} [directory] [-o <file>]\n\n{description}\n\n  -o <file>   Write JSON to file (default: stdout)\n  -h, --help Show this help\n  --         End options\n\nDefault directory: current directory.");
                return Ok(None);
            }
            if arg == "--" { positional = true; continue; }
            if arg == "-o" {
                if output.is_some() { return Err("duplicate -o".into()); }
                let path = args.next().ok_or("missing filename after -o")?;
                if path.is_empty() || path.to_string_lossy().starts_with('-') {
                    return Err("missing filename after -o (use ./ for filenames starting with '-')".into());
                }
                output = Some(PathBuf::from(path));
                continue;
            }
            if arg.to_string_lossy().starts_with('-') { return Err(format!("unknown option: {}", arg.to_string_lossy()).into()); }
        }
        if root.is_some() { return Err("too many positional arguments; use -o <file> for output".into()); }
        root = Some(PathBuf::from(arg));
    }
    Ok(Some(ExportArgs { root: root.unwrap_or_else(|| PathBuf::from(".")), output }))
}
