# ADR-0036: Claude Desktop runs an installed server

- **Status:** Accepted
- **Date:** 2026-12-04

## Context

Claude Desktop starts the MCP server from the path its config names, and that server reads and
writes the owner's real records. A server binary inside the repository's `target/` directory is
replaced by every release build there, whatever branch the checkout is on, so Claude Desktop's
next start can run unmerged code against the live database. A migration from a branch then
changes the database before the branch is reviewed.

## Decision

**`just install` installs the server outside the repository.** It runs `cargo install --path
glovebox-mcp --locked --force` with the root named, which builds the release binary and puts it at
`~/.cargo/bin/glovebox-mcp` (under `CARGO_INSTALL_ROOT` or `CARGO_HOME` when one is set). Claude
Desktop's config names that path, and the config snippets in `docs/claude-desktop/` do too. The
recipe prints the path and says so when Claude Desktop's config does not name it.

**The recipe installs only merged work.** It refuses a checkout that is on a branch other than
`main`, on a detached HEAD, or that has an uncommitted or untracked change outside `.beads/`,
whose export every `bd` write changes.

**`just web` serves the live records only from `main`.** The page runs the checkout's code and
migrates the database it opens, so on another branch or a detached HEAD the recipe refuses the live
environment and names `just web test`. It refuses every environment while `GLOVEBOX_DB_PATH` is set,
because that variable can point any of them at the live file. It does not ask for a clean checkout,
so the owner can open the page with an edit in progress.

## Alternatives considered

- **Keeping the binary in `target/release/` and relying on worktrees.** Branch work in a worktree
  builds into its own `target/`, but nothing stops a release build in the main checkout while it
  is on a branch.
- **Copying the binary with `cp` or `install`.** Writing over a running executable in place can
  make macOS refuse the next start, and `cargo install` replaces the file by a rename.
- **Requiring `main` to be level with `origin/main`.** The check needs the network, and a commit
  on `main` that is not pushed yet is still the owner's own decision.

## Consequences

- Building, testing or serving the web page from the repository never changes the server Claude
  Desktop starts. Only `just install` does, followed by a restart of Claude Desktop.
- The recipes are the guard. `cargo run -p glovebox-web` typed by hand on a branch, or an
  uncommitted migration on `main` served by `just web`, still opens the live database with
  unmerged code.
- A branch is tried against the owner's records by running its own build over a scratch copy of
  a backup, never by installing it.
- The database stays in the repository's `data/` directory, and the config names it by an
  absolute `GLOVEBOX_DB_PATH`.
- `cargo install` also puts `glovebox-mcp` on the shell's path.
