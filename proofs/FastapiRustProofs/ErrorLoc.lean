/-!
# Error locations (critical algorithm C6)

A model of the error locations of `crates/fastapi-rust/src/validation.rs` and of
the error collection of `crates/fastapi-rust/src/path.rs`:

| Rust                                         | Lean        |
|----------------------------------------------|-------------|
| `serde_json::Value`                          | `Value`     |
| `LocSegment`                                 | `Seg`       |
| `Loc`                                        | `Loc`       |
| one step of the loop in `Loc::resolve`       | `step`      |
| `Loc::resolve`                               | `resolve`   |
| `PathParams::from_params` for tuples, which  | `collect`   |
| reads every position and keeps the failures  |             |
| `Loc::real_prefix`                           | `realPrefix` |
| `Loc::locate`                                | `locate`    |

JSON scalars (strings, numbers, booleans) are all `scalar`: resolution never
looks inside one. An object is an association list; `serde_json::Map` never
holds a key twice, and `lookup` returns the first match, which is the same
thing for such lists.

In `collect`, `ok name input` says whether the parameter `name` accepts the
text `input`: in Rust, whether the `FromParam` type at that position parses
it. A segment that is not valid UTF-8 once decoded (`PathSegment::NotUnicode`)
is a pair whose `ok` is false, reported with its raw segment as `input`. Path parameter names are unique because `PathTemplate` rejects
duplicates (`DuplicateParamName`, proven in `PathTemplate.lean`).

Theorems: `resolve_append`, `collect_sound`, `collect_complete`,
`collect_loc_resolves`, `collect_path_loc_resolves`, and, from step 8,
`realPrefix_resolves`, `realPrefix_of_resolves` and `realPrefix_stuck` (Rust:
`Loc::real_prefix`), `locate_of_resolves` and `locate_spec` (Rust:
`Loc::locate`, the location `Json::from_body` reports an error at).
`resolve_append` has a property test of the same name in
`crates/fastapi-rust/tests/validation.rs`; the four `collect_` theorems have
property tests of the same names in `crates/fastapi-rust/tests/path.rs`, which
go through HTTP, with segments that are and are not valid UTF-8; the
`realPrefix_` and `locate_` theorems have property tests `real_prefix_resolves`,
`real_prefix_of_resolves`, `real_prefix_stuck`, `locate_of_resolves` and
`locate_spec` in `crates/fastapi-rust/src/validation.rs`.
-/

namespace FastapiRustProofs.ErrorLoc

/-- Rust: `serde_json::Value`, with every scalar folded into one case. -/
inductive Value where
  | null
  | scalar (text : String)
  | array (items : List Value)
  | object (fields : List (String × Value))

/-- Rust: `LocSegment`. -/
inductive Seg where
  | key (name : String)
  | index (position : Nat)
  deriving DecidableEq

/-- Rust: `Loc`, from the outermost step to the innermost. -/
abbrev Loc := List Seg

/-- The value of the first field named `name`. -/
def lookup (name : String) : List (String × Value) → Option Value
  | [] => none
  | (key, value) :: rest => if key = name then some value else lookup name rest

/-- Rust: one iteration of the loop in `Loc::resolve`. A key only applies to
an object and an index only to an array. -/
def step : Value → Seg → Option Value
  | .object fields, .key name => lookup name fields
  | .array items, .index position => items[position]?
  | _, _ => none

/-- Rust: `Loc::resolve`. -/
def resolve (v : Value) : Loc → Option Value
  | [] => some v
  | s :: rest => (step v s).bind (fun w => resolve w rest)

/-- Rust: the error collection of `PathParams::from_params`: every
`(name, input)` pair that `ok` refuses, in the order of `pairs`. -/
def collect (pairs : List (String × String)) (ok : String → String → Bool) :
    List (String × String) :=
  match pairs with
  | [] => []
  | (name, input) :: rest =>
    if ok name input then collect rest ok else (name, input) :: collect rest ok

/-- The object the request's path parameters form: `{name: input, ...}`. -/
def paramsObject (pairs : List (String × String)) : Value :=
  .object (pairs.map (fun p => (p.1, .scalar p.2)))

/-! ## Lemmas -/

theorem lookup_of_mem {pairs : List (String × String)} {name input : String}
    (hnodup : (pairs.map Prod.fst).Nodup) (hmem : (name, input) ∈ pairs) :
    lookup name (pairs.map (fun p => (p.1, Value.scalar p.2))) = some (.scalar input) := by
  induction pairs with
  | nil => simp at hmem
  | cons head rest ih =>
    obtain ⟨key, text⟩ := head
    simp only [List.map_cons, List.nodup_cons] at hnodup
    simp only [List.map_cons, lookup]
    rcases List.mem_cons.mp hmem with heq | hrest
    · simp only [Prod.mk.injEq] at heq
      obtain ⟨rfl, rfl⟩ := heq
      simp
    · have hne : key ≠ name := by
        intro hkey
        subst hkey
        exact hnodup.1 (List.mem_map.mpr ⟨(key, input), hrest, rfl⟩)
      simp only [hne, ite_false]
      exact ih hnodup.2 hrest

/-! ## Theorems -/

/-- Resolving the concatenation of two locations is resolving the first one,
then the second one inside the result. -/
theorem resolve_append (v : Value) (a b : Loc) :
    resolve v (a ++ b) = (resolve v a).bind (fun w => resolve w b) := by
  induction a generalizing v with
  | nil => rfl
  | cons s rest ih =>
    simp only [List.cons_append, resolve]
    cases step v s with
    | none => rfl
    | some w => exact ih w

/-- Every reported pair is a parameter of the request, and it fails. -/
theorem collect_sound (pairs : List (String × String)) (ok : String → String → Bool) :
    ∀ p ∈ collect pairs ok, p ∈ pairs ∧ ok p.1 p.2 = false := by
  induction pairs with
  | nil => simp [collect]
  | cons head rest ih =>
    obtain ⟨name, input⟩ := head
    intro p hp
    by_cases hok : ok name input = true
    · simp only [collect, hok, ite_true] at hp
      have := ih p hp
      exact ⟨List.mem_cons_of_mem _ this.1, this.2⟩
    · simp only [collect, hok, ite_false, Bool.false_eq_true] at hp
      rcases List.mem_cons.mp hp with rfl | hrest
      · exact ⟨List.mem_cons_self, by simpa using hok⟩
      · have := ih p hrest
        exact ⟨List.mem_cons_of_mem _ this.1, this.2⟩

/-- Every failing parameter is reported, and the report keeps the order of
the request: it is exactly the filter of the failures. -/
theorem collect_complete (pairs : List (String × String)) (ok : String → String → Bool) :
    collect pairs ok = pairs.filter (fun p => !ok p.1 p.2) ∧
      ∀ p ∈ pairs, ok p.1 p.2 = false → p ∈ collect pairs ok := by
  have hfilter : collect pairs ok = pairs.filter (fun p => !ok p.1 p.2) := by
    induction pairs with
    | nil => rfl
    | cons head rest ih =>
      obtain ⟨name, input⟩ := head
      by_cases hok : ok name input = true
      · simp [collect, hok, ih]
      · simp [collect, hok, ih]
  refine ⟨hfilter, ?_⟩
  intro p hp hfail
  rw [hfilter]
  exact List.mem_filter.mpr ⟨hp, by simp [hfail]⟩

/-- With unique names, the location `[name]` of every reported pair resolves,
in the object the parameters form, to exactly the reported input. -/
theorem collect_loc_resolves (pairs : List (String × String)) (ok : String → String → Bool)
    (hnodup : (pairs.map Prod.fst).Nodup) :
    ∀ p ∈ collect pairs ok, resolve (paramsObject pairs) [.key p.1] = some (.scalar p.2) := by
  intro p hp
  have hmem := (collect_sound pairs ok p hp).1
  simp only [paramsObject, resolve, step]
  rw [lookup_of_mem hnodup hmem]
  rfl

/-- The location fastapi-rust reports, `["path", name]`, resolves the same way in
the request's input `{"path": {name: input, ...}}`. -/
theorem collect_path_loc_resolves (pairs : List (String × String))
    (ok : String → String → Bool) (hnodup : (pairs.map Prod.fst).Nodup) :
    ∀ p ∈ collect pairs ok,
      resolve (.object [("path", paramsObject pairs)]) [.key "path", .key p.1] =
        some (.scalar p.2) := by
  intro p hp
  have happ := resolve_append (.object [("path", paramsObject pairs)]) [.key "path"] [.key p.1]
  simp only [List.cons_append, List.nil_append] at happ
  rw [happ]
  simp only [resolve, step, lookup, ite_true, Option.bind_some]
  exact collect_loc_resolves pairs ok hnodup p hp

/-! ## The longest real prefix of a location (step 8)

`Json::from_body` reports each constraint violation of a body at the
location `Schema::validate` built for it, cut to its longest prefix that
the body has (`Loc::real_prefix`), with the value found there as `input`.
So every reported location is a real path into the body, and it points at
the reported value, whatever `validate` built; and a location the body has,
which is what `validate` builds for a field it declares
(`leaves_resolve` in `Constraints.lean`), is kept whole. -/

/-- Rust: `Loc::real_prefix`: the longest prefix of the location that
resolves inside `v`, and the value it reaches. -/
def realPrefix (v : Value) : Loc → Loc × Value
  | [] => ([], v)
  | s :: rest =>
    match step v s with
    | none => ([], v)
    | some w => (s :: (realPrefix w rest).1, (realPrefix w rest).2)

/-- The result is a prefix of the location, and it resolves to the value
returned with it. -/
theorem realPrefix_resolves (v : Value) (l : Loc) :
    (realPrefix v l).1 <+: l ∧ resolve v (realPrefix v l).1 = some (realPrefix v l).2 := by
  induction l generalizing v with
  | nil => exact ⟨List.prefix_refl _, rfl⟩
  | cons s rest ih =>
    simp only [realPrefix]
    cases h : step v s with
    | none => exact ⟨List.nil_prefix, rfl⟩
    | some w =>
      obtain ⟨hpre, hres⟩ := ih w
      refine ⟨List.cons_prefix_cons.mpr ⟨rfl, hpre⟩, ?_⟩
      simp only [resolve, h, Option.bind_some]
      exact hres

/-- A location that resolves is kept whole, with the value it reaches. -/
theorem realPrefix_of_resolves (v : Value) (l : Loc) (w : Value)
    (h : resolve v l = some w) : realPrefix v l = (l, w) := by
  induction l generalizing v with
  | nil =>
    simp only [resolve, Option.some.injEq] at h
    subst h
    rfl
  | cons s rest ih =>
    simp only [resolve] at h
    cases hs : step v s with
    | none => simp [hs] at h
    | some u =>
      simp only [hs, Option.bind_some] at h
      simp only [realPrefix, hs, ih u h]

/-- Where `realPrefix` stops, the next step of the location does not exist. -/
theorem realPrefix_stuck (v : Value) (l : Loc) (s : Seg) (t : Loc)
    (h : l = (realPrefix v l).1 ++ s :: t) : step (realPrefix v l).2 s = none := by
  induction l generalizing v with
  | nil => simp at h
  | cons s0 rest ih =>
    cases hs : step v s0 with
    | none =>
      simp only [realPrefix, hs, List.nil_append, List.cons.injEq] at h ⊢
      rw [← h.1]
      exact hs
    | some w =>
      simp only [realPrefix, hs, List.cons_append, List.cons.injEq, true_and] at h ⊢
      exact ih w h

/-- Rust: `Loc::locate`: where an error about the value at `l` is reported
inside `v`, with its input. When only the last step of `l` is missing and it
is a key of an object (a field sent under another name, or not sent), the
location is kept, with that object as input, as Pydantic reports a field it
did not find. Otherwise it is `realPrefix`. -/
def locate (v : Value) (l : Loc) : Loc × Value :=
  match (realPrefix v l).2, l.drop (realPrefix v l).1.length with
  | .object fields, [.key _] => (l, .object fields)
  | _, _ => realPrefix v l

/-- A location that resolves is kept whole, with the value it reaches. -/
theorem locate_of_resolves (v : Value) (l : Loc) (w : Value)
    (h : resolve v l = some w) : locate v l = (l, w) := by
  have hr := realPrefix_of_resolves v l w h
  unfold locate
  rw [hr]
  simp only [List.drop_length]

/-- Every location `locate` returns either resolves to the input returned
with it and is a prefix of the location asked for, or is that location with
only its last step missing: a key absent from an object the body has there,
which is the input. -/
theorem locate_spec (v : Value) (l : Loc) :
    ((locate v l).1 <+: l ∧ resolve v (locate v l).1 = some (locate v l).2) ∨
      (∃ p k fields, l = p ++ [.key k] ∧ locate v l = (l, .object fields) ∧
        resolve v p = some (.object fields) ∧ lookup k fields = none) := by
  obtain ⟨⟨t, ht⟩, hres⟩ := realPrefix_resolves v l
  unfold locate
  split
  · rename_i fields k h2 hd
    right
    have hdrop : l.drop (realPrefix v l).1.length = t := by
      have h' := congrArg (List.drop (realPrefix v l).1.length) ht
      rw [List.drop_left] at h'
      exact h'.symm
    rw [hdrop] at hd
    subst hd
    refine ⟨(realPrefix v l).1, k, fields, ht.symm, rfl, h2 ▸ hres, ?_⟩
    have hstuck := realPrefix_stuck v l (.key k) [] ht.symm
    rw [h2] at hstuck
    simpa [step] using hstuck
  · left
    exact ⟨⟨t, ht⟩, hres⟩

/-! ## Test vectors, shared with `crates/fastapi-rust/tests/path.rs` -/

/-- `every_bad_parameter_is_reported_in_template_order`: `/{a}/{b}/{c}/{d}`
read as `(u8, bool, String, f64)`, requested as `/300/maybe/fine/nan`. Only
`c` (a `String`) accepts its text. -/
example :
    collect [("a", "300"), ("b", "maybe"), ("c", "fine"), ("d", "nan")]
      (fun name _ => name == "c") =
    [("a", "300"), ("b", "maybe"), ("d", "nan")] := by decide

end FastapiRustProofs.ErrorLoc
