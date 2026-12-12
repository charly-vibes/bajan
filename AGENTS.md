<!-- PODRAS:START -->
## podras

- Run `podras brief --json` first; it is the machine-readable status contract.
- Check freshness before inference: stale or missing sources are warnings, not facts.
- Beads owns issue lifecycle; focus is intent, not permission.
- Never silently change focus or unpark an item; ask the human and use the verbs.
- Never hand-edit committed renders; regenerate them with `podras brief --write`.
- Roadmap `later`/`shaping`/`deferred` items are not requirements; no-gos are hard constraints.
- Never edit `.podras/roadmap.toml`; admission, deferral and kill are human decisions.

<!-- provenance: generator=podras version=0.13.2 source=PODRAS sha=1ace28e8 -->
<!-- PODRAS:END -->

<!-- SPECODELIC:START -->
## Specodelic — spec format rules (managed block)

This repo's `specs/`-style markdown spec files (YAML frontmatter +
fixed-schema tables) are linted by `spk` (crates.io: specodelic).
Write specs so `spk lint` passes; embedded format revision: specodelic.md Revision 8

### Lint rules (every violation names its `rule_id`)

- `linter.frontmatter_valid` — frontmatter `kind` must be `intent` — the only top-level intent kind
- `linter.id_matches_file` — frontmatter `id` must equal the filename stem with `-` mapped to `.` (`_` is literal)
- `linter.unique_id` — every row id in a file must be unique across all of the file's tables
- `linter.guard_required` — every transition must carry a non-null guard that cites an invariant Constraint
- `linter.model_present` — the Model section must contain both a States list and a Transitions table (empty-but-present beats absent)
- `linter.ears_syntax` — the intent statement must contain an imperative `SHALL` and match one of the five EARS patterns
- `linter.no_conjoined_id` — an id must not encode two capabilities joined by `and`/`or`
- `linter.no_universal_in_id` — an id must not contain a universal token (all/every/any/always/never)
- `linter.total_refs` — every structured-field [[link]] must resolve to a definition somewhere in the corpus
- `linter.coverage` — every constraint must have a deriving property (`∃ property.derives_from == <constraint>`)
- `linter.no_orphan_property` — every property must derive from at least one constraint

### Commands

- `spk lint <dir>` — check the invariants (fails with a hint on zero files)
- `spk graph <dir>` — typed reference graph + blast-radius
- `spk compile <files>` — emit TOML / proptest / TLA+ artifacts
- `spk explain [topic]` — the embedded format primer (works offline)
- `spk doctor` — diagnose workspace + block currency
- `spk feedback bug --dry-run` — file an issue against upstream

Refresh this block after upgrading: `spk init --force`.
<!-- SPECODELIC:END -->

## Test runner (DDL standard — recorded in the dulce-de-leche repo)

- **TDD loop**: agents run `just test` (testaruda exec loop) instead of
  `cargo test` directly — it selects the affected test set from the working
  diff, runs only those tests, and ingests results for future selection.
  Tolerance contract (tools/gates/testaruda-exec.sh): exit 0/10/20 green;
  NOT CALIBRATED with 0 actual failures is a vacuous pass (tambor-cpd
  policy), with failures it blocks. `just test-blast` previews the affected
  set without running anything.
- **Full suite**: `just test-full` is the plain cargo test run — the CI
  gate (`just ci`) keeps full coverage; selection is for fast feedback,
  never a gate substitute.

<!-- ah:managed:start -->
## espectacular

Run `ah check` to verify spec-test correspondence before committing.

- `ah check` — validate all deployed specs
- `ah check --changes <name>` — validate with a change overlay
- `ah init` — set up or refresh espectacular project files
- `ah doctor` — diagnose setup issues
- `ah explain <topic>` — playbook guidance for finding kinds and suggested actions
- `ah doctor --enable <adapter>` — write adapter config into .espectacular/config.toml
- `ah signals` — emit dont drift signals
<!-- ah:managed:end -->

<!-- WAI:REFLECT:REF:START -->
## Accumulated Project Patterns

Project-specific conventions, gotchas, and architecture notes live in
`.wai/resources/reflections/`. Run `wai search "<topic>"` to retrieve relevant
context before starting research or creating tickets.

> **Before research or ticket creation**: always run `wai search "<topic>"` to
> check for known patterns. Do not rediscover what is already documented.


<!-- provenance: generator=wai version=0.13.0 source=WAI:REFLECT:REF sha=73879972 -->
<!-- WAI:REFLECT:REF:END -->

<!-- BEADS:START -->
<!-- BEGIN BEADS INTEGRATION v:1 profile:minimal hash:ca08a54f -->
## Beads Issue Tracker

This project uses **bd (beads)** for issue tracking. Run `bd prime` to see full workflow context and commands.

### Quick Reference

```bash
bd ready              # Find available work
bd show <id>          # View issue details
bd update <id> --claim  # Claim work
bd close <id>         # Complete work
```

### Rules

- Use `bd` for ALL task tracking — do NOT use TodoWrite, TaskCreate, or markdown TODO lists
- Run `bd prime` for detailed command reference and session close protocol
- Use `bd remember` for persistent knowledge — do NOT use MEMORY.md files

## Session Completion

**When ending a work session**, you MUST complete ALL steps below. Work is NOT complete until `git push` succeeds.

**MANDATORY WORKFLOW:**

1. **File issues for remaining work** - Create issues for anything that needs follow-up
2. **Run quality gates** (if code changed) - Tests, linters, builds
3. **Update issue status** - Close finished work, update in-progress items
4. **PUSH TO REMOTE** - This is MANDATORY.
5. **Clean up** - Clear stashes, prune remote branches
6. **Verify** - All changes committed AND pushed
7. **Hand off** - Provide context for next session
<!-- END BEADS INTEGRATION -->
<!-- BEADS:END -->

<!-- DONT:START -->
# DONT MANAGED BLOCK — DO NOT EDIT

This project uses `dont` for grounded-claim workflow.

At session start run `dont prime --json`.

Canonical agent instructions: `.dont/AGENTS.md`.

Edits inside this managed block will be overwritten by `dont doctor --fix`.
<!-- DONT:END -->

<!-- OPENSPEC:START -->
<!-- openspec: managed block -->
See openspec/ for spec-driven development.
<!-- OPENSPEC:END -->

<!-- WAI:START --># Workflow Tools

This project uses **wai** to track the *why* behind decisions — research,
reasoning, and design choices that shaped the code. Run `wai status` first
to orient yourself.

Detected workflow tools:
- **wai** — research, reasoning, and design decisions
- **beads** — issue tracking (tasks, bugs, dependencies). CLI command: **`bd`** (not `beads`)
- **openspec** — specifications and change proposals (see `openspec/AGENTS.md`)

> **CRITICAL**: Apply TDD and Tidy First throughout — not just when writing code:
> - **Planning/task creation**: each ticket should map to a red→green→refactor cycle; refactoring tasks must be separate tickets from feature tasks.
> - **Design**: define the test shape (inputs/outputs) before designing the implementation.
> - **Implementation**: write the failing test first, then make it pass, then tidy in a separate commit.

> **When beginning research or creating a ticket**: run `wai search "<topic>"` to check for existing patterns before writing new content.

## Quick Start

1. `wai sync` — ensure agent tools are projected
2. `wai status` — see active projects, phase, and suggestions
3. `bd ready` — find available work items

When context reaches ~40%: stop and tell the user — responses degrade past
this point. Recommend `wai close` then `/clear` to resume cleanly.
Do NOT skip `wai close` — it enables resume detection.

## Available Pipelines

| Pipeline | When to Use | Start |
|----------|-------------|-------|
| tdd-ro5 | Autonomous feature, bugfix, or refactor work where tests and review must gate progress | `wai pipeline start tdd-ro5 --topic=<topic>` |

> Pipeline steps may have gates that enforce artifact creation, review coverage, and oracle checks before advancement. Run `wai pipeline gates <name>` for details.
> **Before any edit**: run `wai pipeline current --json`; if a run is active for this project, resume it (`wai pipeline next`) rather than starting ad-hoc work.

## Autonomous Work Policy

Proceed without routine confirmation when the next step is clear.
Do not ask to continue, fix, or commit — just do it.

**Stop and ask** only when:
- Conflicting requirements or ambiguous intent
- Destructive actions (data loss, force-push, drop table)
- Credentials, secrets, or external services not yet authorized
- Unresolved test failures after two attempts
- Push, deploy, or release — always get explicit authorization
- Context approaching 40% — recommend `wai close` then `/clear`

## Detailed Instructions

Full workflow reference — session lifecycle, capturing work, command cheat
sheets, cross-tool sync, and PARA structure — lives in **`.wai/AGENTS.md`**.
Read it at the start of your first session or when you need detailed guidance.

Keep this managed block so `wai init` can refresh the instructions.


<!-- provenance: generator=wai version=0.13.0 source=WAI sha=cf5c6a27 -->
<!-- WAI:END -->
<!-- DDL:START -->

## dulce-de-leche (ddl v0.12.0)

Orchestrator for the charly-vibes tool ecosystem. Run `ddl init` to
install and configure all tools. Run `ddl status` for a health overview.

Commands:
- init     Bootstrap the toolset
- install  Install a single tool
- status   Show health overview
- doctor   Run diagnostics
- version  Show versions
- upgrade  Update tools
- migrate  Migrate configs
- scope    Show active .ddl/

<!-- DDL:END -->
<!-- SESSION-PROTOCOL:START -->

## Session-close protocol (every harness, every session)

A work session is NOT complete when the edits are done — it is complete
when the tracker and git reflect it. Close out with this ritual:

1. File issues for remaining work: `bd create <title>` (bd owns issue
   lifecycle; do not leave follow-ups in chat or TODO comments).
2. Run the quality gates: `just ci` (tests/linters/build; red -> green
   before you commit).
3. Close finished work with evidence: `bd close <id> -r "<what shipped,
   how verified>"`.
4. Export the tracker (git is the sync mechanism; the global gitignore
   excludes `.beads/`, hence the forced add):
   `bd export -o .beads/issues.jsonl && git add -f .beads/issues.jsonl && git commit`
5. `git pull --rebase` then `git push`. Work is NOT complete until the
   push succeeds; never say "ready to push when you are" — push.
6. `wai close` so the next session can resume cleanly.

<!-- SESSION-PROTOCOL:END -->
<!-- BEADS-SEMANTICS:START -->

## Beads storage semantics

- The live bd database is per-machine — it is never committed.
- `.beads/issues.jsonl` is the committed export, an output of `bd export`.
- Git is the sync mechanism: commit and pull/push the export like any
  tracked file. There is no dolt remote and no `bd dolt push`/`bd dolt pull`.

<!-- BEADS-SEMANTICS:END -->
