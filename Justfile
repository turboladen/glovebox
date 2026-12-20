# Copy the database to data/backups/ now. The server also does this itself
# once a day and before every migration, keeping the newest 14.
backup:
    cargo run --quiet --release -p glovebox-cli -- backup

# Delete the named non-live environment's database files. `live` is refused.
reset-env env:
    cargo run --quiet --release -p glovebox-cli -- reset --env {{quote(env)}}

# Fill the named non-live environment with made-up demo data. `live` is refused.
seed env:
    cargo run --quiet --release -p glovebox-cli -- seed --env {{quote(env)}}

# Serve the web page on 127.0.0.1 and open it; `just web test` serves made-up data.
web env="live":
    #!/usr/bin/env bash
    set -euo pipefail
    # The page migrates the database it opens, so the live one is served from
    # `main` only. `GLOVEBOX_DB_PATH` can point any environment at that file.
    if [ {{quote(env)}} = live ] || [ -n "${GLOVEBOX_DB_PATH:-}" ]; then
        {{quote(just_executable())}} --justfile {{quote(justfile())}} require-main web \
            "Serve the live records from main, or run 'just web test' with GLOVEBOX_DB_PATH unset."
    fi
    GLOVEBOX_ENV={{quote(env)}} cargo run --quiet --release -p glovebox-web -- --open

# Fail unless the checkout is on `main`. `recipe` and `advice` word the refusal.
[private]
require-main recipe advice:
    #!/usr/bin/env bash
    set -euo pipefail
    branch="$(git branch --show-current)"
    if [ "$branch" != main ]; then
        echo "just {{recipe}}: this checkout is on '${branch:-a detached HEAD}'. {{advice}}" >&2
        exit 1
    fi

# --- CI ---
# These recipes are what GitHub Actions runs, so `just ci` reproduces CI locally.

# rustfmt.toml uses nightly-only options, so both format recipes run a nightly
# toolchain. CI sets GLOVEBOX_NIGHTLY to the dated nightly it installs.
nightly := env("GLOVEBOX_NIGHTLY", "nightly")

# Format check
fmt-check:
    cargo +{{nightly}} fmt --all --check

# Apply formatting
fmt:
    cargo +{{nightly}} fmt --all

# Layering gate: no axum or rmcp in glovebox-shared
check-layering:
    ./scripts/check-layering.sh

# The backend gates run clippy over every target and then rustdoc first, so a
# lint or a bad doc link fails fast, then build and test. Cargo.toml sets the
# lint levels.
ci-backend:
    cargo clippy --workspace --all-targets --locked -- -D warnings
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features --locked
    cargo build --workspace --locked
    cargo test --workspace --locked

# This spell-checks the tree in US English (`brew install typos-cli`).
typos:
    typos

# Fail on any RustSec advisory for a locked dependency (`cargo install
# cargo-audit`). `.cargo/audit.toml` lists the advisories that are accepted.
audit:
    cargo audit --deny warnings

# Run all CI gates locally
ci: fmt-check check-layering typos audit ci-backend

# --- Install ---

# Install the MCP server outside the repository, where Claude Desktop runs it.
install: (require-main "install" "Install from main.")
    #!/usr/bin/env bash
    set -euo pipefail
    # The installed server is merged work, so uncommitted changes are refused.
    # `.beads/` holds the issue export, which every `bd` write changes.
    changes="$(git status --porcelain -- . ':(exclude).beads')"
    if [ -n "$changes" ]; then
        echo "just install: the checkout has uncommitted changes. Commit or discard them first." >&2
        exit 1
    fi
    # Naming the root makes the installed path the one this recipe prints.
    root="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}"
    cargo install --path glovebox-mcp --locked --force --root "$root"
    server="$root/bin/glovebox-mcp"
    config="$HOME/Library/Application Support/Claude/claude_desktop_config.json"
    echo "Installed: $server"
    # An entry that still starts a build inside a repository is stale, whatever
    # the other entries name.
    if grep -qF "\"$server\"" "$config" 2>/dev/null \
        && ! grep -qF 'target/release/glovebox-mcp' "$config"; then
        echo "Quit and reopen Claude Desktop so it starts the installed server."
    else
        echo "just install: $config does not start $server." >&2
        echo "Set the glovebox server's \"command\" to that path, then quit and reopen Claude Desktop." >&2
    fi

# --- Claude hooks and coverage ---

# Format one file. Claude's format-on-edit hook (dev-workflow plugin) calls this after each edit.
fmt-file path:
    #!/usr/bin/env bash
    case {{ quote(path) }} in
      *.rs) cargo +{{ nightly }} fmt --all ;;
    esac

# Line coverage of the workspace tests, as a summary table (`cargo install cargo-llvm-cov`).
# Run it locally, about weekly; it stays out of CI to save Actions minutes.
coverage *args:
    cargo llvm-cov --workspace --locked --summary-only {{ args }}

# The same coverage as an HTML report in target/llvm-cov/html
coverage-html:
    cargo llvm-cov --workspace --locked --html
