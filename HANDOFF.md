# Handoff (2026-12-11)

Where work stopped before the VPS was wiped for a region move. Kept in git so
it survives the wipe. Start here, then `TODO.md`.

Working rule from the user (2026-12-11): `main` is where finished work lives.
Develop and test on a branch, then merge to `main` once it is tested. Docs and
handoffs go straight to `main`.

Handoff written 2026-12-11, before the VPS was wiped for a region move.

**Repo:** github.com/nahuel893/fastapi-rust (private), cloned at ~/projects/RastApi. Local folder name is still RastApi; the project was renamed fastapi-rust in step 15.

**State of v1:** done. v0.1.0 was released 2026-12-07 and PR #16 was merged; CI was green on main at 8d40c8e. The v1 history is in odd/tasks/rastapi-v1.md, which is closed.

**Current branch:** `chore/todo-after-v1` at 2e075b2, pushed, no PR opened. It holds a single commit that adds TODO.md, the user-requested checklist covering the 0.1.1 gaps, Depends and the post-v1 roadmap. It was branched rather than committed on main because main is the default branch. Next action: open a PR or merge it to main if the user agrees.

**Unpushed:** nothing. The local-only branches `feat/10-errors` and `feat/13-route-macros` are ancestors of main (merged through chore/v1-close), so nothing on them is lost. The working tree is clean.

**Verified on main, 2026-12-10/11:**
- fmt, clippy -D warnings and rustdoc -D warnings are clean; cargo test --workspace passes 903 of 903.
- `lake build` in proofs/ passes: 204 theorems for C1–C8.
- Conformance replay gives 448 of 599 identical, and classify.py explains every difference.

**In progress:** brainstorming for version 0.1.1 (closing the v1 gaps). The design was sent and is WAITING FOR USER APPROVAL; nothing has been written to docs/superpowers/specs yet. The design is section 1 of TODO.md:
- Gaps 1 and 2: on the serde failure path only, walk the parsed body against T::schema() to list every error, using Pydantic type names. If the walk finds nothing, fall back to serde's error.
- Gap 3: the 404 fallback tries the path with the trailing slash toggled and answers 307 there, keeping the query string, as Starlette does.
- New Lean critical algorithms: C9 (the walk reports an error iff the value fails the schema, and every error has a real location) and C10 (a redirect targets a real route and never chains).
- Target: the 48 conformance cases in those rows (19 + 23 + 6) move to identical.

**Next, after approval:** write the spec, then superpowers:writing-plans, then TDD; adversarial verification (Gemini Neon high, Opus 5.5 as fallback, spec S12); guide chapter 15; rerun conformance and benchmarks; update the README; release v0.1.1.

**Then v2 Depends:** the user picked "design v2: Depends" together with the gaps. The assistant proposed all five parts via `#[dependency]` on an async fn: OpenAPI params with merged 422s, sub-dependencies, a per-request cache, yield-style cleanup and overrides. The user answered "bien sigamos" without confirming that scope, so re-ask the scope and purpose before designing.

See "Outside git" below for the toolchains and data that lived outside git.

## Outside git

Not in git. Everything below is gone after the VPS wipe unless it was copied off.

**Toolchains**, all user-level. They were reinstalled 2026-12-10 after an earlier loss.
- Rust: rustup stable 1.100.1 in ~/.cargo and ~/.rustup. Run `. ~/.cargo/env` in non-login shells. MSRV is 1.85 (Cargo.toml).
- Lean: elan 4.5.0 in ~/.elan with toolchain leanprover/lean4:v4.36.0 (pinned in proofs/lean-toolchain). The PATH line was added to ~/.zprofile and ~/.profile. The first `lake build` takes about 3 minutes.
- rust-anything 5.2.0: `npm i -g --prefix ~/.npm-global rust-anything@5.2.0`. The global npm prefix /usr/local needs root.
- Not reinstalled yet; needed only to re-record FastAPI answers or benchmark against FastAPI: uv, FastAPI with uvloop and httptools (Python 3.14), and the `oha` load generator.
- `agy` (Gemini CLI, used for the adversarial verifier) is at ~/.local/bin/agy.

**Ignored data in the clone**, all lost on wipe:
- benchmarks/results/ (5.9 MB): raw JSON and logs of the last performance and reliability runs. docs/benchmarks.md and docs/reliability.md keep the summaries; `python benchmarks/run.py` regenerates the raw data.
- benchmarks/conformance/rust/.app-record/ and app-cases/replay-report.md: rust-anything working state. The recorded cases in app-cases/http/ ARE in git.
- proofs/.lake/ and target/: build caches.
- .atl/skill-registry.md: local tooling file, deliberately untracked.

**Memory stores**, also outside git:
- Assistant memory directory: ~/.claude/projects/-home-nh-projects-RastApi/memory/ (copied into this file)
- Engram DB: ~/.engram, project "rastapi", observation #32 on the post-v1 direction.

**Reproduce the conformance replay:** `cd benchmarks && cargo build --release --bin conformance && cd conformance && rust-anything app replay . --json --build "../target/release/conformance --port {port} --threads 1" > replay.json; python3 classify.py replay.json`. The replay exiting 1 is expected; classify.py exiting 0 means every difference is explained.
