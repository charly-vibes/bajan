# bajan — dev commands
#
# Same commands run locally and in CI for consistent diagnostics.
# Run `just` for default (build + test), `just ci` for full pipeline,
# `just gates` for the spec-corpus gates (spk lint + ah check).

set shell := ["bash", "-uc"]

# Default: build and test
default: build test

# === Build Commands ===

# Build debug binary
build:
    cargo build

# Build release binary (optimized)
build-release:
    cargo build --release

# Run with arguments (e.g., `just run ingest`)
run *args:
    cargo run -- {{args}}

# Install locally to ~/.cargo/bin
install:
    cargo install --path .

# === Test Commands ===

# Run tests with output
test-verbose:
    cargo test -- --nocapture

# Run a specific test
test-one name:
    cargo test {{name}} -- --nocapture

# TDD loop (most obvious entry, DDL test-runner standard — see the
# dulce-de-leche repo ticket): testaruda exec — select the tests the
# working diff affects, run only those, ingest, calibrate. The gate script
# owns the tolerance contract (0/10/20 green, calibration veto per
# tambor-cpd). Local store (.testaruda/, gitignored) initializes on first
# use; a stale store self-heals (wild-z56).
test:
    #!/usr/bin/env bash
    set -uo pipefail
    # Guard on a USABLE store, not the dir: `wai status` (the CI smoke
    # step, run before this recipe) leaves an empty .testaruda with a
    # zero-byte store.db as its metrics-plugin side effect, which fooled
    # the old [ ! -d .testaruda ] guard into skipping init and made exec
    # die with "Store has not been initialized". A missing or zero-byte
    # store.db re-inits; init heals an empty dir in place.
    if [ ! -s .testaruda/store.db ]; then
      testaruda init || { echo "❌ testaruda init failed" >&2; exit 1; }
    fi
    code=0
    tools/gates/testaruda-exec.sh || code=$?
    case "$code" in
      0|10|20) exit 0 ;;
      4)
        echo "⚠️ runner exit 4 — pruning stale local calibration store and retrying once (wild-z56)" >&2
        rm -rf .testaruda
        testaruda init || { echo "❌ testaruda re-init failed" >&2; exit 1; }
        tools/gates/testaruda-exec.sh ;;
      *) exit "$code" ;;
    esac

# Full suite, no selection (plain cargo test — slowest, complete signal).
# CI parity: `just ci` runs this through the full pipeline.
test-full:
    cargo test

# Blast-radius preview: which tests a change WOULD affect — runs nothing.
# Useful before a refactor; optionally name files: just test-blast src/foo.rs
test-blast *files:
    #!/usr/bin/env bash
    if [ -z "{{files}}" ]; then
      testaruda select --pre-edit --human
    else
      testaruda select --pre-edit --human --files "{{files}}"
    fi

# === Lint Commands ===

# Run clippy linter (must match CI)
lint:
    cargo clippy --all-targets -- -D warnings

# Format all Rust files
fmt:
    cargo fmt

# Check formatting (no changes)
fmt-check:
    cargo fmt -- --check

# === Research Record (kaya) ===

# Capture new observations: wai artifacts + git history, then rebuild
# projections. Serialized under .kaya/capture.lock; skipped on a dirty tree.
record-capture:
	#!/usr/bin/env bash
	set -euo pipefail
	mkdir -p .kaya
	exec 9>.kaya/capture.lock
	flock 9
	if [ -n "$(git status --porcelain)" ]; then
		echo "record-capture: SKIP - working tree is dirty; commit or stash first"
		exit 0
	fi
	kaya import wai --project bajan
	kaya import git --project bajan --exclude-message-prefix "chore(record):"
	kaya build

# Verify the committed record against its projections without writing
record-verify:
	kaya check

# Fail when the record's capture frontier is more than `bound` commits behind
# HEAD (record-relevant paths only: src, docs, openspec, .wai)
record-lag mode="fail" bound="60":
	python3 tools/record_lag.py --mode {{mode}} --bound {{bound}}

# Fail when the generated dossier contains a relative link it cannot resolve
record-links:
	python3 tools/check_links.py

# === Spec-Corpus Gates ===

# Lint the specodelic spec corpus
spk-lint:
    spk lint specs

# Validate spec-test correspondence (espectacular), running mapped tests
ah-check:
    ah check --run-tests

# Full local gate set: cargo pipeline + spec corpus
gates: ci spk-lint ah-check
    @echo "✅ All gates passed"

# === CI Commands ===

# Full CI pipeline (must match .github/workflows/ci.yml)
# Fleet standard gate (DDL-3jm9): enrolled in `ddl gates standard`.
# Accepted gaps live in .ddl/standard.toml with an expiry; delete them as
# they are fixed. Runs here and via the lefthook pre-push chain.
standard-gate:
    ddl gates standard

ci: fmt-check lint test build-release standard-gate
    @echo "✅ CI pipeline passed"

# Pre-push checks (fast gate)
pre-push: fmt-check lint test
    @echo "✅ Pre-push checks passed"

# === Utility Commands ===

# Clean build artifacts
clean:
    cargo clean

# Check without building (faster feedback)
check:
    cargo check

# Show available commands
help:
    @just --list
