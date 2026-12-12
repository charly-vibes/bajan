# Project status brief

## Purpose / current state

none

## Focus

none

## In flight

- bajan-42n — Evidence anchors: persistent, resolvable evidence references for claims (B1) (status: deferred; priority: 0; age: 38d)
- bajan-khw — Entity identity registry: reviewed assertions, never auto-merge (B2) (status: deferred; priority: 1; age: 38d; blocked by: bajan-42n)
- bajan-4rj — bug: days_from_iso accepts non-canonical dates — leading + year and month/day beyond calendar (status: open; priority: 2; age: 15d)
- bajan-7n3 — bug: dump/restore drops the audits, restages, evidence_refs, evidence_checks tables — human decision trail lost on rebuild (status: open; priority: 2; age: 15d)
- bajan-a57 — Burn-in: real-provider LLM smoke run at book scale — cost/latency/failure profile (status: open; priority: 2; age: 73d)
- bajan-b1z — Temporal semantics: bitemporal as-of queries beyond optional string dates (B5) (status: deferred; priority: 2; age: 38d)
- bajan-j7m — Typed domain relation assertions: optional namespaced statement layer (B4) (status: deferred; priority: 2; age: 38d)
- bajan-trd — bug: insert_claim returns claim_count()-1, not the written row's key — lineage attaches to wrong/sparse key (status: open; priority: 2; age: 15d)
- bajan-4hv — Implement openspec change add-optional-jev-verification (status: open; priority: 3; age: 73d; blocked by: bajan-sbs)
- bajan-kl8 — Dont interop adapter: export claims/evidence refs, import decision records (B7, experiment only) (status: deferred; priority: 3; age: 38d)
- bajan-sbs — HITL gate: approve openspec proposal add-optional-jev-verification (status: open; priority: 3; age: 73d)
- bajan-oyw — Track upstream specodelic resolver fix (charly-vibes/specodelic#1) (status: deferred; priority: 4; age: 74d)

## Blocked / waiting

- bajan-khw — Entity identity registry: reviewed assertions, never auto-merge (B2) (status: deferred; priority: 1; age: 38d; blocked by: bajan-42n)
- bajan-4hv — Implement openspec change add-optional-jev-verification (status: open; priority: 3; age: 73d; blocked by: bajan-sbs)

## Next / ready

- bajan-4rj — bug: days_from_iso accepts non-canonical dates — leading + year and month/day beyond calendar (status: open; priority: 2; age: 15d)
- bajan-7n3 — bug: dump/restore drops the audits, restages, evidence_refs, evidence_checks tables — human decision trail lost on rebuild (status: open; priority: 2; age: 15d)
- bajan-a57 — Burn-in: real-provider LLM smoke run at book scale — cost/latency/failure profile (status: open; priority: 2; age: 73d)
- bajan-trd — bug: insert_claim returns claim_count()-1, not the written row's key — lineage attaches to wrong/sparse key (status: open; priority: 2; age: 15d)
- bajan-sbs — HITL gate: approve openspec proposal add-optional-jev-verification (status: open; priority: 3; age: 73d)

## Parked

none

### Needs re-triage

none

## Recent

- a19ea731ca13a7c4ef7d499056909a33eaaf1aff deps: genesis-vibes 0.17 (2026-12-03T21:42:59Z)
- a22ff47507a2b9c3f71eadc8422e02d30a799aa2 chore(wai): close session handoff (2026-11-27T23:29:32Z)
- d8a8d6c18dfe2971260ce8ec95d45b9fc0ff4297 chore: bd state (llg/4rj/7n3/trd notes) + baseline refresh (2026-11-27T23:27:24Z)
- 430cc3110b3479d871bd2dd0a01a4489ae0575e9 chore(whisper): kaya/hegel durables + branch handoff (2026-11-27T23:25:33Z)
- 8f7a119a75232512f6b9312b2f850ec352f77a38 chore: pipeline run state for bajan-llg (2026-11-27T23:02:32Z)
(195 more omitted)

## Health + confidence

Health: **amber** — basis: signals — owner: none — reason: orphan_commits: 1 commits in the 14-day window link no tracker id or open work-item path: a19ea731ca13a7c4ef7d499056909a33eaaf1aff (deps: genesis-vibes 0.17)
- signal: orphan commits — 1 commits in the 14-day window link no tracker id or open work-item path: a19ea731ca13a7c4ef7d499056909a33eaaf1aff (deps: genesis-vibes 0.17)

## Sources & freshness

| source | status | observed_at | staleness | detail |
| --- | --- | --- | --- | --- |
| beads | present | 2026-11-27T23:01:04Z | stale | none |
| git | present | 2026-12-03T21:42:59Z | stale | none |
| openspec | present | 2026-12-03T21:43:00Z | fresh | none |
| whisper | present | 2026-11-27T23:25:06Z | stale | none |
| curation | present | 2026-11-18T21:12:09Z | stale | none |

Curation: updated_at 2026-11-18T21:12:09Z; confirmed_at none.

Freshness: generated_at 2026-12-12T14:16:38Z; per-source observed_at and staleness are listed above.
