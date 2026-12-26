/-!
# How the dependencies of a request are resolved

A model of `DependencyFn::call` and `Depends` in
`crates/fastapi-rust/src/dependency.rs`, with the values kept by
`RequestContext` in `context.rs`:

| Rust                                                | Lean            |
|-----------------------------------------------------|-----------------|
| an argument, in the order the two passes read them  | `Arg`           |
| an argument that is not a dependency                | `value`, `invalid`, `other` |
| `Depends<D>`, with the arguments of `D` and the     | `dep`           |
| error its function returns, if any                  |                 |
| the dependencies that ran, in order                 | `ran`           |
| going on after an argument, with its errors         | `Read.go`       |
| the answer that ends the request                    | `Read.stop`     |
| `Depends::from_request_parts`                       | `read`          |
| the loop over the arguments of a function           | `readAll`       |

A dependency is a number, `ε` an error detail and `ρ` a response. A handler is
the list of its arguments. The model keeps which dependencies ran, not their
values: one that ran and did not end the request is one whose value is kept.

`Acyclic` and `Consistent` are what the program guarantees. A dependency that
needs itself does not compile, or is refused by `into_router` when an override
makes it; and a dependency has the same arguments wherever it is asked for,
which `args` gives. That it also reads the same values from the request is part
of `Consistent`: extractors do not change what the next one reads.

Theorems:

- `runs_nodup`: no dependency runs twice in a request.
- `runs_after_dependencies`: when a dependency runs, the ones it asks for ran
  before.
- `errors_in_reading_order`: when nothing ends the request, the errors are
  those of every argument, dependencies opened, in the order they are read.
  Keeping values never hides an error or adds one.
- `stop_ignores_rest`: what comes after the argument that ends the request
  changes nothing.

Each one has a property test of the same name in
`crates/fastapi-rust/tests/resolution.rs`.
-/

namespace FastapiRustProofs.Dependencies

mutual
/-- An argument of a handler or of a dependency. -/
inductive Arg (ε ρ : Type) where
  | value : Arg ε ρ
  | invalid : List ε → Arg ε ρ
  | other : ρ → Arg ε ρ
  | dep : Nat → Args ε ρ → Option ρ → Arg ε ρ

/-- A list of arguments, in the order they are read. -/
inductive Args (ε ρ : Type) where
  | nil : Args ε ρ
  | cons : Arg ε ρ → Args ε ρ → Args ε ρ
end

/-- What reading arguments gives: the dependencies that ran so far, and the
errors, or the answer that ends the request. -/
inductive Read (ε ρ : Type) where
  | go : List Nat → List ε → Read ε ρ
  | stop : List Nat → ρ → Read ε ρ

variable {ε ρ : Type}

/-- The dependencies that ran. -/
def Read.ran : Read ε ρ → List Nat
  | .go ran _ => ran
  | .stop ran _ => ran

/-- Rust: a dependency once its arguments were read. -/
def call (id : Nat) (returned : Option ρ) : Read ε ρ → Read ε ρ
  | .stop ran r => .stop ran r
  | .go ran (e :: es) => .go ran (e :: es)
  | .go ran [] =>
    match returned with
    | none => .go (ran ++ [id]) []
    | some r => .stop (ran ++ [id]) r

/-- The errors of an argument, before those of the next ones. -/
def Read.prepend (errors : List ε) : Read ε ρ → Read ε ρ
  | .go ran es => .go ran (errors ++ es)
  | .stop ran r => .stop ran r

mutual
/-- Rust: `Depends::from_request_parts`, and the other extractors. -/
def read (ran : List Nat) : Arg ε ρ → Read ε ρ
  | .value => .go ran []
  | .invalid errors => .go ran errors
  | .other r => .stop ran r
  | .dep id args returned =>
    if id ∈ ran then .go ran [] else call id returned (readAll ran args)

/-- Rust: the loop over the arguments. -/
def readAll (ran : List Nat) : Args ε ρ → Read ε ρ
  | .nil => .go ran []
  | .cons a rest =>
    match read ran a with
    | .stop ran' r => .stop ran' r
    | .go ran' errors => (readAll ran' rest).prepend errors
end

mutual
/-- Every dependency of an argument, itself included. -/
def ids : Arg ε ρ → List Nat
  | .dep id args _ => id :: idsAll args
  | _ => []

def idsAll : Args ε ρ → List Nat
  | .nil => []
  | .cons a rest => ids a ++ idsAll rest
end

mutual
/-- No dependency needs itself. -/
def Acyclic : Arg ε ρ → Prop
  | .dep id args _ => id ∉ idsAll args ∧ AcyclicAll args
  | _ => True

def AcyclicAll : Args ε ρ → Prop
  | .nil => True
  | .cons a rest => Acyclic a ∧ AcyclicAll rest
end

mutual
/-- Every dependency has the arguments `args` says. -/
def Consistent (args : Nat → Args ε ρ) : Arg ε ρ → Prop
  | .dep id own _ => own = args id ∧ ConsistentAll args own
  | _ => True

def ConsistentAll (args : Nat → Args ε ρ) : Args ε ρ → Prop
  | .nil => True
  | .cons a rest => Consistent args a ∧ ConsistentAll args rest
end

/-- The dependencies a list of arguments asks for directly. -/
def direct : Args ε ρ → List Nat
  | .nil => []
  | .cons (.dep id _ _) rest => id :: direct rest
  | .cons _ rest => direct rest

mutual
/-- The errors of an argument, a dependency opened. -/
def errorsOf : Arg ε ρ → List ε
  | .invalid errors => errors
  | .dep _ args _ => errorsAll args
  | _ => []

def errorsAll : Args ε ρ → List ε
  | .nil => []
  | .cons a rest => errorsOf a ++ errorsAll rest
end

@[simp] theorem ran_prepend (errors : List ε) (r : Read ε ρ) :
    (r.prepend errors).ran = r.ran := by
  cases r <;> rfl

/-- A call adds its dependency at the end, or nothing. -/
theorem ran_call (id : Nat) (returned : Option ρ) (r : Read ε ρ) :
    (call id returned r).ran = r.ran ∨
      ((call id returned r).ran = r.ran ++ [id] ∧ ∃ ran, r = .go ran []) := by
  cases r with
  | stop ran r => exact Or.inl rfl
  | go ran es =>
    cases es with
    | cons e es => exact Or.inl rfl
    | nil => cases returned <;> exact Or.inr ⟨rfl, ran, rfl⟩

mutual
/-- What ran stays, and only dependencies of the argument are added. -/
theorem read_ran (ran : List Nat) (a : Arg ε ρ) :
    ∃ new, (read ran a).ran = ran ++ new ∧ ∀ id ∈ new, id ∈ ids a := by
  cases a with
  | value => exact ⟨[], by simp [read, Read.ran], by simp⟩
  | invalid errors => exact ⟨[], by simp [read, Read.ran], by simp⟩
  | other r => exact ⟨[], by simp [read, Read.ran], by simp⟩
  | dep id args returned =>
    by_cases h : id ∈ ran
    · exact ⟨[], by simp [read, h, Read.ran], by simp⟩
    · obtain ⟨new, hnew, hids⟩ := readAll_ran ran args
      cases ran_call id returned (readAll ran args) with
      | inl hc =>
        refine ⟨new, by simp [read, h, hc, hnew], fun i hi => ?_⟩
        simp [ids, hids i hi]
      | inr hc =>
        refine ⟨new ++ [id], by simp [read, h, hc.1, hnew], fun i hi => ?_⟩
        simp only [List.mem_append, List.mem_singleton] at hi
        cases hi with
        | inl hi => simp [ids, hids i hi]
        | inr hi => simp [ids, hi]

theorem readAll_ran (ran : List Nat) (as : Args ε ρ) :
    ∃ new, (readAll ran as).ran = ran ++ new ∧ ∀ id ∈ new, id ∈ idsAll as := by
  cases as with
  | nil => exact ⟨[], by simp [readAll, Read.ran], by simp⟩
  | cons a rest =>
    obtain ⟨new, hnew, hids⟩ := read_ran ran a
    cases hr : read ran a with
    | stop ran' r =>
      rw [hr] at hnew
      exact ⟨new, by simpa [readAll, hr, Read.ran] using hnew,
        fun i hi => by simp [idsAll, hids i hi]⟩
    | go ran' errors =>
      rw [hr] at hnew
      obtain ⟨more, hmore, hids'⟩ := readAll_ran ran' rest
      have hran : ran' = ran ++ new := by simpa [Read.ran] using hnew
      refine ⟨new ++ more, ?_, fun i hi => ?_⟩
      · rw [← List.append_assoc, ← hran, ← hmore]
        simp [readAll, hr]
      simp only [List.mem_append] at hi
      cases hi with
      | inl hi => simp [idsAll, hids i hi]
      | inr hi => simp [idsAll, hids' i hi]
end

theorem nodup_append_singleton {l : List Nat} {id : Nat} (hl : l.Nodup) (h : id ∉ l) :
    (l ++ [id]).Nodup := by
  rw [List.nodup_append]
  refine ⟨hl, by simp, ?_⟩
  intro a ha b hb hab
  simp only [List.mem_singleton] at hb
  exact h (hb ▸ hab ▸ ha)

mutual
theorem read_nodup (ran : List Nat) (a : Arg ε ρ) (ha : Acyclic a) (hn : ran.Nodup) :
    (read ran a).ran.Nodup := by
  cases a with
  | value => simpa [read, Read.ran] using hn
  | invalid errors => simpa [read, Read.ran] using hn
  | other r => simpa [read, Read.ran] using hn
  | dep id args returned =>
    by_cases h : id ∈ ran
    · simpa [read, h, Read.ran] using hn
    · simp only [Acyclic] at ha
      have hall := runs_nodup ran args ha.2 hn
      cases ran_call id returned (readAll ran args) with
      | inl hc => simpa [read, h, hc] using hall
      | inr hc =>
        obtain ⟨new, hnew, hids⟩ := readAll_ran ran args
        have hid : id ∉ (readAll ran args).ran := by
          rw [hnew]
          simp only [List.mem_append]
          intro hi
          cases hi with
          | inl hi => exact h hi
          | inr hi => exact ha.1 (hids id hi)
        simpa [read, h, hc.1] using nodup_append_singleton hall hid

/-- No dependency runs twice in a request. -/
theorem runs_nodup (ran : List Nat) (as : Args ε ρ) (ha : AcyclicAll as) (hn : ran.Nodup) :
    (readAll ran as).ran.Nodup := by
  cases as with
  | nil => simpa [readAll, Read.ran] using hn
  | cons a rest =>
    simp only [AcyclicAll] at ha
    have hone := read_nodup ran a ha.1 hn
    cases hr : read ran a with
    | stop ran' r => simpa [readAll, hr, Read.ran] using hone
    | go ran' errors =>
      rw [hr] at hone
      simpa [readAll, hr] using runs_nodup ran' rest ha.2 hone
end

/-- Reading an argument that asks for a dependency, with no error, leaves that
dependency among those that ran. -/
theorem read_dep_ran {ran ran' : List Nat} {id : Nat} {args : Args ε ρ} {returned : Option ρ}
    (h : read ran (.dep id args returned) = .go ran' []) : id ∈ ran' := by
  by_cases hid : id ∈ ran
  · simp only [read, hid, ite_true, Read.go.injEq, and_true] at h
    exact h ▸ hid
  · simp only [read, hid, ite_false] at h
    cases hr : readAll ran args with
    | stop r1 r => simp [hr, call] at h
    | go r1 es =>
      cases es with
      | cons e es => simp [hr, call] at h
      | nil =>
        cases returned with
        | some r => simp [hr, call] at h
        | none =>
          simp only [hr, call, Read.go.injEq, and_true] at h
          simp [← h]

/-- With no error, everything the arguments ask for directly ran. -/
theorem direct_ran (as : Args ε ρ) (ran ran' : List Nat) (h : readAll ran as = .go ran' []) :
    ∀ id ∈ direct as, id ∈ ran' := by
  match as with
  | .nil => simp [direct]
  | .cons a rest =>
    cases hr : read ran a with
    | stop r1 r => simp [readAll, hr] at h
    | go r1 es =>
      cases hs : readAll r1 rest with
      | stop r2 r => simp [readAll, hr, hs, Read.prepend] at h
      | go r2 es2 =>
        simp only [readAll, hr, hs, Read.prepend, Read.go.injEq, List.append_eq_nil_iff] at h
        obtain ⟨h2, hes, hes2⟩ := h
        subst h2 hes hes2
        have hrest := direct_ran rest r1 _ hs
        cases a with
        | value => simpa [direct] using hrest
        | invalid errors => simpa [direct] using hrest
        | other r => simpa [direct] using hrest
        | dep id args returned =>
          intro i hi
          simp only [direct, List.mem_cons] at hi
          cases hi with
          | inr hi => exact hrest i hi
          | inl hi =>
            have hid := read_dep_ran hr
            obtain ⟨more, hmore, _⟩ := readAll_ran r1 rest
            rw [hs] at hmore
            simp only [Read.ran] at hmore
            rw [hmore, hi]
            simp [hid]

/-- Each dependency in `ran` comes after the ones it asks for. -/
def After (args : Nat → Args ε ρ) (ran : List Nat) : Prop :=
  ∀ before id after, ran = before ++ id :: after → ∀ d ∈ direct (args id), d ∈ before

theorem after_append {args : Nat → Args ε ρ} {ran : List Nat} {id : Nat} (h : After args ran)
    (hid : ∀ d ∈ direct (args id), d ∈ ran) : After args (ran ++ [id]) := by
  intro before i after heq d hd
  rcases List.eq_nil_or_concat after with hnil | ⟨init, last, hlast⟩
  · subst hnil
    obtain ⟨hb, hi⟩ := List.append_inj' heq rfl
    simp only [List.cons.injEq, and_true] at hi
    subst hb hi
    exact hid d hd
  · subst hlast
    have heq' : ran ++ [id] = (before ++ i :: init) ++ [last] := by simpa using heq
    obtain ⟨hr, _⟩ := List.append_inj' heq' rfl
    exact h before i init hr d hd

mutual
theorem read_after (args : Nat → Args ε ρ) (ran : List Nat) (a : Arg ε ρ)
    (hc : Consistent args a) (h : After args ran) : After args (read ran a).ran := by
  cases a with
  | value => simpa [read, Read.ran] using h
  | invalid errors => simpa [read, Read.ran] using h
  | other r => simpa [read, Read.ran] using h
  | dep id own returned =>
    by_cases hid : id ∈ ran
    · simpa [read, hid, Read.ran] using h
    · simp only [Consistent] at hc
      have hall := runs_after_dependencies args ran own hc.2 h
      cases ran_call id returned (readAll ran own) with
      | inl hr => simpa [read, hid, hr] using hall
      | inr hr =>
        obtain ⟨hr, ran', hgo⟩ := hr
        have hd := direct_ran own ran ran' hgo
        have hran : (readAll ran own).ran = ran' := by simp [hgo, Read.ran]
        have := after_append (id := id) (hran ▸ hall) (hc.1 ▸ hd)
        simpa [read, hid, hr, hran] using this

/-- When a dependency runs, the ones it asks for ran before. -/
theorem runs_after_dependencies (args : Nat → Args ε ρ) (ran : List Nat) (as : Args ε ρ)
    (hc : ConsistentAll args as) (h : After args ran) : After args (readAll ran as).ran := by
  cases as with
  | nil => simpa [readAll, Read.ran] using h
  | cons a rest =>
    simp only [ConsistentAll] at hc
    have hone := read_after args ran a hc.1 h
    cases hr : read ran a with
    | stop ran' r => simpa [readAll, hr, Read.ran] using hone
    | go ran' errors =>
      rw [hr] at hone
      simpa [readAll, hr] using runs_after_dependencies args ran' rest hc.2 hone
end

/-- The dependencies that ran had no error in their arguments. -/
def Clean (args : Nat → Args ε ρ) (ran : List Nat) : Prop :=
  ∀ id ∈ ran, errorsAll (args id) = []

mutual
theorem read_errors (args : Nat → Args ε ρ) (ran ran' : List Nat) (errors : List ε) (a : Arg ε ρ)
    (hc : Consistent args a) (hclean : Clean args ran) (h : read ran a = .go ran' errors) :
    errors = errorsOf a ∧ Clean args ran' := by
  cases a with
  | value =>
    simp only [read, Read.go.injEq] at h
    exact ⟨by simp [errorsOf, ← h.2], h.1 ▸ hclean⟩
  | invalid es =>
    simp only [read, Read.go.injEq] at h
    exact ⟨by simp [errorsOf, ← h.2], h.1 ▸ hclean⟩
  | other r => simp [read] at h
  | dep id own returned =>
    simp only [Consistent] at hc
    by_cases hid : id ∈ ran
    · simp only [read, hid, ite_true, Read.go.injEq] at h
      refine ⟨?_, h.1 ▸ hclean⟩
      rw [← h.2, errorsOf, hc.1]
      exact (hclean id hid).symm
    · simp only [read, hid, ite_false] at h
      cases hr : readAll ran own with
      | stop r1 r => simp [hr, call] at h
      | go r1 es =>
        obtain ⟨hes, hclean'⟩ := errors_in_reading_order args ran r1 es own hc.2 hclean hr
        cases es with
        | cons e es =>
          simp only [hr, call, Read.go.injEq] at h
          exact ⟨by simp [errorsOf, ← h.2, hes], h.1 ▸ hclean'⟩
        | nil =>
          cases returned with
          | some r => simp [hr, call] at h
          | none =>
            simp only [hr, call, Read.go.injEq] at h
            refine ⟨by simp [errorsOf, ← h.2, ← hes], ?_⟩
            intro i hi
            rw [← h.1] at hi
            simp only [List.mem_append, List.mem_singleton] at hi
            cases hi with
            | inl hi => exact hclean' i hi
            | inr hi => rw [hi, ← hc.1, ← hes]

/-- When nothing ends the request, the errors are those of every argument,
dependencies opened, in the order they are read. A request starts with nothing
in `ran`, which is `Clean`. -/
theorem errors_in_reading_order (args : Nat → Args ε ρ) (ran ran' : List Nat) (errors : List ε)
    (as : Args ε ρ) (hc : ConsistentAll args as) (hclean : Clean args ran)
    (h : readAll ran as = .go ran' errors) : errors = errorsAll as ∧ Clean args ran' := by
  cases as with
  | nil =>
    simp only [readAll, Read.go.injEq] at h
    exact ⟨by simp [errorsAll, ← h.2], h.1 ▸ hclean⟩
  | cons a rest =>
    simp only [ConsistentAll] at hc
    cases hr : read ran a with
    | stop r1 r => simp [readAll, hr] at h
    | go r1 es =>
      obtain ⟨hes, hclean1⟩ := read_errors args ran r1 es a hc.1 hclean hr
      cases hs : readAll r1 rest with
      | stop r2 r => simp [readAll, hr, hs, Read.prepend] at h
      | go r2 es2 =>
        obtain ⟨hes2, hclean2⟩ := errors_in_reading_order args r1 r2 es2 rest hc.2 hclean1 hs
        simp only [readAll, hr, hs, Read.prepend, Read.go.injEq] at h
        exact ⟨by simp [errorsAll, ← h.2, hes, hes2], h.1 ▸ hclean2⟩
end

/-- One list of arguments after another. -/
def Args.append : Args ε ρ → Args ε ρ → Args ε ρ
  | .nil, bs => bs
  | .cons a as, bs => .cons a (as.append bs)

/-- What comes after the argument that ends the request changes nothing. -/
theorem stop_ignores_rest (as bs : Args ε ρ) (ran ran' : List Nat) (r : ρ)
    (h : readAll ran as = .stop ran' r) : readAll ran (as.append bs) = .stop ran' r := by
  match as with
  | .nil => simp [readAll] at h
  | .cons a rest =>
    cases hr : read ran a with
    | stop r1 r' => simpa [readAll, Args.append, hr] using h
    | go r1 es =>
      cases hs : readAll r1 rest with
      | go r2 es2 => simp [readAll, hr, hs, Read.prepend] at h
      | stop r2 r' =>
        have := stop_ignores_rest rest bs r1 r2 r' hs
        simp only [readAll, hr, hs, Read.prepend] at h
        simpa [readAll, Args.append, hr, this, Read.prepend] using h

end FastapiRustProofs.Dependencies
