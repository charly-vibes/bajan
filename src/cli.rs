//! Purpose: clap CLI definition plus the single `run` dispatch that emits a
//! genesis suite JSON envelope for every bajan command.
//! Responsibilities: parse arguments (global `--json`), route subcommands to
//! module handlers, map module errors to envelope errors, render text mode.
//! Rationale: the envelope is the *single* output format for all CLI commands
//! (callers check `ok` first); Invariant 3.2.5 forbids emitting an error
//! without non-empty remediation, so every error path carries a fix hint.

use clap::{Parser, Subcommand};
use genesis::envelope::{Envelope, EnvelopeKind, ErrorResult, RemediationEntry};
use serde::Serialize;

use crate::contradict;
use crate::extract;
use crate::ingest;
use crate::query;
use crate::resolve;
use crate::review;
use crate::store::StoreError;

/// Top-level CLI: `bajan [--json] <subcommand>`.
#[derive(Debug, Parser)]
#[command(
    name = "bajan",
    version,
    about = "Spec-driven knowledge-graph pipeline CLI"
)]
pub struct Cli {
    /// Emit the machine-readable suite envelope instead of a text rendering.
    #[arg(long, global = true)]
    pub json: bool,

    /// Embedded SQLite database path (gm_embedded_store: one file, plain
    /// rows). Defaults to `bajan.db` in the working directory.
    #[arg(long, global = true, default_value = "bajan.db")]
    pub db: String,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Print tool identity as a suite envelope.
    Version,
    /// Persist a normalized episode stream verbatim (the stream is read
    /// from stdin as a JSON array of episode records).
    Ingest,
    /// Propose candidate claims from persisted episodes (deterministic
    /// single-call pass over pending episodes).
    Extract,
    /// Resolve claim identity across versions (bajan-7q8): report every
    /// persisted claim's lineage, status, supersession tombstones, and
    /// staged invalidation proposals — or, with `--restage`, perform the
    /// explicit human-only re-stage of one superseded claim back to
    /// `staged` (`ex_supersession`: the only path back, never automated).
    Resolve {
        /// Re-stage this superseded claim (explicit human action).
        #[arg(long)]
        restage: Option<usize>,
        /// Operator identity for --restage; defaults to $USER.
        #[arg(long)]
        actor: Option<String>,
    },
    /// Search the persisted claim graph (first read command).
    Query {
        /// Text to search for (case-insensitive substring match).
        pattern: String,
        /// Bounded-traversal budget: maximum walked claim nodes
        /// (falls back to bajan.toml default_budget, then 256).
        #[arg(long)]
        budget: Option<usize>,
        /// Restrict the answer to claims whose resolved tag projection
        /// (union of supporting episodes' tags via lineage,
        /// qt_scope_filtering) intersects the given tags — repeat the
        /// flag or comma-separate. Omit for the unfiltered read.
        #[arg(long = "scope", value_delimiter = ',')]
        scope: Vec<String>,
    },
    /// Report contradict pairs and staged invalidation proposals over the
    /// given claims (graph structure only, never adjudicated).
    Contradict {
        /// Claim keys to run the contradiction traversal over (at least
        /// one — a no-op read must not report success).
        #[arg(num_args = 1.., required = true)]
        claims: Vec<usize>,
        /// Bounded-traversal budget: maximum walked edges
        /// (falls back to bajan.toml default_budget, then 256).
        #[arg(long)]
        budget: Option<usize>,
    },
    /// Human accept action: move staged claims to active (one audit record
    /// per claim).
    Adopt {
        /// Claim keys to accept (batch permitted, per-claim audited; at
        /// least one — a no-op accept must not report success).
        #[arg(num_args = 1.., required = true)]
        claims: Vec<usize>,
        /// Operator identity; defaults to $USER.
        #[arg(long)]
        actor: Option<String>,
    },
    /// Operator deletion surface (ic_deleted_tombstone): remove one
    /// claim-free persisted episode and record a deletion tombstone for
    /// its stable id — every later submission of the id, unchanged or
    /// mutated, is rejected with the machine-readable deleted-id reason
    /// until an explicit revive. Deletion is refused while any claim
    /// supports the episode (gm_lineage_survives).
    Delete {
        /// Stable id of the episode to delete.
        episode_id: String,
        /// Operator identity; defaults to $USER.
        #[arg(long)]
        actor: Option<String>,
    },
    /// Operator revive surface (ic_deleted_recreate): the only path that
    /// clears a deletion tombstone — revive alone changes nothing; the
    /// next submission of the id persists through the normal acceptance
    /// path exactly once.
    Revive {
        /// Stable id whose deletion tombstone to clear.
        episode_id: String,
        /// Operator identity; defaults to $USER.
        #[arg(long)]
        actor: Option<String>,
    },
    /// Deterministic entity-resolution pass (er_queue_entry): propose
    /// possible-duplicate merge candidates into the review queue from
    /// ranked claims — normalization equivalence/containment only, no LLM,
    /// no embedding. The queue drains, it never grows by human invention.
    Er {
        /// Bounded-candidate budget: maximum pair comparisons examined.
        #[arg(long)]
        budget: Option<usize>,
    },
    /// Deterministic contradiction-scan pass (gm_contradicts_provenance):
    /// the only in-pipeline producer of `contradicts` edges — closed edit
    /// classes over normalized texts (negation-marker present/absent, or a
    /// single differing numeral token), no fuzzy subject detection, no
    /// LLM. Every written edge carries the pass identity and rule as
    /// provenance; re-runs refuse duplicate edges honestly.
    Scan {
        /// Bounded-candidate budget: maximum pair comparisons examined.
        #[arg(long)]
        budget: Option<usize>,
    },
    /// The human-in-the-loop review surface (er_human_resolution): the
    /// only HITL commands in an otherwise AFK pipeline — inspect the open
    /// queue, or resolve one candidate with actor identity. Review
    /// commands never create candidates; they only resolve them.
    Review {
        #[command(subcommand)]
        action: ReviewAction,
    },
    /// LLM-assisted contradiction-proposal pass (cr_proposal_entry):
    /// proposes candidate contradicts pairs the closed rule set cannot
    /// see, staging them into the human-owned proposal queue — never
    /// writing edges. Config comes from the extractor env surface
    /// (BAJAN_EXTRACTOR_MODEL/_BASE_URL/_API_KEY_ENV).
    Propose {
        /// Bounded-candidate budget: maximum ranked claims walked.
        #[arg(long)]
        budget: Option<usize>,
    },
    /// The contradiction-proposal HITL surface (cr_human_resolution):
    /// inspect the open LLM-proposal queue, or resolve one proposal with
    /// actor identity — approve writes the contradicts edge with
    /// `llm:<model_id>` producer provenance, reject drops the proposal.
    Proposal {
        #[command(subcommand)]
        action: ProposalAction,
    },
    /// Score a model extraction run against a golden corpus
    /// (eval.claims, bajan-2k4): deterministic precision/recall with raw
    /// counts, per-case judgments in the closed reason vocabulary,
    /// hedge-fidelity as a first-class number, and missing metrics
    /// reported as explicit unknowns — never invented. Read-only: the
    /// harness never opens a store (ev_readonly).
    Eval {
        #[command(subcommand)]
        action: EvalAction,
    },
    /// Evidence commands (bajan-5ux): the check action is the sole
    /// writer of evidence references and check records
    /// (`gm_evidence_ref`/`gm_evidence_check_record`).
    Evidence {
        #[command(subcommand)]
        action: EvidenceAction,
    },
    /// Agent issue reporting (genesis feedback integration): assemble,
    /// redact, and optionally file an issue via `gh`. Wraps
    /// `genesis::feedback::handle_feedback`.
    Feedback {
        /// Kind of feedback: bug, feature, question, chore, or aix-gap.
        kind: String,
        /// User-supplied issue title (overrides the derived title).
        #[arg(long)]
        title: Option<String>,
        /// Print the issue body and gh command without submitting.
        #[arg(long)]
        dry_run: bool,
        /// Read the last error from the scratch to auto-populate the body.
        #[arg(long)]
        from_last_error: bool,
        /// Target GitHub repository in owner/repo format.
        #[arg(long)]
        repo: String,
    },
}

/// Evidence actions: check is a writing command — the only writer of
/// either evidence table. No read actions: claims stay inspectable
/// through the existing query paths (`qt_readonly` untouched).
#[derive(Debug, Subcommand)]
pub enum EvidenceAction {
    /// Check one claim's evidence resolution against store facts —
    /// creates the evidence reference on first check and appends one
    /// immutable check record per run.
    Check {
        /// Claim key (claims.claim_key) to check.
        claim_key: usize,
    },
}

/// Review actions (`er_human_resolution`): list is a read; approve and
/// reject are human-only resolutions carrying actor identity.
#[derive(Debug, Subcommand)]
pub enum ReviewAction {
    /// Every open candidate with evidence, episode counts, and queue age
    /// (er_queue_transparency), oldest-first.
    List,
    /// Approve (merge): both sides' lineage survives onto the merged
    /// entity (er_merge_preserves); one audit record is written.
    Approve {
        /// One side of the candidate pair (as listed by `review list`).
        from: usize,
        /// The other side of the candidate pair.
        to: usize,
        /// Operator identity; defaults to $USER.
        #[arg(long)]
        actor: Option<String>,
    },
    /// Reject: drops only the proposal edge — both claims, their lineage,
    /// and their claims are untouched (er_reject_drops_edge); one audit
    /// record is written.
    Reject {
        /// One side of the candidate pair (as listed by `review list`).
        from: usize,
        /// The other side of the candidate pair.
        to: usize,
        /// Operator identity; defaults to $USER.
        #[arg(long)]
        actor: Option<String>,
    },
}

/// Proposal actions (`cr_human_resolution`): list is a read; approve and
/// reject are human-only resolutions carrying actor identity.
#[derive(Debug, Subcommand)]
pub enum ProposalAction {
    /// Every open LLM-proposed contradiction with producer, rationale,
    /// and queue age (cr_queue_transparency), oldest-first.
    List,
    /// Approve: writes exactly one contradicts edge carrying the
    /// producer provenance (`llm:<model_id>` — the sanctioned human-gated
    /// write path of gm_contradicts_provenance); one audit record.
    Approve {
        /// One side of the proposed pair (as listed by `proposal list`).
        from: usize,
        /// The other side of the proposed pair.
        to: usize,
        /// Operator identity; defaults to $USER.
        #[arg(long)]
        actor: Option<String>,
    },
    /// Reject: drops only the proposal — no edge is ever written; one
    /// audit record is written (cr_human_resolution).
    Reject {
        /// One side of the proposed pair (as listed by `proposal list`).
        from: usize,
        /// The other side of the proposed pair.
        to: usize,
        /// Operator identity; defaults to $USER.
        #[arg(long)]
        actor: Option<String>,
    },
}

/// Eval actions (eval.claims): scoring a run against a corpus fixture —
/// both are plain files, no store involvement anywhere.
#[derive(Debug, Subcommand)]
pub enum EvalAction {
    /// Score an extraction run manifest against a golden corpus fixture
    /// and publish the results record (precision, recall, hedge
    /// preservation, per-case judgments, raw counts, unknown metrics).
    Claims {
        /// Path to the versioned golden corpus fixture (ev_golden_corpus).
        #[arg(long)]
        corpus: std::path::PathBuf,
        /// Path to the extraction run manifest (run id + extractor
        /// version + candidate claims).
        #[arg(long)]
        run: std::path::PathBuf,
    },
    /// Export the store's live extraction candidates as a run manifest
    /// (bajan-t6z): staged + active claims with their evidence spans for
    /// the selected extractor version — the producer half of the eval
    /// workflow (`bajan eval claims --run <file>` consumes the file).
    Manifest {
        /// Extractor version to export; defaults to the store's single
        /// extraction-run version and refuses when several exist.
        #[arg(long)]
        extractor_version: Option<String>,
        /// Also write the bare manifest JSON to this path (for
        /// `bajan eval claims --run <path>`).
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
}

/// Error type shared by all bajan pipeline modules.
///
/// Every variant carries the governing spec so the CLI can stamp `spec_ref`
/// on the emitted error envelope — errors are always traceable to the
/// invariant they guard.
#[derive(Debug, thiserror::Error)]
pub enum BajanError {
    #[error("{0}")]
    Store(String),
    #[error("{0}")]
    Eval(String),
    /// Workspace config (bajan-bku): bajan.toml is strict — misconfig
    /// fails at startup with the machine-readable message verbatim.
    #[error("{0}")]
    Config(String),
}

/// Store errors surface as envelope-carried store failures (bajan-2sj):
/// every `?` over a read/write path converts spec-traced store errors into
/// the error type the CLI envelopes emit.
impl From<crate::store::StoreError> for BajanError {
    fn from(err: crate::store::StoreError) -> Self {
        BajanError::Store(err.to_string())
    }
}

/// Version metadata carried in the `version` envelope's `data`.
#[derive(Debug, Serialize)]
struct VersionData {
    name: &'static str,
    version: &'static str,
    status: &'static str,
    specs: Vec<&'static str>,
}

fn version_envelope() -> Envelope<VersionData> {
    Envelope::success(
        "0.1",
        env!("CARGO_PKG_VERSION"),
        EnvelopeKind::Version,
        VersionData {
            name: "bajan",
            version: env!("CARGO_PKG_VERSION"),
            status: "vertical-slice",
            specs: vec![
                "specs/ingestion-contract.md",
                "specs/extraction-claims.md",
                "specs/graph-model.md",
                "specs/query-tools.md",
                "specs/entity-review.md",
                "specs/eval-claims.md",
                "specs/contradiction-review.md",
            ],
        },
        vec![],
        vec![],
    )
}

/// Spec-traced error envelope: one construction point for every error
/// path, so Invariant 3.2.5 (non-empty remediation) holds by construction
/// — the `ErrorResult::new` constructor itself rejects an empty list.
fn spec_error_envelope(
    code: &str,
    message: &str,
    spec: Option<&str>,
    module: &str,
    remediation: Vec<RemediationEntry>,
) -> serde_json::Value {
    let error = ErrorResult::new(code, message, None, spec, Some(module), vec![], remediation)
        .expect("remediation is non-empty by construction (Invariant 3.2.5)");
    serde_json::to_value(Envelope::error(
        "0.1",
        env!("CARGO_PKG_VERSION"),
        error,
        vec![],
    ))
    .expect("envelope serialization cannot fail")
}

/// Feedback envelope (genesis feedback integration): assemble, redact, and
/// optionally file an issue via `genesis::feedback::handle_feedback`. The
/// result maps the `GhResult` outcome into envelope data; failures surface
/// as error envelopes with the message verbatim.
fn feedback_envelope(
    kind: String,
    title: Option<&str>,
    dry_run: bool,
    from_last_error: bool,
    repo: &str,
) -> serde_json::Value {
    let mut args = genesis::feedback::FeedbackArgs::new(kind, dry_run, from_last_error);
    if let Some(title) = title {
        args = args.with_title(title);
    }
    match genesis::feedback::handle_feedback(
        &args,
        "bajan",
        env!("CARGO_PKG_VERSION"),
        repo,
        &std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
    ) {
        Ok(result) => {
            use genesis::feedback::gh::GhResult;
            let data = match result {
                GhResult::Created { url, number } => {
                    serde_json::json!({ "outcome": "created", "url": url, "number": number })
                }
                GhResult::FallbackUrl(url) => {
                    serde_json::json!({ "outcome": "fallback_url", "url": url })
                }
                GhResult::LocalFile(path) => serde_json::json!({
                    "outcome": "local_file",
                    "path": path.display().to_string()
                }),
            };
            serde_json::to_value(Envelope::success(
                env!("CARGO_PKG_VERSION"),
                env!("CARGO_PKG_VERSION"),
                EnvelopeKind::Ok,
                data,
                vec![],
                vec![],
            ))
            .expect("envelope serialization cannot fail")
        }
        Err(message) => serde_json::to_value(Envelope::error(
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION"),
            ErrorResult::new(
                "feedback_failed",
                &message,
                None,
                None,
                None,
                vec![],
                vec![RemediationEntry {
                    command: String::new(),
                    description: "Check the `gh` CLI is installed and authenticated, then retry."
                        .into(),
                }],
            )
            .expect("remediation is non-empty by construction (Invariant 3.2.5)"),
            vec![],
        ))
        .expect("envelope serialization cannot fail"),
    }
}

/// Convert a pipeline error into its error envelope (bajan-cdi: no
/// unreachable arm — every module returns real data, errors are the
/// only thing this sees).
/// The eval results envelope (`eval.claims`): the scored outcome plus the
/// ready-to-append `evals/results.md` row. Read-only — the harness never
/// opens a store (ev_readonly).
#[derive(Serialize)]
struct EvalReport<'a> {
    #[serde(flatten)]
    outcome: &'a crate::eval::EvalOutcome,
    results_row: String,
}

fn eval_envelope(corpus_path: &std::path::Path, run_path: &std::path::Path) -> serde_json::Value {
    let outcome = (|| -> Result<crate::eval::EvalOutcome, BajanError> {
        let corpus_json = std::fs::read_to_string(corpus_path)
            .map_err(|e| BajanError::Eval(format!("cannot read corpus fixture: {e}")))?;
        let run_json = std::fs::read_to_string(run_path)
            .map_err(|e| BajanError::Eval(format!("cannot read run manifest: {e}")))?;
        let corpus =
            crate::eval::load_corpus(&corpus_json).map_err(|e| BajanError::Eval(e.to_string()))?;
        let run = crate::eval::load_run(&run_json).map_err(|e| BajanError::Eval(e.to_string()))?;
        // Deterministic shape post-pass replay (`ex_shape_rejection`,
        // bajan-w17): the harness scores post-pass emission — the same
        // pass a live extraction applies after the cached call — so the
        // published record reflects what a real extraction would stage.
        let post_pass = crate::eval::apply_shape_post_pass(&corpus, &run);
        let removed = run.claims.len() - post_pass.claims.len();
        let mut outcome = crate::eval::score(&corpus, &post_pass);
        outcome.shape_filtered = removed;
        Ok(outcome)
    })();
    match outcome {
        Ok(outcome) => {
            // bajan-t6z tier 2: a run whose every candidate names an
            // episode absent from the corpus is the wrong-corpus failure
            // mode — refuse rather than publish a plausible-looking
            // results record built entirely on unknown episodes.
            if outcome.counts.emitted > 0 && outcome.unknown_episode_ids == outcome.counts.emitted {
                return spec_error_envelope(
                    "eval_error",
                    &format!(
                        "run '{}' references no known corpus episodes: all {} candidates name \
                         unknown episode ids absent from corpus '{}'@v{} — this is the \
                         wrong-corpus failure mode, not a low-scoring run",
                        outcome.run_id,
                        outcome.unknown_episode_ids,
                        outcome.corpus_id,
                        outcome.corpus_version
                    ),
                    Some("specs/eval-claims.md"),
                    "eval",
                    vec![RemediationEntry {
                        command: "bajan eval manifest --db bajan.db --json".into(),
                        description: "Export a real run manifest from the store, or score the \
                                      run against the corpus its episodes belong to."
                            .into(),
                    }],
                );
            }
            let row = crate::eval::results_row(&outcome);
            serde_json::to_value(Envelope::success(
                env!("CARGO_PKG_VERSION"),
                env!("CARGO_PKG_VERSION"),
                EnvelopeKind::Ok,
                EvalReport {
                    outcome: &outcome,
                    results_row: row,
                },
                vec![],
                vec![],
            ))
            .expect("envelope serialization cannot fail")
        }
        Err(err) => stub_envelope(&err),
    }
}

/// The eval run-manifest export envelope (bajan-t6z): the store's live
/// candidates for the selected extractor version as an `EvalRun` — the
/// producer half of the eval workflow. Read-only on the store.
#[derive(Serialize)]
struct EvalManifestReport<'a> {
    run: &'a crate::eval::EvalRun,
    extractor_version: &'a str,
    claim_count: usize,
    /// Candidates skipped because their evidence is the typed Unknown
    /// marker (no span to score against) — reported, never silent.
    skipped_unknown_evidence: usize,
    /// Where the bare manifest JSON was written, when `--out` was given.
    out: Option<String>,
}

fn eval_manifest_envelope(
    db_path: &str,
    version: Option<&str>,
    out: Option<&std::path::Path>,
) -> serde_json::Value {
    let db = match command_store(db_path) {
        Ok(db) => db,
        Err(envelope) => return envelope,
    };
    let manifest = match db.eval_manifest(version) {
        Ok(manifest) => manifest,
        Err(err) => return stub_envelope(&BajanError::Store(err.to_string())),
    };
    let selected = match (&manifest.selected, manifest.versions.as_slice()) {
        (Some(v), _) => v.clone(),
        (None, []) => {
            return spec_error_envelope(
                "eval_manifest_empty",
                "the store holds no extraction output — an unpinned export needs exactly one \
                 extraction run in the store",
                Some("specs/eval-claims.md"),
                "eval",
                vec![RemediationEntry {
                    command: "bajan extract --db bajan.db".into(),
                    description: "Produce extraction output to export, or pass \
                                  --extractor-version to pin the version to export."
                        .into(),
                }],
            );
        }
        (None, versions) => {
            return spec_error_envelope(
                "eval_manifest_ambiguous",
                &format!(
                    "the store holds multiple extractor versions ({}) — a run manifest scores \
                     exactly one run, so pass --extractor-version to select one",
                    versions.join(", ")
                ),
                Some("specs/eval-claims.md"),
                "eval",
                vec![RemediationEntry {
                    command: "bajan eval manifest --extractor-version <version> --db bajan.db"
                        .into(),
                    description: "Pin one of the listed versions; the manifest then carries \
                                  only that run's candidates."
                        .into(),
                }],
            );
        }
    };
    let mut skipped_unknown_evidence = 0usize;
    let claims: Vec<crate::eval::RunCandidate> = manifest
        .pairs
        .iter()
        .filter_map(|(node, lineage)| match &node.evidence {
            crate::store::Evidence::Span { text, .. } => Some(crate::eval::RunCandidate {
                episode_id: lineage.episode_id.clone(),
                text: node.text.clone(),
                evidence_span: text.clone(),
            }),
            crate::store::Evidence::Unknown => {
                skipped_unknown_evidence += 1;
                None
            }
        })
        .collect();
    let run = crate::eval::EvalRun {
        run_id: format!("store-export-{selected}"),
        extractor_version: selected.clone(),
        claims,
    };
    if let Some(out_path) = out {
        let write = std::fs::write(
            out_path,
            serde_json::to_string_pretty(&run).expect("run manifest serializes"),
        );
        if let Err(err) = write {
            return spec_error_envelope(
                "eval_manifest_write_failed",
                &format!("cannot write the manifest to {}: {err}", out_path.display()),
                Some("specs/eval-claims.md"),
                "eval",
                vec![RemediationEntry {
                    command: "bajan eval manifest --json".into(),
                    description: "Without --out the manifest is carried in the envelope \
                                  (data.run); fix the output path and retry."
                        .into(),
                }],
            );
        }
    }
    serde_json::to_value(Envelope::success(
        "0.1",
        env!("CARGO_PKG_VERSION"),
        EnvelopeKind::Ok,
        EvalManifestReport {
            run: &run,
            extractor_version: &selected,
            claim_count: run.claims.len(),
            skipped_unknown_evidence,
            out: out.map(|p| p.display().to_string()),
        },
        vec![],
        vec![],
    ))
    .expect("envelope serialization cannot fail")
}

fn stub_envelope(err: &BajanError) -> serde_json::Value {
    match err {
        BajanError::Store(message) => spec_error_envelope(
            "store_error",
            message,
            Some("specs/graph-model.md"),
            "store",
            vec![RemediationEntry {
                command: "bajan --help".into(),
                description: "The embedded store failed; check the database path and \
                              permissions (gm_embedded_store)."
                    .into(),
            }],
        ),
        BajanError::Eval(message) => spec_error_envelope(
            "eval_error",
            message,
            Some("specs/eval-claims.md"),
            "eval",
            vec![RemediationEntry {
                command: "bajan eval claims --corpus <fixture.json> --run <run.json> --json".into(),
                description: "The corpus or run fixture failed loading/validation; check \
                              the schema (ev_golden_corpus: non-empty version and ids, \
                              hedge markers within the gm_hedge_anchor vocabulary)."
                    .into(),
            }],
        ),
        BajanError::Config(message) => spec_error_envelope(
            "config_parse",
            message,
            None,
            "run",
            vec![RemediationEntry {
                command: "bajan query x".into(),
                description: "Fix or remove bajan.toml; allowed keys are \
                              staleness_window_days, default_budget, max_attempts — \
                              flat 'key = <integer>' lines only."
                    .into(),
            }],
        ),
    }
}

/// Envelope for the resolve command (bajan-7q8): either the identity
/// report — every persisted claim's lineage, status, supersession
/// tombstones, and staged invalidation proposals (`ex_supersession`,
/// `ex_mutation_proposal`) — or, with `--restage`, the explicit
/// human-only re-stage of one superseded claim back to `staged` (the
/// only path back, never an automated one). Read-only without
/// `--restage` (qt_readonly).
fn resolve_envelope(
    db_path: &str,
    restage: Option<usize>,
    actor: Option<&str>,
) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return stub_envelope(&BajanError::Store(err.to_string())),
    };
    resolve_with(&db, restage, actor)
}

/// The resolve envelope over an already-open store (testable seeding
/// point).
fn resolve_with(
    db: &crate::store::sqlite::SqliteStore,
    restage: Option<usize>,
    actor: Option<&str>,
) -> serde_json::Value {
    match restage {
        None => match resolve::resolve(db) {
            Ok(report) => serde_json::to_value(Envelope::success(
                env!("CARGO_PKG_VERSION"),
                env!("CARGO_PKG_VERSION"),
                EnvelopeKind::Ok,
                report,
                vec![],
                vec![],
            ))
            .expect("envelope serialization cannot fail"),
            Err(err) => resolve_error_envelope(&err),
        },
        Some(claim_key) => {
            let actor = actor
                .map(str::to_string)
                .or_else(|| std::env::var("USER").ok())
                .unwrap_or_else(|| "unknown".to_string());
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or_default();
            match resolve::restage(db, claim_key, &actor, now) {
                Ok(record) => serde_json::to_value(Envelope::success(
                    env!("CARGO_PKG_VERSION"),
                    env!("CARGO_PKG_VERSION"),
                    EnvelopeKind::Ok,
                    record,
                    vec![],
                    vec![],
                ))
                .expect("envelope serialization cannot fail"),
                Err(err) => resolve_error_envelope(&err),
            }
        }
    }
}

/// Error envelope for a refused or failed resolve (ex_supersession:
/// re-stage applies to superseded tombstoned claims only).
fn resolve_error_envelope(err: &BajanError) -> serde_json::Value {
    spec_error_envelope(
        "resolve_failed",
        &err.to_string(),
        Some(resolve::SPEC),
        "resolve",
        vec![RemediationEntry {
            command: "bajan resolve".into(),
            description: "Read the identity report first; only superseded (tombstoned) \
                          rejected claims can be re-staged, and only through this \
                          explicit action (ex_supersession)."
                .into(),
        }],
    )
}

/// Envelope for the human accept path (`gm_human_adopt`), backed by the
/// embedded SQLite store: batch accepts loop per claim — each is
/// individually audited and individually reversible; a refusal aborts the
/// batch with earlier adoptions standing.
fn adopt_envelope(db_path: &str, claims: &[usize], actor: Option<&str>) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return adopt_error_envelope(&err),
    };
    adopt_with(&db, claims, actor)
}

// ---- evidence check operator surface (specs/graph-model.md,
// gm_evidence_ref / gm_evidence_resolution / gm_evidence_check_record,
// bajan-5ux) ----

/// One evidence check in envelope form.
#[derive(Serialize)]
struct EvidenceCheckReport {
    claim_key: usize,
    resolution_state: &'static str,
    /// True when this run created the reference (the first check);
    /// re-checks report false.
    created: bool,
    episode_id: String,
    locator_scheme_version: String,
    observed_tier: Option<u8>,
    checked_at: u64,
}

fn evidence_check_envelope(db_path: &str, claim_key: usize) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return stub_envelope(&BajanError::Store(err.to_string())),
    };
    evidence_check_with(&db, claim_key)
}

/// The evidence check envelope over an already-open store (testable
/// seeding point, resolve_with precedent).
fn evidence_check_with(
    db: &crate::store::sqlite::SqliteStore,
    claim_key: usize,
) -> serde_json::Value {
    let checked_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    match db.evidence_check(claim_key, checked_at) {
        Ok(outcome) => serde_json::to_value(Envelope::success(
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION"),
            EnvelopeKind::Ok,
            EvidenceCheckReport {
                claim_key,
                resolution_state: outcome.check.resolution_state.code(),
                created: outcome.created,
                episode_id: outcome.reference.episode_id,
                locator_scheme_version: outcome.reference.locator_scheme_version,
                observed_tier: outcome.reference.observed_tier,
                checked_at: outcome.check.checked_at,
            },
            vec![],
            vec![],
        ))
        .expect("envelope serialization cannot fail"),
        Err(crate::store::StoreError::ClaimNotFound { claim_key }) => spec_error_envelope(
            "evidence_error",
            &format!(
                "no claim node keyed {claim_key} in this store — evidence checks name an \
                 existing claim key (gm_evidence_ref)"
            ),
            Some("specs/graph-model.md"),
            "evidence",
            vec![RemediationEntry {
                command: "bajan review --json".into(),
                description: "List staged claims with their keys, then re-run the check.".into(),
            }],
        ),
        Err(err) => stub_envelope(&BajanError::Store(err.to_string())),
    }
}

// ---- episode tombstone operator surface (specs/ingestion-contract.md,
// ic_deleted_tombstone / ic_deleted_recreate, bajan-aod) ----

/// One operator tombstone action in envelope form.
#[derive(Serialize)]
struct TombstoneReport {
    action: &'static str,
    episode_id: String,
    actor: String,
}

fn operator_actor(actor: Option<&str>) -> String {
    actor
        .map(str::to_string)
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "unknown".to_string())
}

fn delete_error_envelope(err: &StoreError) -> serde_json::Value {
    let code = match err {
        StoreError::DeleteRefused { .. } => "delete_refused",
        _ => "episode_not_found",
    };
    spec_error_envelope(
        code,
        &err.to_string(),
        Some("specs/ingestion-contract.md"),
        "delete",
        vec![RemediationEntry {
            command: "bajan delete <episode_id> --actor <id>".into(),
            description: "Deletion is permitted only when no claim supports the episode — \
                          lineage edges pin their episodes (gm_lineage_survives). Resolve or \
                          supersede the supporting claims first; unknown ids must be \
                          ingested before they can be deleted."
                .into(),
        }],
    )
}

fn delete_with(
    db: &crate::store::sqlite::SqliteStore,
    episode_id: &str,
    actor: Option<&str>,
) -> serde_json::Value {
    let actor = operator_actor(actor);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    match db.delete_episode(episode_id, now) {
        Ok(()) => serde_json::to_value(Envelope::success(
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION"),
            EnvelopeKind::Ok,
            TombstoneReport {
                action: "delete",
                episode_id: episode_id.to_string(),
                actor,
            },
            vec![],
            vec![],
        ))
        .expect("envelope serialization cannot fail"),
        Err(err) => delete_error_envelope(&err),
    }
}

fn delete_envelope(db_path: &str, episode_id: &str, actor: Option<&str>) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return delete_error_envelope(&err),
    };
    delete_with(&db, episode_id, actor)
}

fn revive_error_envelope(err: &StoreError) -> serde_json::Value {
    spec_error_envelope(
        "revive_refused",
        &err.to_string(),
        Some("specs/ingestion-contract.md"),
        "revive",
        vec![RemediationEntry {
            command: "bajan revive <episode_id> --actor <id>".into(),
            description: "Revive applies to tombstoned ids only — it is the only path that \
                          clears a deletion tombstone, and no automated path (re-ingest, \
                          batch replay, dump-recreate rebuild) ever clears one \
                          (ic_deleted_recreate)."
                .into(),
        }],
    )
}

fn revive_with(
    db: &crate::store::sqlite::SqliteStore,
    episode_id: &str,
    actor: Option<&str>,
) -> serde_json::Value {
    let actor = operator_actor(actor);
    match db.revive_episode(episode_id) {
        Ok(()) => serde_json::to_value(Envelope::success(
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION"),
            EnvelopeKind::Ok,
            TombstoneReport {
                action: "revive",
                episode_id: episode_id.to_string(),
                actor,
            },
            vec![],
            vec![],
        ))
        .expect("envelope serialization cannot fail"),
        Err(err) => revive_error_envelope(&err),
    }
}

fn revive_envelope(db_path: &str, episode_id: &str, actor: Option<&str>) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return revive_error_envelope(&err),
    };
    revive_with(&db, episode_id, actor)
}

/// The adopt envelope over an already-open store (testable seeding point).
fn adopt_with(
    db: &crate::store::sqlite::SqliteStore,
    claims: &[usize],
    actor: Option<&str>,
) -> serde_json::Value {
    let actor = actor
        .map(str::to_string)
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "unknown".to_string());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();

    let mut audits = Vec::new();
    for &claim_key in claims {
        match db.adopt(claim_key, &actor, now) {
            Ok(()) => {
                // Read the audit trail back (bajan-2sj: read failures emit
                // the envelope, never a panic).
                let trail = match db.audit() {
                    Ok(trail) => trail,
                    Err(err) => return adopt_read_error_envelope(&err),
                };
                if let Some(record) = trail.iter().rev().find(|a| a.claim_key == claim_key) {
                    audits.push(record.clone());
                }
            }
            Err(err) => return adopt_error_envelope(&err),
        }
    }
    serde_json::to_value(Envelope::success(
        "0.1",
        env!("CARGO_PKG_VERSION"),
        EnvelopeKind::Ok,
        audits,
        vec![],
        vec![],
    ))
    .expect("envelope serialization cannot fail")
}

/// Error envelope for a store read failure during adopt (bajan-2sj): a
/// corrupt store surfaces as `ok:false` with the governing spec — never a
/// process panic.
fn adopt_read_error_envelope(err: &StoreError) -> serde_json::Value {
    spec_error_envelope(
        "store_read_failed",
        &err.to_string(),
        Some(crate::store::sqlite::SPEC),
        "adopt",
        vec![RemediationEntry {
            command: "bajan adopt <claims>... --actor <id>".into(),
            description: "The store file failed a read; verify it is intact (specs/\
                          graph-model.md) or rebuild it from the episode stream plus extraction \
                          output (gm_embedded_store)."
                .into(),
        }],
    )
}

/// Error envelope for a refused adoption — spec-traced via the shared
/// construction point.
fn adopt_error_envelope(err: &StoreError) -> serde_json::Value {
    spec_error_envelope(
        "adopt_refused",
        &err.to_string(),
        Some("specs/graph-model.md"),
        "adopt",
        vec![RemediationEntry {
            command: "bajan adopt <claims>... --actor <id>".into(),
            description:
                "Adopt accepts staged (proposed) claims only; active and rejected claims are \
                 never touched, and no automated path can set active (gm_human_adopt)."
                    .into(),
        }],
    )
}

// ---- entity review (specs/entity-review.md, bajan-6j1) ----

/// Run the deterministic entity-resolution pass and emit its report
/// (`er_queue_entry`): the only producer of review-queue candidates.
fn er_envelope(db_path: &str, budget: usize) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return review_store_error_envelope(&err, "er"),
    };
    er_with(&db, budget)
}

/// The ER-pass envelope over an already-open store (testable).
fn er_with(db: &crate::store::sqlite::SqliteStore, budget: usize) -> serde_json::Value {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    match review::run_er_pass(db, budget, now) {
        Ok(report) => serde_json::to_value(Envelope::success(
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION"),
            EnvelopeKind::Ok,
            report,
            vec![],
            vec![],
        ))
        .expect("envelope serialization cannot fail"),
        Err(err) => stub_envelope(&BajanError::Store(err.to_string())),
    }
}

/// The contradiction-scan envelope (gm_contradicts_provenance): the
/// deterministic pass over ranked claims, reporting proposed/refused
/// contradicts pairs with honest exhaustion.
fn scan_envelope(db_path: &str, budget: usize) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return review_store_error_envelope(&err, "scan"),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    match contradict::run_contradiction_pass(&db, budget, now) {
        Ok(report) => serde_json::to_value(Envelope::success(
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION"),
            EnvelopeKind::Ok,
            report,
            vec![],
            vec![],
        ))
        .expect("envelope serialization cannot fail"),
        Err(err) => stub_envelope(&BajanError::Store(err.to_string())),
    }
}

/// The review-list envelope (`er_queue_transparency`): every open
/// candidate with both sides' ids, the evidence that produced the
/// proposal, supporting-episode counts, and queue age — oldest-first.
fn review_list_envelope(db_path: &str) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return review_store_error_envelope(&err, "review"),
    };
    review_list_with(&db)
}

fn review_list_with(db: &crate::store::sqlite::SqliteStore) -> serde_json::Value {
    let queue = match db.review_queue() {
        Ok(queue) => queue,
        Err(err) => return review_store_error_envelope(&err, "review"),
    };
    let counts = match db.review_episode_counts(&queue) {
        Ok(counts) => counts,
        Err(err) => return review_store_error_envelope(&err, "review"),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let entries: Vec<serde_json::Value> = queue
        .iter()
        .zip(counts)
        .map(|(record, (from_episodes, to_episodes))| {
            serde_json::json!({
                "from_claim": record.from_claim,
                "to_claim": record.to_claim,
                "evidence": record.evidence,
                "from_episodes": from_episodes,
                "to_episodes": to_episodes,
                "queued_at": record.queued_at,
                // Queue age in seconds (`er_queue_transparency`): a human
                // sees what they are leaving undecided and for how long.
                "age_seconds": now.saturating_sub(record.queued_at),
            })
        })
        .collect();
    serde_json::to_value(Envelope::success(
        "0.1",
        env!("CARGO_PKG_VERSION"),
        EnvelopeKind::Ok,
        serde_json::json!({ "queue": entries }),
        vec![],
        vec![],
    ))
    .expect("envelope serialization cannot fail")
}

/// Resolve one candidate (`er_human_resolution`): approve = merge,
/// reject = drop the proposal edge. Actor identity is mandatory — the
/// CLI defaults to $USER, the store refuses an empty actor.
fn review_resolve_envelope(
    db_path: &str,
    from: usize,
    to: usize,
    approve: bool,
    actor: Option<&str>,
) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return review_store_error_envelope(&err, "review"),
    };
    review_resolve_with(&db, from, to, approve, actor)
}

fn review_resolve_with(
    db: &crate::store::sqlite::SqliteStore,
    from: usize,
    to: usize,
    approve: bool,
    actor: Option<&str>,
) -> serde_json::Value {
    let actor = actor
        .map(str::to_string)
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "unknown".to_string());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let decision = if approve {
        crate::store::ReviewDecision::Approved
    } else {
        crate::store::ReviewDecision::Rejected
    };
    match db.resolve_review(from, to, decision, &actor, now) {
        Ok(()) => {
            // Read the audit record back (bajan-2sj discipline).
            let audits = match db.review_audits() {
                Ok(audits) => audits,
                Err(err) => return review_store_error_envelope(&err, "review"),
            };
            let record = audits
                .iter()
                .rev()
                .find(|a| {
                    (a.from_claim == from && a.to_claim == to)
                        || (a.from_claim == to && a.to_claim == from)
                })
                .cloned()
                .unwrap_or_else(|| panic!("just-written audit record must read back"));
            serde_json::to_value(Envelope::success(
                env!("CARGO_PKG_VERSION"),
                env!("CARGO_PKG_VERSION"),
                EnvelopeKind::Ok,
                record,
                vec![],
                vec![],
            ))
            .expect("envelope serialization cannot fail")
        }
        Err(err) => review_store_error_envelope(&err, "review"),
    }
}

/// Review-spec store errors surface as spec-traced error envelopes
/// (bajan-2sj discipline) — every refusal names `er_*` and the remedy.
fn review_store_error_envelope(err: &StoreError, module: &str) -> serde_json::Value {
    spec_error_envelope(
        "review_refused",
        &err.to_string(),
        Some("specs/entity-review.md"),
        module,
        vec![RemediationEntry {
            command: "bajan review list --json".into(),
            description: "Inspect the open queue with `bajan review list`; resolve a \
                          candidate with `bajan review approve|reject <from> <to> --actor <id>`. \
                          Candidates enter only via the deterministic pass (`bajan er`) — \
                          review commands never create them (er_queue_entry, \
                          er_human_resolution)."
                .into(),
        }],
    )
}

/// The contradiction-proposal pass envelope (cr_proposal_entry): the LLM
/// proposer over ranked claims, staging queue rows — never edges. A
/// configuration error (missing BAJAN_EXTRACTOR_* params) surfaces as a
/// spec-traced error envelope before any call.
fn propose_envelope(db_path: &str, budget: usize) -> serde_json::Value {
    let config = match crate::propose::ProposerConfig::from_env() {
        Ok(config) => config,
        Err(err) => {
            return spec_error_envelope(
                "proposer_config_error",
                &err.to_string(),
                Some(crate::propose::SPEC),
                "propose",
                vec![RemediationEntry {
                    command: "BAJAN_EXTRACTOR_MODEL=... BAJAN_EXTRACTOR_BASE_URL=... \
                             BAJAN_EXTRACTOR_API_KEY_ENV=... bajan propose --json"
                        .into(),
                    description: "Set the proposer config from the extractor env surface: the \
                                  model id, an OpenAI-compatible base URL, and the env-var NAME \
                                  holding the API key (never the key itself)."
                        .into(),
                }],
            );
        }
    };
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return proposal_store_error_envelope(&err, "propose"),
    };
    let proposer = crate::propose::LlmContradictionProposer::new(
        config.model_id,
        config.base_url,
        config.api_key_env,
        3,
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    match crate::propose::run_propose_pass(&db, &proposer, budget, now) {
        Ok(report) => serde_json::to_value(Envelope::success(
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION"),
            EnvelopeKind::Ok,
            report,
            vec![],
            vec![],
        ))
        .expect("envelope serialization cannot fail"),
        Err(err) => stub_envelope(&BajanError::Store(err.to_string())),
    }
}

/// The proposal-list envelope (`cr_queue_transparency`): every open
/// LLM-proposed contradiction with both claim keys, producer, rationale,
/// and queue age — oldest-first.
fn proposal_list_envelope(db_path: &str) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return proposal_store_error_envelope(&err, "proposal"),
    };
    let queue = match db.contradiction_queue() {
        Ok(queue) => queue,
        Err(err) => return proposal_store_error_envelope(&err, "proposal"),
    };
    serde_json::to_value(Envelope::success(
        "0.1",
        env!("CARGO_PKG_VERSION"),
        EnvelopeKind::Ok,
        serde_json::json!({ "proposals": queue }),
        vec![],
        vec![],
    ))
    .expect("envelope serialization cannot fail")
}

/// The proposal-resolve envelope (`cr_human_resolution`): an explicit
/// human command carrying actor identity — approve writes the provenanced
/// contradicts edge, reject drops only the proposal; exactly one audit
/// record either way. CLI defaults to $USER, the store refuses an empty
/// actor.
fn proposal_resolve_envelope(
    db_path: &str,
    from: usize,
    to: usize,
    approve: bool,
    actor: Option<&str>,
) -> serde_json::Value {
    let db = match crate::store::sqlite::SqliteStore::open(db_path) {
        Ok(db) => db,
        Err(err) => return proposal_store_error_envelope(&err, "proposal"),
    };
    let actor = actor
        .map(str::to_string)
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "unknown".to_string());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let decision = if approve {
        crate::store::ProposalDecision::Approved
    } else {
        crate::store::ProposalDecision::Rejected
    };
    match db.resolve_contradiction_proposal(from, to, decision, &actor, now) {
        Ok(()) => {
            // Read the audit record back (bajan-2sj discipline).
            let audits = match db.contradiction_audits() {
                Ok(audits) => audits,
                Err(err) => return proposal_store_error_envelope(&err, "proposal"),
            };
            let record = audits
                .iter()
                .rev()
                .find(|a| {
                    (a.from_claim == from && a.to_claim == to)
                        || (a.from_claim == to && a.to_claim == from)
                })
                .cloned()
                .unwrap_or_else(|| panic!("just-written audit record must read back"));
            serde_json::to_value(Envelope::success(
                env!("CARGO_PKG_VERSION"),
                env!("CARGO_PKG_VERSION"),
                EnvelopeKind::Ok,
                record,
                vec![],
                vec![],
            ))
            .expect("envelope serialization cannot fail")
        }
        Err(err) => proposal_store_error_envelope(&err, "proposal"),
    }
}

/// Proposal-spec store errors surface as spec-traced error envelopes
/// (bajan-2sj discipline) — every refusal names `cr_*` and the remedy.
fn proposal_store_error_envelope(err: &StoreError, module: &str) -> serde_json::Value {
    spec_error_envelope(
        "proposal_refused",
        &err.to_string(),
        Some(crate::propose::SPEC),
        module,
        vec![RemediationEntry {
            command: "bajan proposal list --json".into(),
            description: "Inspect the open proposal queue with `bajan proposal list`; resolve a \
                          proposal with `bajan proposal approve|reject <from> <to> --actor <id>`. \
                          Proposals enter only via the LLM pass (`bajan propose`) and never \
                          write edges before approval (cr_proposal_entry, cr_human_resolution)."
                .into(),
        }],
    )
}

/// Run a command and return its suite envelope as JSON.
///
/// This is the single serialization point: every command's output passes
/// through here, so the envelope contract cannot be bypassed.
pub fn run(command: Command, db_path: &str) -> String {
    // Workspace config (bajan-bku): strict bajan.toml in the working
    // directory; a missing file is byte-identical defaults, a broken one
    // fails at startup with a machine-readable envelope (exit 1).
    let cfg = match crate::config::BajanConfig::load() {
        Ok(Some(cfg)) => cfg,
        Ok(None) => crate::config::BajanConfig::default(),
        Err(err) => {
            return serde_json::to_string(&stub_envelope(&BajanError::Config(err.to_string())))
                .expect("envelope serialization cannot fail");
        }
    };
    // Resolution order (bajan-bku): CLI flag > config file > built-in
    // default (256).
    let resolve_budget =
        |flag: Option<usize>| -> usize { flag.or(cfg.default_budget).unwrap_or(256) };
    let value = match &command {
        Command::Version => {
            serde_json::to_value(version_envelope()).expect("envelope serialization cannot fail")
        }
        Command::Ingest => {
            // The converter submits the normalized episode stream on stdin
            // as a JSON array (ic_stream-schema).
            use std::io::Read;
            let mut input = String::new();
            let _ = std::io::stdin().read_to_string(&mut input);
            ingest_stream_envelope(db_path, &input)
        }
        Command::Extract => extract_envelope(db_path, &cfg),
        Command::Resolve { restage, actor } => {
            resolve_envelope(db_path, *restage, actor.as_deref())
        }
        Command::Query {
            pattern,
            budget,
            scope,
        } => query_envelope(db_path, pattern, resolve_budget(*budget), scope, &cfg),
        Command::Contradict { claims, budget } => {
            contradict_envelope(db_path, claims, resolve_budget(*budget))
        }
        Command::Adopt { claims, actor } => adopt_envelope(db_path, claims, actor.as_deref()),
        Command::Delete { episode_id, actor } => {
            delete_envelope(db_path, episode_id, actor.as_deref())
        }
        Command::Revive { episode_id, actor } => {
            revive_envelope(db_path, episode_id, actor.as_deref())
        }
        Command::Er { budget } => er_envelope(db_path, resolve_budget(*budget)),
        Command::Scan { budget } => scan_envelope(db_path, resolve_budget(*budget)),
        Command::Review { action } => match action {
            ReviewAction::List => review_list_envelope(db_path),
            ReviewAction::Approve { from, to, actor } => {
                review_resolve_envelope(db_path, *from, *to, true, actor.as_deref())
            }
            ReviewAction::Reject { from, to, actor } => {
                review_resolve_envelope(db_path, *from, *to, false, actor.as_deref())
            }
        },
        Command::Propose { budget } => propose_envelope(db_path, resolve_budget(*budget)),
        Command::Proposal { action } => match action {
            ProposalAction::List => proposal_list_envelope(db_path),
            ProposalAction::Approve { from, to, actor } => {
                proposal_resolve_envelope(db_path, *from, *to, true, actor.as_deref())
            }
            ProposalAction::Reject { from, to, actor } => {
                proposal_resolve_envelope(db_path, *from, *to, false, actor.as_deref())
            }
        },
        Command::Eval { action } => match action {
            EvalAction::Claims { corpus, run } => eval_envelope(corpus, run),
            EvalAction::Manifest {
                extractor_version,
                out,
            } => eval_manifest_envelope(db_path, extractor_version.as_deref(), out.as_deref()),
        },
        Command::Evidence { action } => match action {
            EvidenceAction::Check { claim_key } => evidence_check_envelope(db_path, *claim_key),
        },
        Command::Feedback {
            kind,
            title,
            dry_run,
            from_last_error,
            repo,
        } => feedback_envelope(
            kind.clone(),
            title.as_deref(),
            *dry_run,
            *from_last_error,
            repo,
        ),
    };
    serde_json::to_string(&value).expect("envelope serialization cannot fail")
}

/// Open the store for a command; the `db_path` carries the `--db` value
/// resolved by the caller (empty string = in-memory, used by unit tests).
fn command_store(db_path: &str) -> Result<crate::store::sqlite::SqliteStore, serde_json::Value> {
    let path = if db_path.is_empty() {
        ":memory:"
    } else {
        db_path
    };
    crate::store::sqlite::SqliteStore::open(path).map_err(|err| {
        spec_error_envelope(
            "store_error",
            &err.to_string(),
            Some("specs/graph-model.md"),
            "store",
            vec![RemediationEntry {
                command: "bajan --help".into(),
                description: "The embedded store could not be opened; check the --db path \
                              and permissions (gm_embedded_store)."
                    .into(),
            }],
        )
    })
}

/// Ingest a submitted episode stream (JSON array of episode records),
/// emitting one outcome record per submitted episode (ic_outcome-schema).
/// Thin wrapper: opens the store, then delegates to `ingest_with`.
fn ingest_stream_envelope(db_path: &str, stream: &str) -> serde_json::Value {
    match command_store(db_path) {
        Ok(db) => ingest_with(&db, stream),
        Err(value) => value,
    }
}

/// The ingest envelope over an already-open store (testable seeding point).
fn ingest_with(db: &crate::store::sqlite::SqliteStore, stream: &str) -> serde_json::Value {
    let records: Result<Vec<ingest::EpisodeRecord>, _> = serde_json::from_str(stream);
    let records = match records {
        Ok(records) => records,
        Err(err) => {
            return spec_error_envelope(
                "malformed_stream",
                &format!("the episode stream is not valid JSON: {err}"),
                Some("specs/ingestion-contract.md"),
                "ingest",
                vec![RemediationEntry {
                    command: "bajan ingest < stream.json --json".into(),
                    description: "Submit the normalized episode stream as a JSON array of \
                                  episode records (see specs/ingestion-contract.md)."
                        .into(),
                }],
            );
        }
    };
    let results = ingest::persist_stream(db, &records);
    let outcomes: Vec<serde_json::Value> = records
        .iter()
        .zip(results)
        .map(|(record, result)| {
            let outcome = match result {
                Ok(outcome) => serde_json::to_value(outcome).expect("ingest outcome serializes"),
                Err(err) => {
                    serde_json::json!({ "outcome": "store_error", "message": err.to_string() })
                }
            };
            serde_json::json!({
                "episode_id": record.id,
                "outcome": outcome,
            })
        })
        .collect();
    serde_json::to_value(Envelope::success(
        "0.1",
        env!("CARGO_PKG_VERSION"),
        EnvelopeKind::Ok,
        serde_json::json!({ "outcomes": outcomes }),
        vec![],
        vec![],
    ))
    .expect("envelope serialization cannot fail")
}

/// Run the deterministic extraction pass and emit its report. Thin wrapper
/// opening the store from `--db`.
/// The extraction envelope over an already-open store (testable).
fn extract_envelope(db_path: &str, cfg: &crate::config::BajanConfig) -> serde_json::Value {
    let db = match command_store(db_path) {
        Ok(db) => db,
        Err(value) => return value,
    };
    extract_with(&db, cfg)
}

fn extract_with(
    db: &crate::store::sqlite::SqliteStore,
    cfg: &crate::config::BajanConfig,
) -> serde_json::Value {
    // Extractor selection from the environment (bajan-9av): misconfig
    // fails at selection with a machine-readable spec error envelope —
    // never mid-run. The retry budget comes from bajan.toml when set
    // (bajan-bku); env vars stay the extractor's own surface.
    let mut config = extract::ExtractorConfig::from_env();
    config.max_attempts = cfg.max_attempts;
    let extractor = match config.select() {
        Ok(extractor) => extractor,
        Err(err) => {
            return spec_error_envelope(
                "extractor_config",
                &err.to_string(),
                Some("specs/extraction-claims.md"),
                "extract",
                vec![RemediationEntry {
                    command: "BAJAN_EXTRACTOR=atomic bajan extract".into(),
                    description: "Select the default deterministic extractor (atomic is the \
                                  default; llm needs BAJAN_EXTRACTOR_MODEL, \
                                  BAJAN_EXTRACTOR_BASE_URL and BAJAN_EXTRACTOR_API_KEY_ENV)."
                        .into(),
                }],
            );
        }
    };
    // Run-record telemetry for this invocation (`ex_run_record`): one row
    // per extraction call, recorded by run_extract_with. Rows are
    // per-process here; durable run-row persistence is future work.
    let mut runs = extract::ExtractionRunStore::default();
    match extract::run_extract_with(db, extractor.as_ref(), &mut runs) {
        Ok(report) => serde_json::to_value(Envelope::success(
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION"),
            EnvelopeKind::Ok,
            report,
            vec![],
            vec![],
        ))
        .expect("envelope serialization cannot fail"),
        Err(err) => stub_envelope(&err),
    }
}

/// Run the first read query and emit the result record (qt_query-schema:
/// budget-status vocabulary complete/budget-exhausted, hits carry status
/// verbatim and their persisted-episode lineage; `scope` applies
/// qt_scope_filtering and is echoed on the result).
fn query_envelope(
    db_path: &str,
    pattern: &str,
    budget: usize,
    scope: &[String],
    cfg: &crate::config::BajanConfig,
) -> serde_json::Value {
    let db = match command_store(db_path) {
        Ok(db) => db,
        Err(value) => return value,
    };
    query_with(&db, pattern, budget, scope, cfg)
}

/// The query envelope over an already-open store (testable seeding point).
fn query_with(
    db: &crate::store::sqlite::SqliteStore,
    pattern: &str,
    budget: usize,
    scope: &[String],
    cfg: &crate::config::BajanConfig,
) -> serde_json::Value {
    let window = cfg
        .staleness_window_days
        .unwrap_or(query::STALENESS_WINDOW_DAYS);
    let result = query::search_with_window(
        db,
        pattern,
        budget,
        window,
        if scope.is_empty() { None } else { Some(scope) },
    );
    match result {
        Ok(result) => serde_json::to_value(Envelope::success(
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION"),
            EnvelopeKind::Ok,
            result,
            vec![],
            vec![],
        ))
        .expect("envelope serialization cannot fail"),
        Err(err) => stub_envelope(&BajanError::Store(err.to_string())),
    }
}

/// Run the contradiction read and emit the result record
/// (qt_contradiction_query: contradicts pairs plus staged invalidation
/// proposals over the queried claims — graph structure only, never
/// adjudicated).
fn contradict_envelope(db_path: &str, claims: &[usize], budget: usize) -> serde_json::Value {
    let db = match command_store(db_path) {
        Ok(db) => db,
        Err(value) => return value,
    };
    contradict_with(&db, claims, budget)
}

/// The contradiction envelope over an already-open store (testable
/// seeding point).
fn contradict_with(
    db: &crate::store::sqlite::SqliteStore,
    claims: &[usize],
    budget: usize,
) -> serde_json::Value {
    match query::contradictions(db, claims, budget) {
        Ok(result) => serde_json::to_value(Envelope::success(
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION"),
            EnvelopeKind::Ok,
            result,
            vec![],
            vec![],
        ))
        .expect("envelope serialization cannot fail"),
        Err(err) => stub_envelope(&BajanError::Store(err.to_string())),
    }
}

/// Exit status for an emitted envelope: 0 when the envelope reports `ok`,
/// 1 when it reports failure. Machine consumers gating on exit status must
/// never see success for an error envelope (bajan-aan).
pub fn exit_code(json: &str) -> i32 {
    let v: serde_json::Value =
        serde_json::from_str(json).expect("bajan always emits valid JSON envelopes");
    if v["ok"].as_bool().unwrap_or(false) {
        0
    } else {
        1
    }
}

/// Human-readable one-line message from a clap error (bajan-3w1):
/// - `DisplayHelpOnMissingArgumentOrSubcommand` (bare `bajan`) renders the
///   about line first — that's the tool's purpose, not the mistake, so
///   substitute an explicit "subcommand required" message.
/// - Other kinds render `error: <summary>` then detail lines; the summary
///   alone is often useless ("the following required arguments were not
///   provided:"), so take the first *paragraph* (up to the blank line
///   separating message from usage), newline-collapsed to one line.
fn clap_error_message(err: &clap::Error) -> String {
    if err.kind() == clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
        return "a subcommand is required (run bajan --help)".to_string();
    }
    let rendered = err.to_string();
    let paragraph = rendered
        .split("\n\n")
        .next()
        .unwrap_or(&rendered)
        .trim_start_matches("error: ");
    let mut message = String::new();
    for (i, line) in paragraph.lines().enumerate() {
        if i > 0 {
            message.push_str("; ");
        }
        message.push_str(line.trim());
    }
    if message.is_empty() {
        return "argument error".to_string();
    }
    message
}

/// Envelope for clap parse failures (bajan-ts6): the envelope is the single
/// output format, so a bad invocation must still emit ok:false JSON — never
/// clap's plain-text usage error. `spec_ref` is `None`: argument errors are
/// governed by the genesis envelope contract itself, not a pipeline spec.
pub fn argument_error_envelope(err: &clap::Error) -> String {
    let message = clap_error_message(err);
    serde_json::to_string(&spec_error_envelope(
        "argument_error",
        &message,
        None,
        "cli",
        vec![RemediationEntry {
            command: "bajan --help".into(),
            description: "Run with --help for the accepted subcommands and flags.".into(),
        }],
    ))
    .expect("envelope serialization cannot fail")
}

/// Render an envelope JSON string as a short human-readable line.
///
/// Text mode is a convenience rendering of the same envelope — never a
/// second output format with different content.
pub fn render_text(json: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(json).expect("run() always emits valid JSON");
    if v["ok"].as_bool().unwrap_or(false) {
        let data = &v["data"];
        // bajan-lp6: query results are the primary human read surface —
        // render the hit list instead of a status banner. All other ok
        // envelopes (version/ingest/extract/adopt/review/er) keep the
        // short banner form.
        if let Some(hits) = data["hits"].as_array() {
            let status = data["status"].as_str().unwrap_or("ok");
            let mut out = format!("query {} — {} hit(s)\n", status, hits.len());
            if hits.is_empty() {
                out.push_str("  (no matching claims)\n");
            }
            for h in hits {
                let text = h["text"].as_str().unwrap_or("");
                let preview: String = text.chars().take(72).collect();
                let tier = h["authority_tier"].as_u64().unwrap_or(0);
                let staleness = if h["stale"].as_bool().unwrap_or(false) {
                    "stale"
                } else {
                    "fresh"
                };
                out.push_str(&format!(
                    "  #{} tier={} {} — {}\n",
                    h["claim_key"].as_u64().unwrap_or(0),
                    tier,
                    staleness,
                    preview,
                ));
            }
            if let Some(warning) = data["staleness_warning"].as_object() {
                out.push_str(&format!(
                    "  ! stale best hit #{} (cutoff {})\n",
                    warning["claim_key"].as_u64().unwrap_or(0),
                    warning["data_cutoff"].as_str().unwrap_or("?"),
                ));
            }
            // Coverage surfacing (bajan-913): a corpus with gaps names
            // its limitation in text mode too. The note carries the
            // counts verbatim; if it's ever missing (schema drift) the
            // counts are formatted from the object's fields so the
            // renderer never drops them (RO5U CLAR-002). Index the Value,
            // not the Map — Map indexing panics on missing keys, Value
            // indexing yields Null (the old unwrap_or was unreachable
            // behind that panic).
            if data["coverage"].as_object().is_some() {
                let cov = &data["coverage"];
                let note = cov["note"].as_str().map(str::to_string).unwrap_or_else(|| {
                    format!(
                        "corpus partially extracted: {} of {} persisted episodes have no live extraction output",
                        cov["unextracted"].as_u64().unwrap_or(0),
                        cov["total"].as_u64().unwrap_or(0),
                    )
                });
                out.push_str(&format!("  ! coverage: {note}\n"));
            }
            // qt_coverage_status (bajan-alb): the zero-hit ingest-coverage
            // marker — declared-but-unpersisted episodes mean the empty
            // answer may be answerable later; a bare not-found would deny
            // that. Same Value-indexing discipline as the note above.
            if data["ingest_coverage"].as_object().is_some() {
                let cov = &data["ingest_coverage"];
                out.push_str(&format!(
                    "  ! coverage-partial: {} of {} declared episode(s) persisted — the question may be answerable later\n",
                    cov["persisted"].as_u64().unwrap_or(0),
                    cov["declared"].as_u64().unwrap_or(0),
                ));
            }
            return out.trim_end().to_string();
        }
        if data["episodes_processed"].is_u64() {
            // Extract report: honest counts plus every machine-readable
            // failure surface, one line each.
            let mut out = format!(
                "extract: processed {} episode(s), proposed {} claim(s), superseded {}",
                data["episodes_processed"].as_u64().unwrap_or(0),
                data["candidates_proposed"].as_u64().unwrap_or(0),
                data["superseded"].as_u64().unwrap_or(0),
            );
            let gated = data["gate_rejections"]
                .as_array()
                .map(Vec::len)
                .unwrap_or(0);
            let parked = data["parked"].as_array().map(Vec::len).unwrap_or(0);
            if gated > 0 || parked > 0 {
                out.push_str(&format!("\n  gate-rejected {gated}, parked {parked}"));
            }
            // Per-episode park telemetry (bajan-gso): id, reason code,
            // failure class, attempts — diagnosable from the render,
            // never from sqlite spelunking. Fields read off the Value
            // (never the Map) so schema drift degrades to "?", not a
            // panic.
            for ep in data["parked"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
                let id = ep["episode_id"].as_str().unwrap_or("?");
                let reason = &ep["reason"];
                let code = reason["code"].as_str().unwrap_or("unknown");
                let class = &reason["class"];
                let class_code = match class["kind"].as_str() {
                    Some(kind) => match class["code"].as_u64() {
                        Some(http) => format!("{kind}-{http}"),
                        None => kind.to_string(),
                    },
                    None => "unknown".to_string(),
                };
                match reason["attempts"].as_u64() {
                    Some(attempts) => out.push_str(&format!(
                        "\n  ! {id} parked: {code} ({class_code}) after {attempts} attempts"
                    )),
                    None => out.push_str(&format!("\n  ! {id} parked: {code}")),
                }
            }
            if let Some(cap) = data["spend_cap"].as_object() {
                out.push_str(&format!(
                    "\n  ! spend cap reached: spent ${:.6} of ${:.6} cap ({} unaccounted call(s)); \
                     {} episode(s) left pending — raise BAJAN_MAX_SPEND_USD and rerun",
                    cap["spent_usd"].as_f64().unwrap_or(0.0),
                    cap["cap_usd"].as_f64().unwrap_or(0.0),
                    cap["unaccounted_calls"].as_u64().unwrap_or(0),
                    cap["episodes_left_pending"].as_u64().unwrap_or(0),
                ));
            }
            return out;
        }
        if data["run"].is_object() {
            // Eval manifest export: the machine-consumable form IS the
            // JSON manifest, so text mode prints it bare — `bajan eval
            // manifest > run.json` feeds `eval claims --run` directly.
            return serde_json::to_string_pretty(&data["run"]).unwrap_or_else(|_| "{}".to_string());
        }
        if data["results_row"].is_string() {
            // Eval results: the metrics, the unknowns, and the row ready
            // for evals/results.md.
            let metric = |key: &str| -> String {
                if data[key].is_null() {
                    "unknown".into()
                } else {
                    data[key].to_string()
                }
            };
            let unknowns = data["unknown_metrics"]
                .as_array()
                .map(|u| {
                    u.iter()
                        .map(|x| x.as_str().unwrap_or("?").to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "(none)".into());
            return format!(
                "eval {}@v{} run {} (extractor {})\n  precision={} recall={} hedge_preservation={}\n  per-case judgments: {}\n  unknown metrics: {}\n  results.md row: {}",
                data["corpus_id"].as_str().unwrap_or("?"),
                data["corpus_version"].as_str().unwrap_or("?"),
                data["run_id"].as_str().unwrap_or("?"),
                data["extractor_version"].as_str().unwrap_or("?"),
                metric("precision"),
                metric("recall"),
                metric("hedge_preservation"),
                data["judgments"].as_array().map(|j| j.len()).unwrap_or(0),
                unknowns,
                data["results_row"].as_str().unwrap_or(""),
            );
        }
        format!(
            "{} v{} ({})",
            data["name"].as_str().unwrap_or("bajan"),
            v["cli_version"].as_str().unwrap_or("?"),
            data["status"].as_str().unwrap_or("ok"),
        )
    } else {
        let data = &v["data"];
        let mut out = format!(
            "error: {} ({})",
            data["code"].as_str().unwrap_or("?"),
            data["message"].as_str().unwrap_or(""),
        );
        if let Some(spec) = data["spec_ref"].as_str() {
            out.push_str(&format!("\n  spec: {spec}"));
        }
        if let Some(remediation) = data["remediation"].as_array() {
            for r in remediation {
                out.push_str(&format!(
                    "\n  fix: {} — {}",
                    r["command"].as_str().unwrap_or(""),
                    r["description"].as_str().unwrap_or(""),
                ));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::{EpisodeRecord, Locator, SourceMeta};

    fn envelope_of(command: Command) -> serde_json::Value {
        serde_json::from_str(&run(command, ":memory:")).expect("run() emits JSON")
    }

    fn seed_episode() -> EpisodeRecord {
        EpisodeRecord {
            id: "ep-seed".into(),
            text: "The parser resolves spans deterministically.".into(),
            locator: Locator::Span("heading:Notes".into()),
            source: SourceMeta {
                source_type: "episode".into(),
                data_cutoff: Some("2026-01-01".into()),
                authority_tier: 2,
                tags: vec!["workspace:dev".into()],
            },
        }
    }

    fn staged_seed_node() -> (crate::store::ClaimNode, crate::store::Lineage) {
        (
            crate::store::ClaimNode {
                text: "The parser resolves spans deterministically.".into(),
                valid_at: None,
                invalid_at: None,
                data_cutoff: Some("2026-01-01".into()),
                status: crate::store::ClaimStatus::Staged,
                scope: "workspace:dev".into(),
                source_type: "episode".into(),
                evidence: crate::store::Evidence::Span {
                    text: "The parser resolves spans deterministically.".into(),
                    locator: "heading:Notes".into(),
                },
            },
            crate::store::Lineage {
                episode_id: "ep-seed".into(),
                extractor_version: "0.1.0".into(),
            },
        )
    }

    fn stream_json() -> String {
        serde_json::to_string(&[seed_episode()]).expect("stream serializes")
    }

    #[test]
    fn version_envelope_is_ok_suite() {
        let v = envelope_of(Command::Version);
        assert_eq!(v["ok"].as_bool(), Some(true));
        assert_eq!(v["envelope_version"].as_str(), Some("0.1"));
        assert_eq!(v["envelope_kind"].as_str(), Some("version"));
        assert_eq!(v["cli_version"].as_str(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(v["data"]["name"].as_str(), Some("bajan"));
    }

    #[test]
    fn json_flag_parses_after_subcommand() {
        let cli = Cli::try_parse_from(["bajan", "version", "--json"]).expect("parse");
        assert!(cli.json);
        assert!(matches!(cli.command, Command::Version));
    }

    // ic_outcome-schema: every submitted episode gets exactly one outcome
    // record; the vertical slice's thin path is ingest → extract → query.
    #[test]
    fn ingest_then_extract_then_query_end_to_end() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();

        let v = ingest_with(&db, &stream_json());
        assert_eq!(v["ok"].as_bool(), Some(true), "ingest emits ok: {v}");
        assert_eq!(
            v["data"]["outcomes"][0]["outcome"]["outcome"], "persisted",
            "the episode persisted"
        );

        // Idempotence at the CLI layer: re-submitting converges.
        let v = ingest_with(&db, &stream_json())
            .as_object()
            .cloned()
            .unwrap();
        let _ = &v; // outcome records already checked in ingest tests

        let report = extract_with(&db, &crate::config::BajanConfig::default());
        assert_eq!(report["ok"].as_bool(), Some(true));
        assert_eq!(report["data"]["episodes_processed"], 1);

        let result = query_with(
            &db,
            "parser",
            100,
            &[],
            &crate::config::BajanConfig::default(),
        );
        assert_eq!(result["ok"].as_bool(), Some(true), "query emits ok");
        assert_eq!(result["data"]["status"], "complete");
        assert_eq!(result["data"]["hits"].as_array().map(Vec::len), Some(1));
        assert_eq!(result["data"]["hits"][0]["status"], "staged");
        assert_eq!(result["data"]["hits"][0]["episodes"][0], "ep-seed");
    }

    // qt_bounded_traversal: a truncated CLI search reports budget-exhausted —
    // two matching claims seeded, budget 1: the walk must stop early and say
    // so rather than report a silently partial `complete`.
    #[test]
    fn query_envelope_reports_budget_exhaustion_honestly() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        ingest_with(&db, &stream_json());
        extract_with(&db, &crate::config::BajanConfig::default());
        // A second matching claim so the budget (1) stops the walk with
        // claims remaining — the precondition `budget-exhausted` exists to
        // report.
        let (mut node, lineage) = staged_seed_node();
        node.text = "The parser resolves spans predictably.".into();
        db.insert_claim(&node, &[lineage], "ep-seed-2").unwrap();
        db.insert_episode(&EpisodeRecord {
            id: "ep-seed-2".into(),
            ..seed_episode()
        })
        .unwrap();
        let v = query_with(
            &db,
            "parser",
            1,
            &[],
            &crate::config::BajanConfig::default(),
        );
        assert_eq!(v["data"]["status"], "budget-exhausted");
        assert_eq!(v["data"]["hits"].as_array().map(Vec::len), Some(1));
    }

    // Coverage surfacing at the CLI layer (bajan-913): the --json
    // envelope carries the gap vs total episode counts, and the
    // zero-claims EARS shape still identifies the limitation.
    #[test]
    fn query_json_envelope_carries_coverage_counts() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        ingest_with(&db, &stream_json());
        extract_with(&db, &crate::config::BajanConfig::default());
        // The parked/pending shape: persisted, never extracted — what a
        // mid-run kill or retry-budget park leaves behind.
        db.insert_episode(&EpisodeRecord {
            id: "ep-parked".into(),
            ..seed_episode()
        })
        .unwrap();

        let v = query_with(
            &db,
            "parser",
            100,
            &[],
            &crate::config::BajanConfig::default(),
        );
        let coverage = &v["data"]["coverage"];
        assert_eq!(coverage["unextracted"], 1, "one episode never extracted");
        assert_eq!(coverage["total"], 2, "both episodes persisted");
        assert!(coverage["note"].is_string(), "note present: {coverage}");

        // EARS verbatim: zero claims over the partial corpus still
        // identifies its coverage limitation — silence is the bug.
        let v = query_with(
            &db,
            "no-such-text",
            100,
            &[],
            &crate::config::BajanConfig::default(),
        );
        assert_eq!(v["data"]["hits"].as_array().map(Vec::len), Some(0));
        assert_eq!(v["data"]["coverage"]["unextracted"], 1);
        assert_eq!(v["data"]["coverage"]["total"], 2);
    }

    // qt_scope_filtering at the CLI layer: `--scope` filters hits by the
    // resolved tag projection (union of supporting episodes' tags) and the
    // requested scope is echoed on the result record; the unscoped read
    // (empty scope slice) is unchanged.
    #[test]
    fn query_scope_flag_filters_by_tag_projection_and_echoes_scope() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        ingest_with(&db, &stream_json());
        extract_with(&db, &crate::config::BajanConfig::default());
        // A second matching claim backed by an ops-tagged episode.
        let (mut node, _) = staged_seed_node();
        node.text = "The parser resolves spans predictably.".into();
        let ops_episode = EpisodeRecord {
            id: "ep-ops".into(),
            source: SourceMeta {
                tags: vec!["topic:ops".into()],
                ..seed_episode().source
            },
            ..seed_episode()
        };
        let (_, ops_lineage) = staged_seed_node();
        let ops_lineage = crate::store::Lineage {
            episode_id: "ep-ops".into(),
            ..ops_lineage
        };
        db.insert_episode(&ops_episode).unwrap();
        db.insert_claim(
            &node,
            &[ops_lineage],
            "The parser resolves spans predictably.",
        )
        .unwrap();

        // Unscoped: both hits.
        let v = query_with(
            &db,
            "parser",
            16,
            &[],
            &crate::config::BajanConfig::default(),
        );
        assert_eq!(v["data"]["scope"].as_array().map(Vec::len), Some(0));
        assert_eq!(v["data"]["hits"].as_array().map(Vec::len), Some(2));

        // Scoped to topic:api (disjoint): honestly empty, never blended.
        let v = query_with(
            &db,
            "parser",
            16,
            &["topic:api".to_string()],
            &crate::config::BajanConfig::default(),
        );
        assert_eq!(v["data"]["scope"][0], "topic:api");
        assert_eq!(v["data"]["status"], "complete");
        assert_eq!(v["data"]["hits"].as_array().map(Vec::len), Some(0));

        // Scoped to topic:ops: only the ops-backed claim.
        let v = query_with(
            &db,
            "parser",
            16,
            &["topic:ops".to_string()],
            &crate::config::BajanConfig::default(),
        );
        let hits = v["data"]["hits"].as_array().unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["episodes"][0], "ep-ops");

        // The --scope flag parses (repeated and comma-separated).
        let cli = Cli::try_parse_from([
            "bajan",
            "query",
            "parser",
            "--scope",
            "topic:ops",
            "--scope",
            "workspace:dev,topic:api",
        ])
        .expect("query --scope parses");
        let Command::Query { scope, .. } = cli.command else {
            panic!("expected the query subcommand");
        };
        assert_eq!(scope.len(), 3);
    }

    // qt_contradiction_query at the CLI layer: `bajan contradict` returns
    // exactly the contradicts edges plus staged proposals over the queried
    // claims — structure only, statuses verbatim, no verdict field.
    #[test]
    fn contradict_subcommand_reports_pairs_and_proposals() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        ingest_with(&db, &stream_json());
        extract_with(&db, &crate::config::BajanConfig::default());
        let (node, lineage) = staged_seed_node();
        db.insert_claim(
            &node,
            &[lineage],
            "The parser resolves spans deterministically.",
        )
        .unwrap();
        // Claim 0 (from extract) contradicts claim 1 (seeded above);
        // claim 1 is adopted first — proposals stage against active
        // claims only (bajan-2hp) — and then a proposal is staged
        // against it.
        db.adopt(1, "test-actor", 1).unwrap();
        db.insert_edge(0, crate::store::EdgeLabel::Contradicts, 1)
            .unwrap();
        db.stage_invalidation_proposal(1, "ep-seed").unwrap();

        let v = contradict_with(&db, &[0], 16);
        assert_eq!(v["ok"].as_bool(), Some(true), "{v}");
        let pairs = v["data"]["pairs"].as_array().unwrap();
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0]["from"]["claim_key"], 0);
        assert_eq!(pairs[0]["to"]["claim_key"], 1);
        assert_eq!(pairs[0]["to"]["status"], "active");
        assert_eq!(pairs[0]["to"]["episodes"][0], "ep-seed");
        // The proposal is against an unqueried claim here — not reported.
        assert_eq!(v["data"]["proposals"].as_array().map(Vec::len), Some(0));

        let v = contradict_with(&db, &[1], 16);
        let proposals = v["data"]["proposals"].as_array().unwrap();
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0]["causing_episode_id"], "ep-seed");

        // The subcommand parses with multiple claim keys and --budget.
        let cli = Cli::try_parse_from(["bajan", "contradict", "0", "1", "--budget", "8"])
            .expect("contradict parses");
        let Command::Contradict { claims, budget } = cli.command else {
            panic!("expected the contradict subcommand");
        };
        assert_eq!(claims, vec![0, 1]);
        assert_eq!(budget, Some(8));
    }

    // ic_batch_duplicate: within one stream the first occurrence persists,
    // later ones are rejected with the machine-readable duplicate reason.
    #[test]
    fn ingest_reports_duplicate_reason_for_intra_batch_repeats() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        let record = serde_json::to_value(seed_episode()).expect("seed serializes");
        let stream = serde_json::to_string(&[record.clone(), record]).expect("stream serializes");
        let v = ingest_with(&db, &stream);
        assert_eq!(v["ok"].as_bool(), Some(true));
        let outcomes = v["data"]["outcomes"].as_array().expect("outcomes array");
        assert_eq!(outcomes.len(), 2, "one outcome per submitted episode");
        assert_eq!(outcomes[0]["outcome"]["outcome"], "persisted");
        assert_eq!(outcomes[1]["outcome"]["outcome"], "rejected");
        assert_eq!(outcomes[1]["outcome"]["reason"], "duplicate");
        assert_eq!(db.episodes().expect("episodes read").len(), 1);
    }

    // ic_empty_stream: a zero-episode stream is a valid no-op, never an
    // error — ok envelope, zero outcome records, unchanged graph.
    #[test]
    fn empty_stream_is_a_valid_noop() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        let v = ingest_with(&db, "[]");
        assert_eq!(v["ok"].as_bool(), Some(true));
        assert_eq!(v["data"]["outcomes"].as_array().map(Vec::len), Some(0));
        assert_eq!(db.episodes().expect("episodes read").len(), 0);
    }

    #[test]
    fn adopt_subcommand_parses() {
        let cli =
            Cli::try_parse_from(["bajan", "adopt", "0", "--actor", "sasha"]).expect("adopt parses");
        assert!(matches!(cli.command, Command::Adopt { .. }));
    }

    #[test]
    fn adopt_envelope_is_ok_for_seeded_store() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        db.insert_episode(&seed_episode()).unwrap();
        let (node, lineage) = staged_seed_node();
        db.insert_claim(
            &node,
            &[lineage],
            "The parser resolves spans deterministically.",
        )
        .unwrap();
        let v = adopt_with(&db, &[0], Some("sasha"));
        assert_eq!(v["ok"].as_bool(), Some(true), "adopt emits ok envelope");
        assert_eq!(v["data"][0]["actor"], "sasha");
    }

    // EDGE-001 (ro5u): a no-op accept must not report success.
    #[test]
    fn adopt_requires_at_least_one_claim_key() {
        assert!(Cli::try_parse_from(["bajan", "adopt"]).is_err());
    }

    #[test]
    fn adopt_cli_on_empty_store_is_honest_error() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        let v = adopt_with(&db, &[0], Some("sasha"));
        assert_eq!(v["ok"].as_bool(), Some(false));
        assert_eq!(v["data"]["spec_ref"], "specs/graph-model.md");
    }

    // --- evidence check envelope (bajan-5ux) ---------------------------

    /// The writing command resolves a seeded claim, creates the reference
    /// on first check, and re-checks reuse it; the envelope carries the
    /// tri-state code and observed tier.
    #[test]
    fn evidence_check_envelope_resolves_seeded_claim() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        db.insert_episode(&seed_episode()).unwrap();
        let (node, lineage) = staged_seed_node();
        let claim_key = db
            .insert_claim(
                &node,
                &[lineage],
                "The parser resolves spans deterministically.",
            )
            .unwrap();

        let v = evidence_check_with(&db, claim_key);
        assert_eq!(v["ok"].as_bool(), Some(true));
        assert_eq!(v["data"]["resolution_state"], "resolved");
        assert_eq!(v["data"]["created"], true);
        assert_eq!(v["data"]["episode_id"], "ep-seed");
        assert_eq!(v["data"]["observed_tier"], 2);
        assert_eq!(v["data"]["locator_scheme_version"], "local-span-v1");

        let v2 = evidence_check_with(&db, claim_key);
        assert_eq!(v2["ok"].as_bool(), Some(true));
        assert_eq!(
            v2["data"]["created"], false,
            "re-check reuses the reference"
        );
        // Append-only: two records after two runs.
        assert_eq!(db.evidence_checks(claim_key).unwrap().len(), 2);
    }

    /// An unknown claim key is an honest spec-traced error, never a
    /// fabricated record.
    #[test]
    fn evidence_check_unknown_claim_is_honest_error() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        let v = evidence_check_with(&db, 99);
        assert_eq!(v["ok"].as_bool(), Some(false));
        assert_eq!(v["data"]["spec_ref"], "specs/graph-model.md");
        assert!(db.evidence_checks(99).unwrap().is_empty());
    }

    // ---- episode tombstone operator surface (bajan-aod) ----

    #[test]
    fn delete_revive_cli_args_parse() {
        let cli = Cli::try_parse_from(["bajan", "delete", "ep-001", "--actor", "sasha"]).unwrap();
        let Command::Delete { episode_id, actor } = cli.command else {
            panic!("expected delete")
        };
        assert_eq!(episode_id, "ep-001");
        assert_eq!(actor.as_deref(), Some("sasha"));

        let cli = Cli::try_parse_from(["bajan", "revive", "ep-001"]).unwrap();
        assert!(matches!(cli.command, Command::Revive { .. }));
    }

    #[test]
    fn delete_envelope_reports_the_operator_action() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        db.insert_episode(&seed_episode()).unwrap();
        let v = delete_with(&db, "ep-seed", Some("sasha"));
        assert_eq!(v["ok"].as_bool(), Some(true), "delete emits ok envelope");
        assert_eq!(v["data"]["action"], "delete");
        assert_eq!(v["data"]["episode_id"], "ep-seed");
        assert_eq!(v["data"]["actor"], "sasha");
        assert!(db.get_episode("ep-seed").unwrap().is_none());
    }

    #[test]
    fn delete_on_unknown_episode_is_honest_error_with_remediation() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        let v = delete_with(&db, "ep-never", Some("sasha"));
        assert_eq!(v["ok"].as_bool(), Some(false));
        assert_eq!(v["envelope_kind"].as_str(), Some("error"));
        assert_eq!(
            v["data"]["spec_ref"].as_str(),
            Some("specs/ingestion-contract.md")
        );
        assert!(!v["data"]["remediation"].as_array().unwrap().is_empty());
    }

    #[test]
    fn revive_on_non_tombstoned_id_is_honest_error_with_remediation() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        let v = revive_with(&db, "ep-never", Some("sasha"));
        assert_eq!(v["ok"].as_bool(), Some(false));
        assert_eq!(v["envelope_kind"].as_str(), Some("error"));
        assert_eq!(
            v["data"]["spec_ref"].as_str(),
            Some("specs/ingestion-contract.md")
        );
        assert!(!v["data"]["remediation"].as_array().unwrap().is_empty());
    }

    #[test]
    fn revive_envelope_reports_the_operator_action() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        db.insert_episode(&seed_episode()).unwrap();
        db.delete_episode("ep-seed", 1_700_000_000).unwrap();
        let v = revive_with(&db, "ep-seed", Some("sasha"));
        assert_eq!(v["ok"].as_bool(), Some(true), "revive emits ok envelope");
        assert_eq!(v["data"]["action"], "revive");
        assert_eq!(v["data"]["episode_id"], "ep-seed");
    }

    #[test]
    fn resolve_report_on_empty_store_is_an_honest_empty_read() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        let v = resolve_with(&db, None, None);
        assert_eq!(v["ok"].as_bool(), Some(true));
        assert_eq!(v["data"]["claims"].as_array().map(|a| a.len()), Some(0));
        assert_eq!(v["data"]["superseded"].as_u64(), Some(0));
    }

    #[test]
    fn resolve_restage_refusal_is_spec_traced_error_with_remediation() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        let v = resolve_with(&db, Some(7), Some("sasha"));
        assert_eq!(v["ok"].as_bool(), Some(false));
        assert_eq!(v["envelope_kind"].as_str(), Some("error"));
        assert_eq!(
            v["data"]["spec_ref"].as_str(),
            Some("specs/extraction-claims.md")
        );
        let remediation = v["data"]["remediation"].as_array().unwrap();
        assert!(!remediation.is_empty(), "Invariant 3.2.5");
    }

    #[test]
    fn resolve_cli_args_parse() {
        let cli = Cli::try_parse_from(["bajan", "resolve"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Resolve { restage: None, .. }
        ));
        let cli = Cli::try_parse_from(["bajan", "resolve", "--restage", "3", "--actor", "sasha"])
            .unwrap();
        let Command::Resolve { restage, actor } = cli.command else {
            panic!("expected resolve")
        };
        assert_eq!(restage, Some(3));
        assert_eq!(actor.as_deref(), Some("sasha"));
    }

    #[test]
    fn malformed_stream_is_a_spec_traced_error() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        let v = ingest_with(&db, "not json at all");
        assert_eq!(v["ok"].as_bool(), Some(false));
        assert_eq!(v["data"]["spec_ref"], "specs/ingestion-contract.md");
    }

    #[test]
    fn exit_code_is_zero_only_for_ok_envelopes() {
        // bajan-aan: exit status mirrors the envelope.
        assert_eq!(exit_code(&run(Command::Version, ":memory:")), 0);
        assert_eq!(
            exit_code(&run(
                Command::Resolve {
                    restage: None,
                    actor: None
                },
                ":memory:"
            )),
            0
        );
        assert_eq!(
            exit_code(&run(
                Command::Resolve {
                    restage: Some(7),
                    actor: None
                },
                ":memory:"
            )),
            1
        );
    }

    // bajan-lp6: text mode must render the query hit list — the banner-only
    // rendering made the primary human read surface silently empty while
    // `--json` returned hits.
    #[test]
    fn text_render_renders_query_hits() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        ingest_with(&db, &stream_json());
        extract_with(&db, &crate::config::BajanConfig::default());
        let json = query_with(
            &db,
            "parser",
            100,
            &[],
            &crate::config::BajanConfig::default(),
        );
        let text = render_text(&json.to_string());
        assert!(
            text.contains("parser resolves spans deterministically"),
            "hit text missing: {text}"
        );
        assert!(text.contains("#"), "claim_key missing: {text}");
        assert!(text.contains("tier=2"), "authority_tier missing: {text}");
        assert!(
            text.contains("stale") || text.contains("fresh"),
            "staleness missing: {text}"
        );
    }

    // Coverage note (bajan-913): text mode names the limitation when the
    // corpus has gaps and stays silent on a fully covered corpus —
    // never noise.
    #[test]
    fn text_render_emits_coverage_note_only_when_partial() {
        let db = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        ingest_with(&db, &stream_json());
        extract_with(&db, &crate::config::BajanConfig::default());
        db.insert_episode(&EpisodeRecord {
            id: "ep-parked".into(),
            ..seed_episode()
        })
        .unwrap();

        let json = query_with(
            &db,
            "parser",
            100,
            &[],
            &crate::config::BajanConfig::default(),
        );
        let text = render_text(&json.to_string());
        assert!(text.contains("! coverage:"), "limitation named: {text}");
        assert!(text.contains("1 of 2"), "both counts present: {text}");

        let complete = crate::store::sqlite::SqliteStore::open_in_memory().unwrap();
        ingest_with(&complete, &stream_json());
        extract_with(&complete, &crate::config::BajanConfig::default());
        let text = render_text(
            &query_with(
                &complete,
                "parser",
                100,
                &[],
                &crate::config::BajanConfig::default(),
            )
            .to_string(),
        );
        assert!(
            !text.contains("! coverage:"),
            "no note when complete: {text}"
        );
    }

    // CLAR-002 (RO5U): the renderer never drops the counts — when the
    // note string is missing from the coverage object (schema drift),
    // the line is formatted from the unextracted/total fields instead.
    // Spend-cap stop in text mode (bajan-8cc): the human surface names
    // the failure, the money, and the resume path.
    #[test]
    fn render_text_extract_reports_spend_cap_stop() {
        let json = r#"{"ok":true,"data":{"episodes_processed":2,"candidates_proposed":2,
            "superseded":0,"proposals_staged":0,"gate_rejections":[],"parked":[],
            "spend_cap":{"spent_usd":0.000006,"cap_usd":0.000005,"unaccounted_calls":0,
            "episodes_left_pending":1}}}"#;
        let text = render_text(json);
        assert!(text.contains("spend cap reached"), "got: {text}");
        assert!(text.contains("0.000006"), "spent amount: {text}");
        assert!(text.contains("left pending"), "resume path: {text}");
        assert!(
            text.contains("BAJAN_MAX_SPEND_USD"),
            "env var named: {text}"
        );
    }

    /// Per-episode park telemetry (bajan-gso): id, reason code, class,
    /// attempts — diagnosable from the render, not sqlite spelunking.
    #[test]
    fn render_text_extract_names_parked_episodes_with_class_and_attempts() {
        let json = r#"{"ok":true,"data":{"episodes_processed":1,"candidates_proposed":0,
            "superseded":0,"proposals_staged":0,"gate_rejections":[],
            "parked":[{"episode_id":"ep-1","reason":{"code":"repeated_call_failure",
            "attempts":3,"class":{"kind":"timeout"}}}]}}"#;
        let text = render_text(json);
        assert!(text.contains("ep-1 parked"), "got: {text}");
        assert!(
            text.contains("repeated_call_failure"),
            "reason code: {text}"
        );
        assert!(text.contains("timeout"), "class code: {text}");
        assert!(text.contains("3 attempts"), "attempts: {text}");
    }

    #[test]
    fn render_text_coverage_fallback_formats_counts() {
        let json = r#"{"ok":true,"data":{"status":"complete","hits":[],"scope":[],"staleness_warning":null,"coverage":{"unextracted":3,"total":9}}}"#;
        let text = render_text(json);
        assert!(
            text.contains("! coverage:"),
            "coverage line present: {text}"
        );
        assert!(text.contains("3 of 9"), "counts formatted: {text}");
    }

    #[test]
    fn text_render_includes_remediation_hint() {
        let text = render_text(&run(
            Command::Resolve {
                restage: Some(7),
                actor: None,
            },
            ":memory:",
        ));
        assert!(text.contains("error:"), "got: {text}");
        assert!(text.contains("specs/extraction-claims.md"), "got: {text}");
    }

    // ---- eval manifest export (bajan-t6z) ----

    // The store→manifest producer: a real store's staged candidates for
    // the (single) extraction-run version export as a run manifest
    // `load_run` accepts — the documented eval workflow consumes a real
    // run, not hand-authored JSON.
    #[test]
    fn eval_manifest_envelope_exports_staged_candidates() {
        let path = std::env::temp_dir().join(format!("bajan-t6z-manifest-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db =
            crate::store::sqlite::SqliteStore::open(path.to_str().expect("utf8 path")).unwrap();
        ingest_with(&db, &stream_json());
        extract_with(&db, &crate::config::BajanConfig::default());
        drop(db);
        let v = serde_json::from_str::<serde_json::Value>(&run(
            Command::Eval {
                action: EvalAction::Manifest {
                    extractor_version: None,
                    out: None,
                },
            },
            path.to_str().expect("utf8 path"),
        ))
        .expect("envelope");
        assert_eq!(v["ok"].as_bool(), Some(true), "got: {v}");
        assert_eq!(v["data"]["claim_count"].as_u64(), Some(1));
        assert_eq!(v["data"]["skipped_unknown_evidence"].as_u64(), Some(0));
        let version = v["data"]["extractor_version"].as_str().expect("version");
        assert!(!version.is_empty(), "extractor version stamped");
        // The manifest itself validates through the published loader.
        let run_json = serde_json::to_string(&v["data"]["run"]).expect("run serializes");
        let manifest = crate::eval::load_run(&run_json).expect("exported manifest loads");
        assert_eq!(manifest.claims.len(), 1);
        assert_eq!(manifest.claims[0].episode_id, "ep-seed");
        assert_eq!(
            manifest.claims[0].text,
            "The parser resolves spans deterministically."
        );
        assert_eq!(manifest.claims[0].evidence_span, manifest.claims[0].text);
        assert_eq!(manifest.extractor_version, version);
        // Text mode prints the bare manifest JSON — `> run.json` feeds
        // `eval claims --run` directly.
        let text = render_text(&run(
            Command::Eval {
                action: EvalAction::Manifest {
                    extractor_version: None,
                    out: None,
                },
            },
            path.to_str().expect("utf8 path"),
        ));
        let bare: serde_json::Value =
            serde_json::from_str(&text).expect("text mode prints bare manifest JSON");
        assert_eq!(
            bare["run_id"].as_str(),
            Some(format!("store-export-{version}").as_str())
        );
        assert_eq!(bare["claims"].as_array().map(Vec::len), Some(1));
        let _ = std::fs::remove_file(&path);
    }

    // A store holding several extraction-run versions is honestly
    // ambiguous — the export refuses and names the versions rather than
    // silently mixing runs into one manifest.
    #[test]
    fn eval_manifest_refuses_ambiguous_extractor_version() {
        let path = std::env::temp_dir().join(format!("bajan-t6z-ambiguous-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db =
            crate::store::sqlite::SqliteStore::open(path.to_str().expect("utf8 path")).unwrap();
        ingest_with(&db, &stream_json());
        extract_with(&db, &crate::config::BajanConfig::default());
        db.mark_extracted("ep-seed", "det-9.9.9").unwrap();
        drop(db);
        let v = serde_json::from_str::<serde_json::Value>(&run(
            Command::Eval {
                action: EvalAction::Manifest {
                    extractor_version: None,
                    out: None,
                },
            },
            path.to_str().expect("utf8 path"),
        ))
        .expect("envelope");
        assert_eq!(v["ok"].as_bool(), Some(false), "got: {v}");
        let message = v["data"]["message"].as_str().expect("message");
        assert!(
            message.contains("det-9.9.9"),
            "refusal lists the candidate versions, got: {message}"
        );
        let _ = std::fs::remove_file(&path);
    }

    // An explicit --extractor-version disambiguates: it selects that
    // run's candidates, honestly empty when the version has none.
    #[test]
    fn eval_manifest_explicit_version_selects_honestly_empty() {
        let path = std::env::temp_dir().join(format!("bajan-t6z-explicit-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db =
            crate::store::sqlite::SqliteStore::open(path.to_str().expect("utf8 path")).unwrap();
        ingest_with(&db, &stream_json());
        extract_with(&db, &crate::config::BajanConfig::default());
        db.mark_extracted("ep-seed", "det-9.9.9").unwrap();
        drop(db);
        let v = serde_json::from_str::<serde_json::Value>(&run(
            Command::Eval {
                action: EvalAction::Manifest {
                    extractor_version: Some("det-9.9.9".into()),
                    out: None,
                },
            },
            path.to_str().expect("utf8 path"),
        ))
        .expect("envelope");
        assert_eq!(v["ok"].as_bool(), Some(true), "got: {v}");
        assert_eq!(v["data"]["claim_count"].as_u64(), Some(0));
        assert_eq!(v["data"]["extractor_version"].as_str(), Some("det-9.9.9"));
        let _ = std::fs::remove_file(&path);
    }

    // No extraction output at all: nothing to export — refuse with the
    // remediation instead of an empty manifest `load_run` would reject.
    #[test]
    fn eval_manifest_refuses_store_without_extraction_output() {
        let v = envelope_of(Command::Eval {
            action: EvalAction::Manifest {
                extractor_version: None,
                out: None,
            },
        });
        assert_eq!(v["ok"].as_bool(), Some(false));
        let message = v["data"]["message"].as_str().expect("message");
        assert!(
            message.to_lowercase().contains("no extraction output"),
            "got: {message}"
        );
    }
}
