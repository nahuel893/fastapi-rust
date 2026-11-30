/-!
# One answer for the rejected arguments of a handler

A model of `Rejections` in `crates/fastapi-rust/src/collect.rs`, as
`Endpoint::call` in `crates/fastapi-rust/src/endpoint.rs` drives it:

| Rust                                              | Lean          |
|---------------------------------------------------|---------------|
| what reading one argument gives                   | `Outcome`     |
| an argument that was read                         | `Outcome.ok`  |
| a rejection that is a `422` carrying its          | `Outcome.invalid` |
| `ValidationError`                                 |               |
| any other rejection, as a response                | `Outcome.other` |
| `Rejections` (`None`, or `One` and `Many`)        | `Option (List ε)` |
| the `Continue` branch of `Rejections::reject`     | `keep`        |
| `Rejections::finish`, and the handler's call      | `finish`      |
| the loop of `Endpoint::call` over the arguments   | `collect`     |
| what the request is answered with                 | `Answer`      |

`ε` is an error detail and `ρ` a response. `Rejections::One` keeps the
response of a single rejected argument as its extractor built it and
`Rejections::Many` the joined errors; both hold the errors found so far, which
is all the model keeps. `Answer.run` is the handler's own response.

Not modelled: how a response is classified (`invalid` when it is a `422` that
carries its `ValidationError`, `other` otherwise; unit and property tests in
`collect.rs` cover it, a `422` without the error included), and that a
`ValidationError` is never empty (the theorems hold for empty lists too).

Theorems:

- `collect_first_other`: the first rejection that is not a validation error is
  the answer, whatever the arguments before it reported and whatever comes
  after it (those are not read).
- `collect_run_iff`: the handler runs exactly when every argument was read.
- `collect_joins`: without such a rejection, the answer holds the errors of
  every rejected argument, joined in argument order.
- `mem_errorsOf`: that list has every error of every rejected argument and
  nothing else.

`collect_first_other`, `collect_run_iff` and `collect_joins` have a property
test of the same name in `crates/fastapi-rust/src/collect.rs`.
-/

namespace FastapiRustProofs.Collect

/-- What reading one argument gives. -/
inductive Outcome (ε ρ : Type) where
  | ok : Outcome ε ρ
  | invalid : List ε → Outcome ε ρ
  | other : ρ → Outcome ε ρ

/-- What the request is answered with. -/
inductive Answer (ε ρ : Type) where
  | run : Answer ε ρ
  | invalid : List ε → Answer ε ρ
  | other : ρ → Answer ε ρ

variable {ε ρ : Type}

/-- Rust: `Rejections::finish`; `none` is the handler's call. -/
def finish : Option (List ε) → Answer ε ρ
  | none => .run
  | some errors => .invalid errors

/-- Rust: the `Continue` branch of `Rejections::reject`. -/
def keep (kept : Option (List ε)) (errors : List ε) : Option (List ε) :=
  match kept with
  | none => some errors
  | some earlier => some (earlier ++ errors)

/-- Rust: the loop of `Endpoint::call`, from the state `kept`. -/
def collect (kept : Option (List ε)) : List (Outcome ε ρ) → Answer ε ρ
  | [] => finish kept
  | .ok :: rest => collect kept rest
  | .invalid errors :: rest => collect (keep kept errors) rest
  | .other response :: _ => .other response

/-- The errors of the rejected arguments, in argument order. -/
def errorsOf : List (Outcome ε ρ) → List ε
  | [] => []
  | .ok :: rest => errorsOf rest
  | .invalid errors :: rest => errors ++ errorsOf rest
  | .other _ :: rest => errorsOf rest

/-- The first rejection that is not a validation error is the answer. -/
theorem collect_first_other (kept : Option (List ε)) (pre post : List (Outcome ε ρ)) (r : ρ)
    (h : ∀ r', Outcome.other r' ∉ pre) :
    collect kept (pre ++ Outcome.other r :: post) = Answer.other r := by
  induction pre generalizing kept with
  | nil => simp [collect]
  | cons o pre ih =>
    have h' : ∀ r', Outcome.other r' ∉ pre := fun r' hm => h r' (List.mem_cons_of_mem _ hm)
    cases o with
    | ok => simpa [collect] using ih kept h'
    | invalid errors => simpa [collect] using ih (keep kept errors) h'
    | other r0 => exact absurd (by simp) (h r0)

/-- Arguments that are all read leave the state as it was. -/
theorem collect_all_ok (kept : Option (List ε)) (os : List (Outcome ε ρ))
    (h : ∀ o ∈ os, o = Outcome.ok) : collect kept os = finish kept := by
  induction os with
  | nil => simp [collect]
  | cons o rest ih =>
    have ho : o = Outcome.ok := h o (by simp)
    subst ho
    simpa [collect] using ih (fun o hm => h o (List.mem_cons_of_mem _ hm))

/-- Once an error is kept, the answer is the errors kept, then those of the
arguments still to read. -/
theorem collect_kept (earlier : List ε) (os : List (Outcome ε ρ))
    (h : ∀ r, Outcome.other r ∉ os) :
    collect (some earlier) os = Answer.invalid (earlier ++ errorsOf os) := by
  induction os generalizing earlier with
  | nil => simp [collect, finish, errorsOf]
  | cons o rest ih =>
    have h' : ∀ r, Outcome.other r ∉ rest := fun r hm => h r (List.mem_cons_of_mem _ hm)
    cases o with
    | ok => simpa [collect, errorsOf] using ih earlier h'
    | invalid errors =>
      simpa [collect, keep, errorsOf, List.append_assoc] using ih (earlier ++ errors) h'
    | other r => exact absurd (by simp) (h r)

/-- Once an error is kept, the handler does not run. -/
theorem collect_some_ne_run (earlier : List ε) (os : List (Outcome ε ρ)) :
    collect (some earlier) os ≠ Answer.run := by
  induction os generalizing earlier with
  | nil => simp [collect, finish]
  | cons o rest ih =>
    cases o with
    | ok => simpa [collect] using ih earlier
    | invalid errors => simpa [collect, keep] using ih (earlier ++ errors)
    | other r => simp [collect]

/-- The handler runs exactly when every argument was read. -/
theorem collect_run_iff (os : List (Outcome ε ρ)) :
    collect none os = Answer.run ↔ ∀ o ∈ os, o = Outcome.ok := by
  constructor
  · intro h
    induction os with
    | nil => intro o hm; cases hm
    | cons o rest ih =>
      cases o with
      | ok =>
        have hrest : collect none rest = Answer.run := by simpa [collect] using h
        intro o hm
        cases hm with
        | head => rfl
        | tail _ hm => exact ih hrest o hm
      | invalid errors =>
        have hkept : collect (some errors) rest = Answer.run := by
          simpa [collect, keep] using h
        exact absurd hkept (collect_some_ne_run errors rest)
      | other r => simp [collect] at h
  · intro h
    simpa [finish] using collect_all_ok none os h

/-- Without another rejection, the answer joins the errors of every rejected
argument, in argument order. -/
theorem collect_joins (os : List (Outcome ε ρ)) (h : ∀ r, Outcome.other r ∉ os)
    (hi : ∃ errors, Outcome.invalid errors ∈ os) :
    collect none os = Answer.invalid (errorsOf os) := by
  induction os with
  | nil =>
    obtain ⟨errors, hm⟩ := hi
    cases hm
  | cons o rest ih =>
    have h' : ∀ r, Outcome.other r ∉ rest := fun r hm => h r (List.mem_cons_of_mem _ hm)
    cases o with
    | ok =>
      have hi' : ∃ errors, Outcome.invalid errors ∈ rest := by
        obtain ⟨errors, hm⟩ := hi
        cases hm with
        | tail _ hm => exact ⟨errors, hm⟩
      simpa [collect, errorsOf] using ih h' hi'
    | invalid errors => simpa [collect, keep, errorsOf] using collect_kept errors rest h'
    | other r => exact absurd (by simp) (h r)

/-- The joined list has every error of every rejected argument, and nothing
else. -/
theorem mem_errorsOf (e : ε) (os : List (Outcome ε ρ)) :
    e ∈ errorsOf os ↔ ∃ errors, Outcome.invalid errors ∈ os ∧ e ∈ errors := by
  induction os with
  | nil => simp [errorsOf]
  | cons o rest ih =>
    cases o with
    | ok => simp [errorsOf, ih]
    | invalid errors =>
      constructor
      · intro h
        simp only [errorsOf, List.mem_append] at h
        cases h with
        | inl h => exact ⟨errors, by simp, h⟩
        | inr h =>
          obtain ⟨es, hm, he⟩ := ih.mp h
          exact ⟨es, List.mem_cons_of_mem _ hm, he⟩
      · intro h
        obtain ⟨es, hm, he⟩ := h
        simp only [errorsOf, List.mem_append]
        cases hm with
        | head => exact Or.inl he
        | tail _ hm => exact Or.inr (ih.mpr ⟨es, hm, he⟩)
    | other r => simp [errorsOf, ih]

end FastapiRustProofs.Collect
