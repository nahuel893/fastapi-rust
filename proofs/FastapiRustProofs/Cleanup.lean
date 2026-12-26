/-!
# What the cleanups of a request do, and what it answers

A model of `Pending::finish` and `run` in `crates/fastapi-rust/src/cleanup.rs`:

| Rust                                             | Lean             |
|--------------------------------------------------|------------------|
| a cleanup: the error it gives for each outcome   | `Cleanup`        |
| `Outcome::Success`, `Outcome::Failure`           | `true`, `false`  |
| the loop of `run`, over the cleanups to run      | `run`            |
| the cleanups that ran and the outcome each got   | the list of `run` |
| `first`                                          | the `Option` of `run` |
| the cleanups in the order they were added        | `added`          |
| the answer: the handler's response, or an error  | `Answer`         |
| `Pending::finish`                                | `finish`         |

`κ` names a cleanup and `ρ` is a response. A panic is an error like any other,
a `500`. A request that is dropped runs the same loop from `false`, with no
answer.

Theorems:

- `runs_each_once_in_reverse`: every cleanup runs once, the last added first,
  whatever the others give.
- `answer_response_iff`: a success is answered as such exactly when every
  cleanup succeeded.
- `answer_first_error`: otherwise the answer is the error of the first one
  that failed.
- `raised_keeps_answer`: an error is answered as it was, whatever they give.
- `failure_after_error`: after one that failed, the others get a failure.

Each one has a property test of the same name in
`crates/fastapi-rust/tests/resolution.rs`.
-/

namespace FastapiRustProofs.Cleanup

/-- A cleanup: its name and the error it gives for each outcome. -/
structure Cleanup (κ ρ : Type) where
  name : κ
  error : Bool → Option ρ

/-- What the request is answered with. -/
inductive Answer (ρ : Type) where
  | response : Answer ρ
  | error : ρ → Answer ρ

variable {κ ρ : Type}

/-- Rust: the loop of `run`, with the first error so far. -/
def run (first : Option ρ) (outcome : Bool) :
    List (Cleanup κ ρ) → List (κ × Bool) × Option ρ
  | [] => ([], first)
  | c :: rest =>
    match c.error outcome with
    | none =>
      let (log, error) := run first outcome rest
      ((c.name, outcome) :: log, error)
    | some e =>
      let (log, error) := run (first.or (some e)) false rest
      ((c.name, outcome) :: log, error)

/-- Rust: `Pending::finish`. -/
def finish (raised : Bool) (added : List (Cleanup κ ρ)) : List (κ × Bool) × Answer ρ :=
  let (log, error) := run none (!raised) added.reverse
  match error, raised with
  | some e, false => (log, .error e)
  | _, _ => (log, .response)

theorem finish_log (raised : Bool) (added : List (Cleanup κ ρ)) :
    (finish raised added).1 = (run none (!raised) added.reverse).1 := by
  unfold finish
  rcases run none (!raised) added.reverse with ⟨log, error⟩
  cases error <;> cases raised <;> rfl

theorem run_names (first : Option ρ) (outcome : Bool) (cs : List (Cleanup κ ρ)) :
    (run first outcome cs).1.map Prod.fst = cs.map Cleanup.name := by
  induction cs generalizing first outcome with
  | nil => rfl
  | cons c rest ih =>
    cases h : c.error outcome with
    | none => simp [run, h, ih]
    | some e => simp [run, h, ih]

/-- Every cleanup runs once, the last added first. -/
theorem runs_each_once_in_reverse (raised : Bool) (added : List (Cleanup κ ρ)) :
    (finish raised added).1.map Prod.fst = (added.map Cleanup.name).reverse := by
  rw [finish_log, run_names, List.map_reverse]

theorem run_some (e : ρ) (outcome : Bool) (cs : List (Cleanup κ ρ)) :
    (run (some e) outcome cs).2 = some e := by
  induction cs generalizing outcome with
  | nil => rfl
  | cons c rest ih =>
    cases h : c.error outcome with
    | none => simp [run, h, ih]
    | some e' => simp [run, h, ih]

theorem run_none_iff (cs : List (Cleanup κ ρ)) :
    (run none true cs).2 = none ↔ ∀ c ∈ cs, c.error true = none := by
  induction cs with
  | nil => simp [run]
  | cons c rest ih =>
    cases h : c.error true with
    | none => simp [run, h, ih]
    | some e => simp [run, h, run_some]

/-- A success is answered as such exactly when every cleanup succeeded. -/
theorem answer_response_iff (added : List (Cleanup κ ρ)) :
    (finish false added).2 = .response ↔ ∀ c ∈ added, c.error true = none := by
  have h := run_none_iff added.reverse
  simp only [List.mem_reverse] at h
  rw [← h]
  unfold finish
  cases he : (run none true added.reverse).2 <;> simp [he]

theorem run_until (ok : List (Cleanup κ ρ)) (c : Cleanup κ ρ) (rest : List (Cleanup κ ρ)) (e : ρ)
    (hok : ∀ c ∈ ok, c.error true = none) (hc : c.error true = some e) :
    run none true (ok ++ c :: rest) =
      (ok.map (fun c => (c.name, true)) ++ (c.name, true) :: (run (some e) false rest).1,
        some e) := by
  induction ok with
  | nil => simp [run, hc, run_some]
  | cons o ok ih =>
    have ho : o.error true = none := hok o (by simp)
    have := ih (fun c hm => hok c (List.mem_cons_of_mem _ hm))
    simp [run, ho, this]

/-- Otherwise the answer is the error of the first one that failed: `later`
were added after it, and ran before. -/
theorem answer_first_error (earlier later : List (Cleanup κ ρ)) (c : Cleanup κ ρ) (e : ρ)
    (hok : ∀ c ∈ later, c.error true = none) (hc : c.error true = some e) :
    (finish false (earlier ++ c :: later)).2 = .error e := by
  have := run_until later.reverse c earlier.reverse e (by simpa using hok) hc
  unfold finish
  simp [this]

/-- An error is answered as it was. -/
theorem raised_keeps_answer (added : List (Cleanup κ ρ)) :
    (finish true added).2 = .response := by
  unfold finish
  cases (run none false added.reverse).2 <;> simp

theorem run_false (first : Option ρ) (cs : List (Cleanup κ ρ)) :
    ∀ entry ∈ (run first false cs).1, entry.2 = false := by
  induction cs generalizing first with
  | nil => simp [run]
  | cons c rest ih =>
    cases h : c.error false with
    | none => simpa [run, h] using ih first
    | some e => simpa [run, h] using ih (first.or (some e))

/-- After one that failed, the others get a failure. -/
theorem failure_after_error (earlier later : List (Cleanup κ ρ)) (c : Cleanup κ ρ) (e : ρ)
    (hok : ∀ c ∈ later, c.error true = none) (hc : c.error true = some e) :
    ∃ rest, (finish false (earlier ++ c :: later)).1 =
        later.reverse.map (fun c => (c.name, true)) ++ (c.name, true) :: rest ∧
      ∀ entry ∈ rest, entry.2 = false := by
  have := run_until later.reverse c earlier.reverse e (by simpa using hok) hc
  refine ⟨(run (some e) false earlier.reverse).1, ?_, run_false _ _⟩
  rw [finish_log]
  simp [this]

end FastapiRustProofs.Cleanup
