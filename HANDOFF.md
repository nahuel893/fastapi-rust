# Handoff (2026-12-30)

Start here, then `TODO.md`.

Working rule from the user (2026-12-11): `main` is where finished work lives.
Develop and test on a branch, then merge to `main` once it is tested. Docs and
handoffs go straight to `main`.

**Repo:** github.com/nahuel893/fastapi-rust (public since 2026-12-25), cloned at ~/projects/RastApi. The local folder is still called RastApi; the project was renamed fastapi-rust in step 15.

**v1:** done, released as v0.1.0 on 2026-12-07.

**0.1.1:** done, merged in PR #17 and released as v0.1.1 on 2026-12-22. Spec: `docs/superpowers/specs/2026-12-22-v0.1.1-gaps-design.md`; explanation: `docs/guide/15-v1-gaps.md`.

**0.1.2:** released 2026-12-26 with the MIT or Apache-2.0 licence; no library code changed since 0.1.1. The page in `site/` is published at https://nahuel893.github.io/fastapi-rust/ by `.github/workflows/pages.yml` on every push to `main` that touches it.

**Verified for 0.1.1, 2026-12-22:**
- fmt, clippy -D warnings and rustdoc -D warnings are clean; 944 of 944 tests pass; `lake build` passes with 217 theorems (C1-C10).
- Conformance: 496 of 599 identical; classify.py explains every difference.
- Random requests against a real FastAPI (18000, only input both read alike): the only differences are the known 415.
- Reliability run on the final code, with a 15 s soak: 20000 hostile requests, no 5xx, hang or leak. The published reports were not regenerated: they come from another machine, and this VPS is too noisy for throughput.
- Adversarial verification by a Claude subagent, because `agy` is signed out on this VPS (`agy login`). It found a memory blow-up and several wrong errors, all fixed (the `/\` redirect guard has no test of its own); it did not run a second round after the fixes. Its lower findings are documented in the guide or in `TODO.md`.

**0.2.0, `Depends`:** done on 2026-12-26 on `feat/16-depends`, merged by pull request (#18) and released as v0.2.0 on 2026-12-29. All five parts (OpenAPI params with merged 422s, sub-dependencies, one run per request, cleanup, overrides), `State`, and `examples/database`. Spec: `docs/superpowers/specs/2026-12-26-v2-depends-design.md`; explanation: `docs/guide/16-dependencies.md`. The user's condition is parity with FastAPI; the exception they chose is that cleanup runs before the answer is sent.

**Verified for 0.2.0, 2026-12-26:**
- fmt, clippy and rustdoc clean; 1040 tests pass; the library checks on Rust 1.85; `lake build` passes with 242 theorems (C1-C12).
- Conformance: 496 of 599 identical, as before. Dependencies: 34 of 34 identical (`benchmarks/conformance/dependencies.py`).
- CPU time per request of the plain and validation routes, against 0.1.2, alternating builds: no loss beyond the noise of this VPS, which hides a few percent. The published benchmarks were not regenerated.
- Adversarial review by a fresh Claude subagent: a cleanup that failed with a `String` was answered `200`, valid overrides were refused at startup, and `RouteError` was not `non_exhaustive`. All fixed, with tests for the first two.

**0.2.1:** merged (#19) and released as v0.2.1 on 2026-12-29. A number beyond `f32` in a JSON body is a `422`; both crates pass `cargo package`. Verified: fmt, clippy and rustdoc clean, 1047 tests, Rust 1.85, conformance 496 of 599, `examples/database`.

**Crate name:** the packages are `fastapi-axum` and `fastapi-axum-macros` since 2026-12-29, because another project has `fastapi-rust` on crates.io. The library is still `fastapi_rust`, and the directories, the repository and the page keep their names. The tags up to v0.2.1 have the old package name. Publishing to crates.io needs the user's account and OK.

**0.3.0, routers, route options and enums:** done on 2026-12-30 on `feat/19-routers`, merged by pull request (#21) and released as v0.3.0 on 2026-12-30. Spec: `docs/superpowers/specs/2026-12-30-v0.3.0-routers-design.md`; explanation: `docs/guide/17-routers.md`. The doc comments of declared handlers are public since then, in `/openapi.json`.

**Verified for 0.3.0, 2026-12-30:**
- fmt, clippy and rustdoc clean; 1135 tests pass; Rust 1.85; `cargo package`; `examples/database`; `lake build` with 254 theorems (C1-C14).
- Conformance 496 of 599, as before. Dependencies 34 of 34 and routers 38 of 38 (`benchmarks/conformance/routers.py`).
- CPU per request against 0.2.1, alternating builds, three routes: no loss beyond the noise of this VPS, around 10%.
- Review by a fresh Claude subagent: options refused the fragments of a `macro_rules!`, and a doc line with an unusual space was lost. Both fixed with tests. What it found and was left is in `TODO.md`, section 4.

**Disk:** `target/debug` grows past 25 GB and fills this VPS, which shows as a linker "Bus error". `rm -rf target/debug/incremental` frees half of it.

**Next:** migrate Spoolman, a real FastAPI project, in a repository of its own, [spoolman-rs](https://github.com/nahuel893/spoolman-rs), public, cloned at `~/projects/spoolman-rs` (`TODO.md`, section 5). The vendors are done. What it needs orders the rest of section 3.

## Outside git

Not in git.

**Toolchains**, all user-level. They were reinstalled 2026-12-10 after an earlier loss.
- Rust: rustup stable 1.100.1 in ~/.cargo and ~/.rustup. Run `. ~/.cargo/env` in non-login shells. MSRV is 1.85 (Cargo.toml).
- Lean: elan 4.5.0 in ~/.elan with toolchain leanprover/lean4:v4.36.0 (pinned in proofs/lean-toolchain). The PATH line was added to ~/.zprofile and ~/.profile. The first `lake build` takes about 3 minutes.
- rust-anything 5.2.0: `npm i -g --prefix ~/.npm-global rust-anything@5.2.0`. The global npm prefix /usr/local needs root.
- uv and the FastAPI environment (`benchmarks/fastapi/.venv`, Python 3.14) were reinstalled 2026-12-22. `oha` is not installed permanently: `cargo install oha`.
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
