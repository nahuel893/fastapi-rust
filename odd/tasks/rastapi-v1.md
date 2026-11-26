# rastapi-v1

Objective: RastApi v1, a FastAPI-like web framework for Rust built on `axum`.
Branches: one per roadmap step (`feat/NN-name`). Delivery: small pull requests stacked to `main`, one per step; each targets its parent branch until the parent merges. Test runner: `cargo test --workspace`.
Design: `docs/superpowers/specs/2026-11-25-rastapi-v1-design.md`. Plans: `docs/superpowers/plans/`.

## Specs

- S1. "la idea es tener un fastapi en rust", built on `axum` ("Opcion 2"), and "todo lo que esconde FastApi estaria bueno aprenderlo. Y tambien lo superficial que ofrece".
- S2. API shape: "Si me gustaria C. Primero B y despues agregamos A, para los decoradores."
- S3. Scope of v1: FastAPI points 1 to 7 plus 9 ("Perfecto me gusta el corte").
- S4. "arma un path que sea atomico, asi vas trabajando punto por punto. En PR's chicas."
- S5. "un arbol de dependencias de cada feature. Asi tenemos cual depende de cada una. Y cual se puede hacer en paralelo. Ideal para delegar a subagentes (Opus 5.5)"
- S6. "importante que el codigo sea limpio, escalable y optimizado."
- S7. "Usar Lean para demostrar algoritmos criticos. IMPORTANTE. Tambien tener un listado de algoritmos criticos."
- S8. "Usar TDD."
- S9. "Generar documentacion."
- S10. "Esta disponible antigravity cli (agy --dangerously-skip-permisions) para que le deleges trabajo a gemini Neon, en high."
- S11. "tener medidas de rendimiento en comparacion a FastAPI."
- S12. "gemini Neon estaria genial como agente verificador. Es decir, antes de cerrar una feature. este modelo intenta romperla o buscarle un bug. Cuando sea acabe la cuota de gemini Neon, usas opus 5.5 nomas"

Acceptance criteria and checks for each step are in the design document (roadmap, engineering standards, critical algorithms C1-C7, benchmarks, adversarial verification).

## Tasks

| ID | Step | Specs | Route | Status | Commit |
|----|------|-------|-------|--------|--------|
| T0 | 0 Skeleton | S4, S6, S9 | inline | done | 4d8ad85 |
| T1 | 1 App and routes | S1, S2, S8, S9, S12 | inline | done | 6fcc4c4, 86dc7fe |
| T1b | 1b Benchmark harness | S11 | delegated (Opus 5.5) | done | acb089f, 5477724 |
| T2 | 2 Minimal `/openapi.json` (C1, C2) | S3, S7, S8 | delegated (Opus 5.5) | done | 1138c22..28829e2 |
| T3 | 3 `Schema` trait | S3, S8 | delegated (Opus 5.5) | done | 6cceaf9, 3d21b8b |
| T4 | 4 Path parameters (C6) | S3, S7, S8 | delegated (Opus 5.5) | done | 679ac42..1730b4f |
| T5 | 5 Query parameters | S3, S8 | to decide at wave 5 | pending | |
| T6 | 6 JSON body (C3) | S3, S7, S8 | to decide at wave 5 | pending | |
| T7 | 7 `#[derive(Schema)]` (C3) | S3, S7, S8 | after T6 | pending | |
| T8 | 8 Validation (C4, C5, C6) | S3, S7, S8 | inline | pending | |
| T9 | 9 Responses | S3, S8 | to decide at wave 5 | pending | |
| T10 | 10 Errors | S3, S8 | inline | pending | |
| T11 | 11 Headers and cookies (C7) | S3, S7, S8 | to decide at wave 5 | pending | |
| T12 | 12 `/docs` | S3, S8 | delegated (Opus 5.5) | in progress | |
| T13 | 13 Route macros | S2, S8 | inline | pending | |

Every task from T1 on closes with adversarial verification (S12), its guide chapter (S9) and, when it touches the request path, its benchmark scenario (S11).

## Log

- L1 (2026-11-25, original request): "Hola Claude, este proyecto será para crear una versión de RastApi pero escrita en Rust. ¿Qué te parece?" Correction: "Perdon quice decir \"FastAPI\"".
- L2 (2026-11-25): design approved ("Aprobado."), critical algorithm list approved ("Okey la lista. Arranca.").
- L3 (2026-11-25): environment: Rust 1.99, git, gh, python 3.14, uv, agy 1.5.15 present; Lean, FastAPI and a load generator are not installed. Directory was not a git repository; initialized locally. No GitHub repository yet.
- L4 (2026-11-25): forecast is far above 400 changed lines in total; delivery is one pull request per step, as requested in S4.
- L5 (2026-11-25): T0 done in 4d8ad85 on `feat/00-skeleton`. Gates observed passing: fmt, clippy -D warnings, test (0 tests), doc -D warnings. No red test: the step adds no behavior. Adversarial verification not run: nothing to attack yet; it starts at T1. Pull request pending: no GitHub repository yet.
- L6 (2026-11-25, user): "desactiva la review de gentle-ai. Creo que ya te explique como seran las revisiones automaticas Gemini Neon y Opus 5.5. EN high ambos." Gentle AI review disabled for this clone. The one review already granted for T0 (risk lens) had returned `approved`; its acknowledgement was not run. Reviews are the adversarial verification of S12 only: Gemini 4 Neon high, fallback Opus 5.5 high.
- L7 (2026-11-25, user): "Si hacelo y de momento privado. Arranca". Private GitHub repository created; PR #1 opened for T0. A local tooling file (`.atl/skill-registry.md`) had been committed by mistake in b13555b; it was untracked and ignored in a follow-up commit, but remains in that commit's history.
- L8 (2026-11-25): T1 done on `feat/01-app-routes`. RED observed (unresolved imports `rastapi::Json`, `rastapi::RastApi`), then GREEN. Adversarial verification by Gemini 4 Neon (high): 3 blockers, 3 advisories, all confirmed and corrected in 86dc7fe; recheck limited to the blockers returned "resolved" for all three. The tests added in the correction pin behavior that already existed, so they had no RED. Gates observed passing: fmt, clippy -D warnings, test (11 integration + 10 doc tests), doc. Path-template cases found by the verifier are recorded as inputs for the step 2 plan. Decision by the assistant: keep `HEAD` answered on `get` routes (HTTP recommends it; FastAPI answers 405), documented as a known difference.
- L9 (2026-11-25, user): "Si, continua." Installed Lean 4.36 (elan, user-level) and oha. T1b, T2 and T3 are delegated to three parallel writers (Opus 5.5), one git worktree and branch each under `../RastApi-worktrees/`, all from `feat/01-app-routes`. Trigger evidence: three independent units with disjoint files, each several files and well over 100 lines (S5); parent context is also long. Plan: `docs/superpowers/plans/2026-11-25-rastapi-wave-1b-2-3.md`. T2 and T3 both add the same `serde_json` line and each adds lines to `lib.rs`; the parent rebases T2 onto T3 at integration.
- L10 (2026-11-25): T3 done on `feat/03-schema`. Writer observed RED (unresolved imports), then GREEN. Parent checked the diff against the allowed files and re-ran the schema tests. Adversarial verification by Gemini 4 Neon (high): 3 blockers, 2 advisories, all confirmed; corrected by the same writer in 3d21b8b (RED observed for 9 tests first); recheck limited to the blockers returned "resolved" for all three. Gates reported passing by the writer: fmt, clippy, test (29 schema + 11 routes + 21 doc tests), doc. Decision by the assistant: integer schemas publish exact ranges (amends the plan's table). Follow-ups recorded in the guide: non-finite floats (step 9), integer spelling `1.0` (step 8, C5). Integration order changed to a linear chain to keep shared files conflict-free: 01 -> 03 -> 02 -> 01b.
- L11 (2026-11-25): T2 done on `feat/02-openapi`, rebased by the parent onto `feat/03-schema`. Writer observed RED for each of the three units, then GREEN. Six Lean theorems for C1 and C2 proven with no `sorry`, `axiom` or `native_decide`; the parent re-ran `lake build` and the grep. Adversarial verification by Gemini 4 Neon (high): no Rust/Lean drift in 48 vectors, OpenAPI document sound; 2 blockers and 2 advisories, all confirmed: a route with 26 or more parameters was accepted and then panicked in matchit (limit is 25 per route, `normalize_params`), and the guide overstated what the theorems prove. Corrected by the same writer (typed error `TooManyParams`, `PathTemplate::MAX_PARAMS`, Lean model updated, permanent property test that every accepted route builds and is reachable); recheck limited to the blockers returned "resolved" for both, plus one wording note fixed by the parent. Gates reported by the writer: fmt, clippy, doc, 158 tests; parent re-ran the route and parser tests. Known: commit abd7924 alone fails `cargo fmt --check` (blank line, fixed by the next commit). Decisions by the writer: literal segments limited to ASCII unreserved and sub-delimiter characters; `/openapi.json` reserved for every method. Follow-up: literal `.`/`..` segments are accepted but unreachable from real clients.
- L12 (2026-11-25): T1b done on `feat/01b-benchmarks`, rebased by the parent onto `feat/02-openapi`. Adversarial verification by Gemini 4 Neon (high): fairness setup confirmed (release builds, thread and worker counts, uvloop and httptools active, units, ratios); 2 blockers (harness could hang forever on a stalled server; `Server.stop()` could leak processes on a second interrupt) and 2 advisories (weak equality check; `CARGO_TARGET_DIR` ignored), all confirmed and corrected by the same writer; recheck limited to the blockers returned "resolved" for both. Parent re-ran the harness tests (18 pass) and ran the full benchmark three times on a quiet machine. Run-to-run variation is large: RastApi single-core 101k-110k req/s, all-cores 155k-255k; axum 100k-108k and 176k-258k; FastAPI 7.7k-8.2k and 22.8k-29.2k. RastApi and plain axum are indistinguishable within that noise; RastApi is about 13x FastAPI on one core and 7x to 10x on all cores for the plain JSON scenario. The published report is the third run. Follow-up: the harness measures each case once; it should repeat and report the median and spread before the 10% regression rule can be applied mechanically.
- L13 (2026-11-26, user): "avancemos", then "si hacelo" to starting the next wave on top of the five unmerged pull requests. CI is green on PRs #1 to #5.
- L14 (2026-11-26): plan `docs/superpowers/plans/2026-11-26-rastapi-wave-4-12.md`. T4 and T12 are delegated to two parallel writers (Opus 5.5), one worktree and branch each, both from `feat/04-path-params` at the plan commit. Trigger evidence: two independent units launched together, each several files and over 100 lines (S5), and the parent session is long. Both edit `app.rs`; the parent rebases T12 onto T4. Decision by the assistant: T7 leaves this wave and follows T6, because `JsonSchema` has no object variant yet and C3 has no consumer until the JSON body exists (the design's soft dependency "7 after 6"). Decisions for T4 recorded in the plan: every handler argument must implement `OperationInput`; undeclared template parameters are documented as strings; integer text is strict; out-of-range integers get a range error matching the published bounds; non-finite floats are rejected.
- L15 (2026-11-26): T4 done on `feat/04-path-params`. Writer observed RED for each step (unresolved imports for the new public types; for the Lean mirror, a deliberate break of error collection made `collect_complete` fail). Five Lean theorems for C6 proven without `sorry` or added axioms (`resolve_append`, `collect_sound`, `collect_complete`, `collect_loc_resolves`, `collect_path_loc_resolves`), each with a mirrored proptest. Five expectations in `tests/openapi.rs` changed: routes with template parameters now list them (plan Review Focus 1). Adversarial verification by Gemini 4 Neon (high): 3 blockers (invalid UTF-8 in one parameter dropped the other parameters' errors; the `input` of that error could be another segment's text; the schema published for floats had no bounds while the parser rejected overflowing numbers) and 4 advisories, all corrected in 07f4c84 by the same writer, each with a regression test seen failing first. Recheck limited to the blockers: all three resolved; it found one bug introduced by the correction (an escaped brace literal `{{ns}}` in a plain `axum` route was read as a parameter), fixed by the parent in 1730b4f with a test seen failing (500 instead of 422). Accepted limit, documented and pinned by a test: nesting the app under a prefix with parameters makes `Path` answer 500, as `axum`'s own `Path` does. Schema change outside the planned files: `JsonSchema::Number` gained `minimum`/`maximum`. Gates observed passing by the parent: fmt, clippy -D warnings, test (277), doc, `lake build`. Benchmark, one run on a quiet machine: `path-param` single-core RastApi 108,861 / axum 106,942 / FastAPI 7,518 req/s; all-cores 265,818 / 265,330 / 24,126. The first attempt was launched by the parent with the system Python instead of `uv run` and stopped without writing a report.
