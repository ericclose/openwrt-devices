# Use system git CLI for repository sync and ureq for HTTP downloads

Git operations (`ls-remote`, shallow `clone --depth 1`, `fetch`, `pull`, `reset`, `rev-parse`, `for-each-ref`, `grep`, `show`) invoke the system `git` binary via `std::process::Command`, while HTTP downloads (`toh.json` and `.versions.json`) use the synchronous `ureq` crate. This avoids heavy native C/OpenSSL build dependencies (`libgit2`) and matches git's exact shallow-clone and tree-reading semantics across macOS and Linux CI runners.

## Considered Options

- **`git2` (libgit2 bindings)**: Does not support shallow clones cleanly across versions and adds C/OpenSSL build friction.
- **`gix` (gitoxide)**: Larger dependency tree and compile time for straightforward shallow-clone and `git show` operations.
- **`reqwest` (async + tokio)**: Pulls in a full async runtime when all HTTP work is two sequential JSON downloads.
