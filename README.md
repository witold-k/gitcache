# gitcache

A lightweight Rust library and command-line utility for maintaining a local cache of bare Git repositories. It is intended for repeated builds, development workflows and tools that need to clone repositories without repeatedly downloading their history.

Git operations use the installed Git executable through `std::process::Command`. Concurrent synchronization uses [witold-k/threadpool](https://github.com/witold-k/threadpool). There are no other direct crate dependencies; threadpool itself depends on crossbeam-channel.

## Status and requirements

Linux development release. At commit `c62690e`, all 24 integration tests passed locally and in GitHub CI; final hardening changes await verification. Rust 1.89+, Git on PATH, and a filesystem supporting advisory locks are required. The threadpool dependency is pinned to `61f8eedb60845c655bbd72ca346d6b5781698957`; it transitively uses crossbeam. No other direct crate dependencies.

## Build and usage

```sh
cargo build --release --bins
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
gitcache repos.json /srv/gitcache
```

The maintainer's workspace also supports `just` and `just rbuild` via its existing build.py workflow.

```text
gitcache <manifest.json> <cache-dir> [workers=16] [timeout-seconds=1800] [upstream-config]
gitsm2json [checkout-dir] [output-json]
```

```json
[
  {
    "url": "https://github.com/witold-k/threadpool.git",
    "aliases": ["git@github.com:witold-k/threadpool.git"]
  },
  {"url": "https://github.com/witold-k/gitcache.git"}
]
```

Each primary URL maps to host/namespace/repository.git under the cache root. HTTP(S), SSH, git:// and SCP-style SSH are supported; explicit ports, encoded path components and unsafe segments are rejected. Aliases are optional and explicitly asserted equivalent by the author. Only primaries are synchronized. Duplicate rewrite URLs and overlapping primary destinations are rejected.

## Recursive submodules

```sh
git submodule update --init --recursive
gitsm2json /path/to/checkout repos.json
gitcache repos.json /srv/gitcache
```

The exporter reads checked-out .gitmodules recursively, resolves relative URLs against the current branch's configured remote (otherwise origin), falling back to the declared parent URL for nested checkouts without a remote, excludes the root, deduplicates identical URLs and rejects conflicting cache destinations or uninitialized modules. It sorts ascending by reversed path components: repository name first, then parent namespace, and so on. It does not initialize modules or infer aliases. Default checkout is the current directory; default output is stdout.

## Using the cache

```sh
GIT_CONFIG_GLOBAL=/srv/gitcache/gitconfig git clone https://github.com/witold-k/gitcache.git
```

The generated configuration uses Git's prefix-based insteadOf rules, which can also redirect pushes. Prefer a scoped configuration for read-only workflows. Synchronization removes inherited repository-selection and injected Git configuration variables and disables normal global/system Git configuration and interactive terminal prompts; supply a dedicated upstream-config for credentials or proxies, without cache rewrite rules. Do not put secrets in manifest URLs.

## Library

```rust
use gitcache::{CacheOptions, load_entries, cache::populate_entries};
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let entries = load_entries(Path::new("repos.json"))?;
    let results = populate_entries(Path::new("/srv/gitcache"), &entries,
        &CacheOptions::default(), |_| {})?;
    for result in results {
        result.result?;
    }
    Ok(())
}
```

Legacy URL-only functions remain available; parsing rejects nonempty aliases rather than silently discarding them. The low-level sync_one API accepts manually constructed Repository values, including local file sources.

## Architecture

| Module | Responsibility |
| --- | --- |
| lib.rs | Types, module declarations, re-exports |
| manifest.rs | JSON parsing and validation |
| cache.rs | Parallel synchronization, locks, staging and publication |
| git.rs | Git command construction, parsing, URL mapping and rewrite configuration |
| runcommand.rs | OS subprocess execution, deadlines and bounded streaming capture |
| submodules.rs | Recursive discovery and JSON serialization |
| error.rs | Error implementations |
| bin/gitcache.rs | Cache CLI |
| bin/gitsm2json.rs | Submodule exporter CLI |

Tests live in tests/ with corresponding module names.

## Reliability and limitations

- New mirrors are staged and renamed only after successful cloning. Existing mirrors are checked for bare status, origin and mirror refspec before fetching and pruning.
- Advisory locks are released by the OS when their owning process exits. Locks live under the reserved `.gitcache/` namespace. Stop all older cache writers before upgrading; old lock files are no longer used. Persistent lock files must not be deleted while writers may be active. Contention fails rather than waiting. Use a trusted cache directory; symlink checks are not a defense against hostile concurrent filesystem changes.
- Configuration is published by same-filesystem rename only when all jobs succeed. Existing mirror updates are not rolled back; a crash may leave staging directories.
- Linux command execution drains nonblocking stdout/stderr pipes concurrently without spool files. Default retained output is 16 MiB per stream; optional callbacks receive raw chunks and must be fast, nonblocking and panic-free. Cross-stream order is unspecified. Git rejects truncated command results. Timeout cleanup targets the process group; detached descendants may survive. Other platforms are currently unsupported.
- A mirror is not a backup: pruning and garbage collection may remove historical refs or objects.

## Remaining work

Verify the latest build, Clippy and offline integration test; improve cross-platform execution, crash staging cleanup and coverage for concurrent processes and prefix collisions. The pinned dependency fixes the direct Git revision; workspace lockfile management remains the maintainer's responsibility.

## License

Copyright (c) 2026 Witold Kaminski. Licensed under Apache-2.0; see [LICENSE](LICENSE).
