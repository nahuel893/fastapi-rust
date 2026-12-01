import FastapiRustProofs.ErrorLoc

/-!
# Value constraints (critical algorithms C4 and C5, and C6 on nested values)

A model of `crates/fastapi-rust/src/constraints.rs`, and of the walk
`Schema::validate` makes over a JSON body (`crates/fastapi-rust/src/schema.rs`,
`crates/fastapi-rust/src/json.rs`):

| Rust                                                  | Lean                 |
|-------------------------------------------------------|----------------------|
| `Measure` (`Integer`, `Text`, `Absent`)               | `Measure`            |
| `Constraints`                                         | `Constraints`        |
| `Kind`                                                | `Kind`               |
| `Kind::ORDER`                                         | `order`              |
| `Constraints::violates`                               | `violates`           |
| `Constraints::violations`                             | `violations`         |
| `Keyword`                                             | `Keyword`            |
| `Constraints::keywords`                               | `keywords`           |
| `Keyword::name`                                       | `Keyword.name`       |
| `Keyword::tighter_than`                               | `tighter`            |
| `publish`                                             | `merge`              |
| `Constraints::render` over a schema's own keywords    | `published`          |
| the `minimum`/`maximum` of `JsonSchema::Integer`      | `typeKeywords`       |
| the range check of `FromParam` for integers           | `inRange`            |
| `Constraints::integer_satisfiable`                    | `satisfiable`        |
| `Constraints::length_satisfiable`                     | `lengthSatisfiable`  |
| `Constraints::meet` (two constraint layers)           | `meet`               |
| a body value as `Schema::validate` walks it           | `Node`, `Items`, `Fields` |
| `Schema::validate` (`Option`, `Vec`, a struct)        | `Node.validate`, `Items.validate`, `Fields.validate` |
| `At` (`key`, `index`), turned into a `Loc`            | `Loc` (`++ [.key _]`, `++ [.index _]`) |
| the JSON body as sent                                 | `Node.toJson`        |
| `Json::from_body` once `validate` found errors        | `fromBody`           |
| keeping a detail unless an identical one was kept     | `dedupFrom`          |

`meets` (what each constraint means) and `conforms` (what each JSON Schema
keyword means, in JSON Schema 2020-12) are written from their definitions,
not from the code.

What C5 claims: a value **of the field's type**, as parsed, is accepted
exactly when it conforms to the schema published for it. In Rust every bound
is first converted to the field's type (`Num::in_kind`): on an `f32` field
`gt(0.1)` is `gt(0.10000000149011612)`, on an `f64` field `ge(2^53 + 1)` is
`ge(2^53)`; that converted value is the one published, checked, reported in
the error and judged when the app is built. The decimal text of a request is
rounded to the type before any of this (`1e-324` is `0` for an `f64`,
`16777217` is `16777216` for an `f32`), and that rounding is outside the
claim: a text between a bound and the next value of the type may be judged
as the value it rounds to, while a JSON Schema validator judges the decimal.

Theorems:

- C4: `violations_sound`, `violations_complete`, `violations_nodup` (each
  violated constraint is reported, exactly once, in the fixed order) and
  `violations_nil_iff` (an accepted value meets every constraint).
- C5: `check_iff_conforms` (the check accepts exactly the values that conform
  to the published keywords), `merge_conforms` and `published_conforms` (adding
  a keyword the schema already has keeps the tighter bound, and accepts
  exactly what both accept), `published_iff_accepts` (an integer parameter:
  its type's range and its constraints, checked, are exactly its published
  schema), `meet_accepts` (two constraint layers, a type's own and its
  field's, met into one set accept exactly what both accept: the set Rust
  judges when the app is built, and what the schema publishes).
- Build-time check: `satisfiable_iff` and `length_satisfiable_iff` (a set is
  refused exactly when no value of the type meets it).
- Nested values (C4 and C6): `validate_eq_leaves` (the body's report is every
  violation of every constrained value, in walk order, and nothing else),
  `leaves_resolve` (each of those values is at its location in the JSON) and
  `validate_nodup` (each error is reported once). `leaves` and `report` are
  definitions for the statement, not Rust functions.
- C6 once located (`Json::from_body`): `fromBody_nodup` (no error twice),
  `fromBody_complete` and `fromBody_sound` (every error `validate` found is
  reported at its located place, and nothing else), `fromBody_validate` (for
  a body that matches its type, locating changes nothing: the report is
  `validate`'s), `locate_input` (the input is decided by the location, so
  identical details are identical locations and constraints). `locate_spec`
  and `locate_of_resolves` in `ErrorLoc.lean` say where each error lands.

Each has a property test of the same name in Rust (snake case), against the
real functions: the flat ones in `crates/fastapi-rust/src/constraints.rs`
(`check_iff_conforms` and `published_conforms` evaluate the JSON schema
fastapi-rust renders; `published_iff_accepts` reads a `u8` query parameter),
the nested ones in `crates/fastapi-rust/tests/constraints.rs` (`leaves_resolve`
on the raw output of `Order::validate`, the others through `Json::from_body`
on generated orders, against an oracle written from the declarations of the
order; `from_body_nodup`, `from_body_complete` and `from_body_sound` on bodies
with keys left out, aliases and arrays). `locate_input` is not tested on its
own: Rust compares whole details, which is what it justifies.

Beyond the model, C5 on floats and 64-bit integers is tested, not proved:
`published_iff_accepts_i64`, `_u64`, `_f32` and `_f64` in
`crates/fastapi-rust/src/constraints.rs` read parameters of those types with
bounds and texts around 2^24, 2^53 and the ends of `i64` and `u64`, and check
with an exact decimal oracle that the parsed value is accepted exactly when
it conforms to the published schema, that every published bound is a value
of the type, and that every bound an error reports is the one published.

Not modelled:

- Floats. Numbers here are integers: Lean 4 core has no real numbers. In
  Rust a bound or a value may be an `f64` or an `f32`; integers and floats
  are compared exactly (`compare`, unit-tested), a bound is converted to the
  field's type by one rule (`in_kind`, unit-tested and property-tested as
  above), a NaN value violates every numeric bound (unit-tested), and NaN
  and infinite bounds, including a bound that becomes infinite as an `f32`,
  are refused when the app is built. The emptiness check for floats works
  on values of the type: the smallest value above `gt` is the next float up,
  so two adjacent floats with exclusive bounds are refused (unit-tested).
- Text as code points: a text is its length. That Rust counts Unicode code
  points (`chars().count()`), as JSON Schema does, is tested, not proved.
- The JSON form of errors (`type`, `msg`, `ctx`, `input`): tested against
  outputs captured from FastAPI. `fromBody` keeps the location and the
  constraint of each error; its input is `locate`'s (`locate_input`).
- `i128` saturation in `integer_satisfiable` (`gt + 1`): bounds come from
  integers of at most 64 bits, far from `i128`'s limits.
- A missing optional field: here every field is in the JSON (an absent one
  as `null`). In Rust a missing field is `None`, which reports nothing. A
  field with a serde default that is missing is a `Node` the JSON does not
  have: `fromBody` reports it at its name, with its object as input
  (`locate_spec`).
- The layers of a parameter: `meet_accepts` is about the sets; that Rust
  checks a parameter against its type's `validate` and then its `Field`'s
  constraints is tested (`constraints_of_a_type_and_of_its_field_are_enforced_together`).
-/

namespace FastapiRustProofs.Constraints

open FastapiRustProofs.ErrorLoc (Value Seg Loc resolve step lookup resolve_append locate
  locate_of_resolves locate_spec)

/-! ## Constraints and their check -/

/-- Rust: `Measure`: what a constraint reads of a value. -/
inductive Measure where
  | integer (n : Int)
  | text (length : Nat)
  | absent
  deriving DecidableEq

/-- Rust: `Constraints`. -/
structure Constraints where
  gt : Option Int
  ge : Option Int
  lt : Option Int
  le : Option Int
  minLength : Option Nat
  maxLength : Option Nat

/-- Rust: `Kind`. -/
inductive Kind where
  | le
  | lt
  | ge
  | gt
  | minLength
  | maxLength
  deriving DecidableEq

/-- Rust: `Kind::ORDER`, the order violations are reported in. -/
def order : List Kind := [.le, .lt, .ge, .gt, .minLength, .maxLength]

theorem mem_order (k : Kind) : k ∈ order := by
  cases k <;> simp [order]

theorem order_nodup : order.Nodup := by
  decide

/-- Rust: `Constraints::violates`: the constraint `k` is set and `m` does not
meet it. A numeric constraint only reads a number, a length constraint only
text. -/
def violates (c : Constraints) : Kind → Measure → Bool
  | .le, .integer n => match c.le with
    | some b => decide (b < n)
    | none => false
  | .lt, .integer n => match c.lt with
    | some b => decide (b ≤ n)
    | none => false
  | .ge, .integer n => match c.ge with
    | some b => decide (n < b)
    | none => false
  | .gt, .integer n => match c.gt with
    | some b => decide (n ≤ b)
    | none => false
  | .minLength, .text l => match c.minLength with
    | some k => decide (l < k)
    | none => false
  | .maxLength, .text l => match c.maxLength with
    | some k => decide (k < l)
    | none => false
  | _, _ => false

/-- Rust: `Constraints::violations`. -/
def violations (c : Constraints) (m : Measure) : List Kind :=
  order.filter (fun k => violates c k m)

/-- What it means for `m` to meet the constraint `k` of `c`: an unset
constraint is met, and a constraint only judges the values it is about. -/
def meets (c : Constraints) : Kind → Measure → Prop
  | .le, m => ∀ b n, c.le = some b → m = .integer n → n ≤ b
  | .lt, m => ∀ b n, c.lt = some b → m = .integer n → n < b
  | .ge, m => ∀ b n, c.ge = some b → m = .integer n → b ≤ n
  | .gt, m => ∀ b n, c.gt = some b → m = .integer n → b < n
  | .minLength, m => ∀ k l, c.minLength = some k → m = .text l → k ≤ l
  | .maxLength, m => ∀ k l, c.maxLength = some k → m = .text l → l ≤ k

theorem violates_iff (c : Constraints) (k : Kind) (m : Measure) :
    violates c k m = true ↔ ¬ meets c k m := by
  cases k <;> cases m <;> simp [violates, meets] <;> split <;> simp_all <;> omega

/-! ## C4: soundness and completeness of the check -/

/-- Every reported constraint is violated. -/
theorem violations_sound (c : Constraints) (m : Measure) (k : Kind)
    (h : k ∈ violations c m) : ¬ meets c k m := by
  simp only [violations, List.mem_filter] at h
  exact (violates_iff c k m).mp h.2

/-- Every violated constraint is reported. -/
theorem violations_complete (c : Constraints) (m : Measure) (k : Kind)
    (h : ¬ meets c k m) : k ∈ violations c m := by
  simp only [violations, List.mem_filter]
  exact ⟨mem_order k, (violates_iff c k m).mpr h⟩

/-- Each constraint is reported at most once. -/
theorem violations_nodup (c : Constraints) (m : Measure) : (violations c m).Nodup :=
  order_nodup.filter _

/-- The report keeps the fixed order `le`, `lt`, `ge`, `gt`, `min_length`,
`max_length`. -/
theorem violations_sublist (c : Constraints) (m : Measure) : (violations c m).Sublist order :=
  List.filter_sublist

/-- An accepted value meets every constraint, and only such a value is
accepted. -/
theorem violations_nil_iff (c : Constraints) (m : Measure) :
    violations c m = [] ↔ ∀ k, meets c k m := by
  constructor
  · intro h k
    refine Classical.byContradiction fun hk => ?_
    have := violations_complete c m k hk
    simp [h] at this
  · intro h
    apply List.eq_nil_iff_forall_not_mem.mpr
    intro k hk
    exact violations_sound c m k hk (h k)

/-! ## C5: the check and the published keywords agree -/

/-- Rust: `Keyword`, a JSON Schema keyword a constraint publishes. -/
inductive Keyword where
  | minimum (b : Int)
  | exclusiveMinimum (b : Int)
  | maximum (b : Int)
  | exclusiveMaximum (b : Int)
  | minLength (k : Nat)
  | maxLength (k : Nat)

/-- What each keyword means in JSON Schema 2020-12: the numeric keywords only
judge numbers, the length keywords only strings, and `null` (`absent`,
allowed by the `anyOf` of an optional value) neither. -/
def conforms : Keyword → Measure → Prop
  | .minimum b, .integer n => b ≤ n
  | .exclusiveMinimum b, .integer n => b < n
  | .maximum b, .integer n => n ≤ b
  | .exclusiveMaximum b, .integer n => n < b
  | .minLength k, .text l => k ≤ l
  | .maxLength k, .text l => l ≤ k
  | _, _ => True

/-- Rust: `Constraints::keywords`: `ge` is `minimum`, `gt` is
`exclusiveMinimum`, `le` is `maximum`, `lt` is `exclusiveMaximum`. -/
def keywords (c : Constraints) : List Keyword :=
  (c.ge.map .minimum).toList ++ (c.gt.map .exclusiveMinimum).toList ++
    (c.le.map .maximum).toList ++ (c.lt.map .exclusiveMaximum).toList ++
    (c.minLength.map .minLength).toList ++ (c.maxLength.map .maxLength).toList

theorem forall_mem_map_toList {α : Type} (o : Option α) (f : α → Keyword) (m : Measure) :
    (∀ k ∈ (o.map f).toList, conforms k m) ↔ ∀ x, o = some x → conforms (f x) m := by
  cases o <;> simp

theorem meets_all_iff (c : Constraints) (m : Measure) :
    (∀ k, meets c k m) ↔
      meets c .ge m ∧ meets c .gt m ∧ meets c .le m ∧ meets c .lt m ∧
        meets c .minLength m ∧ meets c .maxLength m := by
  constructor
  · intro h
    exact ⟨h _, h _, h _, h _, h _, h _⟩
  · rintro ⟨h1, h2, h3, h4, h5, h6⟩ k
    cases k <;> assumption

/-- The check accepts exactly the values that conform to the keywords it
publishes. -/
theorem check_iff_conforms (c : Constraints) (m : Measure) :
    violations c m = [] ↔ ∀ k ∈ keywords c, conforms k m := by
  rw [violations_nil_iff, meets_all_iff]
  simp only [keywords, List.forall_mem_append, forall_mem_map_toList]
  cases m <;> simp [meets, conforms, and_assoc]

/-- Rust: `Keyword::name`, the key a keyword is written under. -/
def Keyword.name : Keyword → Nat
  | .minimum _ => 0
  | .exclusiveMinimum _ => 1
  | .maximum _ => 2
  | .exclusiveMaximum _ => 3
  | .minLength _ => 4
  | .maxLength _ => 5

/-- Rust: `Keyword::tighter_than`: whether `new` replaces `old`, a keyword
written under the same key: the larger lower bound, the smaller upper bound.
Two keywords under different keys never meet in `merge`. -/
def tighter : Keyword → Keyword → Bool
  | .minimum a, .minimum b => decide (b < a)
  | .exclusiveMinimum a, .exclusiveMinimum b => decide (b < a)
  | .maximum a, .maximum b => decide (a < b)
  | .exclusiveMaximum a, .exclusiveMaximum b => decide (a < b)
  | .minLength a, .minLength b => decide (b < a)
  | .maxLength a, .maxLength b => decide (a < b)
  | _, _ => true

/-- Rust: `publish`: adds `k` to a schema whose keywords are `object`; when
`object` already has a keyword under its key, the tighter of the two stays,
in place. -/
def merge : List Keyword → Keyword → List Keyword
  | [], k => [k]
  | o :: rest, k =>
    if o.name = k.name then (if tighter k o then k :: rest else o :: rest)
    else o :: merge rest k

/-- Of two keywords under one key, the one `merge` keeps accepts exactly what
both accept. -/
theorem conforms_kept (a b : Keyword) (m : Measure) (h : b.name = a.name) :
    conforms (if tighter a b then a else b) m ↔ conforms a m ∧ conforms b m := by
  by_cases ht : tighter a b = true
  · simp only [ht, ite_true]
    cases a <;> cases b <;> simp only [Keyword.name] at h <;> (try (simp at h; done)) <;>
      simp only [tighter, decide_eq_true_eq] at ht <;> cases m <;> simp [conforms] <;> omega
  · simp only [ht, Bool.false_eq_true, ite_false]
    cases a <;> cases b <;> simp only [Keyword.name] at h <;> (try (simp at h; done)) <;>
      simp only [tighter, decide_eq_true_eq] at ht <;> cases m <;> simp [conforms] <;> omega

/-- Publishing one keyword accepts exactly what the schema accepted and the
keyword accepts. -/
theorem merge_conforms (object : List Keyword) (k : Keyword) (m : Measure) :
    (∀ x ∈ merge object k, conforms x m) ↔ (∀ x ∈ object, conforms x m) ∧ conforms k m := by
  induction object with
  | nil => simp [merge]
  | cons o rest ih =>
    simp only [merge]
    split
    · rename_i hname
      have hkept := conforms_kept k o m hname
      split
      · rename_i ht
        simp only [ht, ite_true] at hkept
        simp only [List.forall_mem_cons]
        constructor
        · rintro ⟨hk, hrest⟩
          exact ⟨⟨(hkept.mp hk).2, hrest⟩, hk⟩
        · rintro ⟨⟨_, hrest⟩, hk⟩
          exact ⟨hk, hrest⟩
      · rename_i ht
        simp only [ht, Bool.false_eq_true, ite_false] at hkept
        simp only [List.forall_mem_cons]
        constructor
        · rintro ⟨ho, hrest⟩
          exact ⟨⟨ho, hrest⟩, (hkept.mp ho).1⟩
        · rintro ⟨⟨ho, hrest⟩, _⟩
          exact ⟨ho, hrest⟩
    · simp only [List.forall_mem_cons, ih, and_assoc]

/-- Rust: `Constraints::render`: the constraints' keywords published, one by
one, into the keywords of the schema of the value's type. -/
def published (base : List Keyword) (c : Constraints) : List Keyword :=
  (keywords c).foldl merge base

theorem foldl_merge_conforms (keys base : List Keyword) (m : Measure) :
    (∀ x ∈ keys.foldl merge base, conforms x m) ↔
      (∀ x ∈ base, conforms x m) ∧ ∀ x ∈ keys, conforms x m := by
  induction keys generalizing base with
  | nil => simp
  | cons k rest ih =>
    simp only [List.foldl_cons, ih, merge_conforms, List.forall_mem_cons, and_assoc]

/-- A value conforms to the published schema exactly when it conforms to the
type's own keywords and the check accepts it. -/
theorem published_conforms (base : List Keyword) (c : Constraints) (m : Measure) :
    (∀ x ∈ published base c, conforms x m) ↔
      (∀ x ∈ base, conforms x m) ∧ violations c m = [] := by
  rw [published, foldl_merge_conforms, check_iff_conforms]

/-- The keywords `JsonSchema::Integer` renders for its range. -/
def typeKeywords (lo hi : Option Int) : List Keyword :=
  (lo.map .minimum).toList ++ (hi.map .maximum).toList

/-- Rust: the range check `FromParam` makes for an integer type, against
the `minimum` and `maximum` its schema publishes. -/
def inRange (lo hi : Option Int) (n : Int) : Prop :=
  (∀ b, lo = some b → b ≤ n) ∧ (∀ b, hi = some b → n ≤ b)

/-- C5 for an integer parameter: it is accepted (read as its type, then
checked) exactly when it conforms to the schema it publishes. -/
theorem published_iff_accepts (lo hi : Option Int) (c : Constraints) (n : Int) :
    (∀ x ∈ published (typeKeywords lo hi) c, conforms x (.integer n)) ↔
      inRange lo hi n ∧ violations c (.integer n) = [] := by
  rw [published_conforms]
  simp only [typeKeywords, List.forall_mem_append, forall_mem_map_toList]
  simp only [conforms, inRange]

/-! ## The check made when the app is built -/

/-- The larger of two optional bounds; `none` is no bound. -/
def omax : Option Int → Option Int → Option Int
  | some a, some b => some (max a b)
  | some a, none => some a
  | none, b => b

/-- The smaller of two optional bounds; `none` is no bound. -/
def omin : Option Int → Option Int → Option Int
  | some a, some b => some (min a b)
  | some a, none => some a
  | none, b => b

theorem omax_le (a b : Option Int) (n : Int) :
    (∀ l, omax a b = some l → l ≤ n) ↔ (∀ x, a = some x → x ≤ n) ∧ (∀ x, b = some x → x ≤ n) := by
  cases a <;> cases b <;> simp [omax] <;> omega

theorem le_omin (a b : Option Int) (n : Int) :
    (∀ h, omin a b = some h → n ≤ h) ↔ (∀ x, a = some x → n ≤ x) ∧ (∀ x, b = some x → n ≤ x) := by
  cases a <;> cases b <;> simp [omin] <;> omega

/-- The smallest integer the bounds allow, if any is below all. -/
def lowest (c : Constraints) (lo : Option Int) : Option Int :=
  omax lo (omax c.ge (c.gt.map (· + 1)))

/-- The largest integer the bounds allow, if any is above all. -/
def highest (c : Constraints) (hi : Option Int) : Option Int :=
  omin hi (omin c.le (c.lt.map (· - 1)))

/-- Rust: `Constraints::integer_satisfiable`. -/
def satisfiable (c : Constraints) (lo hi : Option Int) : Bool :=
  match lowest c lo, highest c hi with
  | some l, some h => decide (l ≤ h)
  | _, _ => true

theorem map_succ_le (o : Option Int) (n : Int) :
    (∀ x, o.map (· + 1) = some x → x ≤ n) ↔ ∀ b, o = some b → b < n := by
  cases o <;> simp <;> omega

theorem le_map_pred (o : Option Int) (n : Int) :
    (∀ x, o.map (· - 1) = some x → n ≤ x) ↔ ∀ b, o = some b → n < b := by
  cases o <;> simp <;> omega

/-- An integer is accepted exactly when it lies between `lowest` and
`highest`. -/
theorem accepts_iff (c : Constraints) (lo hi : Option Int) (n : Int) :
    inRange lo hi n ∧ violations c (.integer n) = [] ↔
      (∀ l, lowest c lo = some l → l ≤ n) ∧ (∀ h, highest c hi = some h → n ≤ h) := by
  rw [violations_nil_iff, meets_all_iff, lowest, highest, omax_le, omax_le, le_omin, le_omin,
    map_succ_le, le_map_pred]
  simp [inRange, meets]
  constructor
  · rintro ⟨⟨h1, h2⟩, h3, h4, h5, h6⟩
    exact ⟨⟨h1, h3, h4⟩, h2, h5, h6⟩
  · rintro ⟨⟨h1, h3, h4⟩, h2, h5, h6⟩
    exact ⟨⟨h1, h2⟩, h3, h4, h5, h6⟩

/-- The integer check refuses a set exactly when no integer of the type's
range meets it. -/
theorem satisfiable_iff (c : Constraints) (lo hi : Option Int) :
    satisfiable c lo hi = true ↔ ∃ n, inRange lo hi n ∧ violations c (.integer n) = [] := by
  simp only [accepts_iff]
  unfold satisfiable
  cases hl : lowest c lo <;> cases hh : highest c hi <;> simp
  all_goals first
    | (rename_i l h
       exact ⟨fun hle => ⟨l, Int.le_refl l, hle⟩, fun ⟨_, h1, h2⟩ => Int.le_trans h1 h2⟩)
    | (rename_i b
       exact ⟨b, Int.le_refl b⟩)

/-- Rust: `Constraints::length_satisfiable`. -/
def lengthSatisfiable (c : Constraints) : Bool :=
  match c.minLength, c.maxLength with
  | some a, some b => decide (a ≤ b)
  | _, _ => true

/-- The length check refuses a set exactly when no length meets it. -/
theorem text_accepts_iff (c : Constraints) (l : Nat) :
    violations c (.text l) = [] ↔
      (∀ k, c.minLength = some k → k ≤ l) ∧ (∀ k, c.maxLength = some k → l ≤ k) := by
  rw [violations_nil_iff, meets_all_iff]
  simp [meets]

theorem length_satisfiable_iff (c : Constraints) :
    lengthSatisfiable c = true ↔ ∃ l, violations c (.text l) = [] := by
  simp only [text_accepts_iff]
  unfold lengthSatisfiable
  cases ha : c.minLength <;> cases hb : c.maxLength <;> simp
  all_goals first
    | (rename_i a b
       exact ⟨fun hab => ⟨a, Nat.le_refl a, hab⟩, fun ⟨_, h1, h2⟩ => Nat.le_trans h1 h2⟩)
    | (rename_i a
       exact ⟨a, Nat.le_refl a⟩)
    | exact ⟨0, Nat.zero_le _⟩

/-! ## Layers: constraints of a type and of its field, judged together -/

/-- The larger of two optional lengths. -/
def nmax : Option Nat → Option Nat → Option Nat
  | some a, some b => some (max a b)
  | some a, none => some a
  | none, b => b

/-- The smaller of two optional lengths. -/
def nmin : Option Nat → Option Nat → Option Nat
  | some a, some b => some (min a b)
  | some a, none => some a
  | none, b => b

/-- Rust: `Constraints::meet`: the tighter bound of each kind. A schema with
two constraint layers (a type whose own schema is constrained, under a
`Field` with constraints) is judged, published and checked as this one set. -/
def meet (c d : Constraints) : Constraints :=
  ⟨omax c.gt d.gt, omax c.ge d.ge, omin c.lt d.lt, omin c.le d.le,
    nmax c.minLength d.minLength, nmin c.maxLength d.maxLength⟩

theorem omax_lt (a b : Option Int) (n : Int) :
    (∀ l, omax a b = some l → l < n) ↔ (∀ x, a = some x → x < n) ∧ (∀ x, b = some x → x < n) := by
  cases a <;> cases b <;> simp [omax] <;> omega

theorem lt_omin (a b : Option Int) (n : Int) :
    (∀ h, omin a b = some h → n < h) ↔ (∀ x, a = some x → n < x) ∧ (∀ x, b = some x → n < x) := by
  cases a <;> cases b <;> simp [omin] <;> omega

theorem nmax_le (a b : Option Nat) (n : Nat) :
    (∀ l, nmax a b = some l → l ≤ n) ↔ (∀ x, a = some x → x ≤ n) ∧ (∀ x, b = some x → x ≤ n) := by
  cases a <;> cases b <;> simp [nmax] <;> omega

theorem le_nmin (a b : Option Nat) (n : Nat) :
    (∀ h, nmin a b = some h → n ≤ h) ↔ (∀ x, a = some x → n ≤ x) ∧ (∀ x, b = some x → n ≤ x) := by
  cases a <;> cases b <;> simp [nmin] <;> omega

theorem meet_meets (c d : Constraints) (k : Kind) (m : Measure) :
    meets (meet c d) k m ↔ meets c k m ∧ meets d k m := by
  cases k <;> cases m <;> simp [meets, meet]
  all_goals first
    | exact le_omin _ _ _
    | exact lt_omin _ _ _
    | exact omax_le _ _ _
    | exact omax_lt _ _ _
    | exact nmax_le _ _ _
    | exact le_nmin _ _ _

/-- Two layers met into one set accept exactly the values both accept. -/
theorem meet_accepts (c d : Constraints) (m : Measure) :
    violations (meet c d) m = [] ↔ violations c m = [] ∧ violations d m = [] := by
  simp only [violations_nil_iff, meet_meets]
  constructor
  · intro h
    exact ⟨fun k => (h k).1, fun k => (h k).2⟩
  · intro h k
    exact ⟨h.1 k, h.2 k⟩

/-! ## Nested values: C4 and C6 over a whole body -/

mutual
/-- A JSON body as `Schema::validate` walks it: a value with constraints (its
measure, and its JSON as sent), a list (Rust: `Vec`, whose `validate` adds
`at.index(i)`), or a struct (a hand-written or derived `validate`, which adds
`at.key(name)` for each field, in declaration order). An optional field that
is absent is a leaf with the measure `absent`. -/
inductive Node where
  | leaf (c : Constraints) (m : Measure) (json : Value)
  | list (items : Items)
  | record (fields : Fields)

/-- The items of a list. -/
inductive Items where
  | nil
  | cons (head : Node) (tail : Items)

/-- The fields of a struct, in declaration order. -/
inductive Fields where
  | nil
  | cons (name : String) (value : Node) (tail : Fields)
end

/-- The names of the fields. -/
def Fields.names : Fields → List String
  | .nil => []
  | .cons name _ tail => name :: tail.names

mutual
/-- No struct has two fields of the same name, which Rust guarantees. -/
def Node.distinct : Node → Prop
  | .leaf .. => True
  | .list items => items.distinct
  | .record fields => fields.names.Nodup ∧ fields.distinct

def Items.distinct : Items → Prop
  | .nil => True
  | .cons head tail => head.distinct ∧ tail.distinct

def Fields.distinct : Fields → Prop
  | .nil => True
  | .cons _ value tail => value.distinct ∧ tail.distinct
end

mutual
/-- Rust: `Schema::validate`, called at `loc`: every violation, with the
location it is reported at. A leaf is `Constraints::check`; the items of a
list are visited by index from `i`. -/
def Node.validate : Node → Loc → List (Loc × Kind)
  | .leaf c m _, loc => (violations c m).map (fun k => (loc, k))
  | .list items, loc => items.validate loc 0
  | .record fields, loc => fields.validate loc

def Items.validate : Items → Loc → Nat → List (Loc × Kind)
  | .nil, _, _ => []
  | .cons head tail, loc, i => head.validate (loc ++ [.index i]) ++ tail.validate loc (i + 1)

def Fields.validate : Fields → Loc → List (Loc × Kind)
  | .nil, _ => []
  | .cons name value tail, loc => value.validate (loc ++ [.key name]) ++ tail.validate loc
end

mutual
/-- The values with constraints, in walk order, each with its location, its
constraints, its measure and its JSON. -/
def Node.leaves : Node → Loc → List (Loc × Constraints × Measure × Value)
  | .leaf c m json, loc => [(loc, c, m, json)]
  | .list items, loc => items.leaves loc 0
  | .record fields, loc => fields.leaves loc

def Items.leaves : Items → Loc → Nat → List (Loc × Constraints × Measure × Value)
  | .nil, _, _ => []
  | .cons head tail, loc, i => head.leaves (loc ++ [.index i]) ++ tail.leaves loc (i + 1)

def Fields.leaves : Fields → Loc → List (Loc × Constraints × Measure × Value)
  | .nil, _ => []
  | .cons name value tail, loc => value.leaves (loc ++ [.key name]) ++ tail.leaves loc
end

mutual
/-- The JSON the body was sent as. -/
def Node.toJson : Node → Value
  | .leaf _ _ json => json
  | .list items => .array items.toJson
  | .record fields => .object fields.toJson

def Items.toJson : Items → List Value
  | .nil => []
  | .cons head tail => head.toJson :: tail.toJson

def Fields.toJson : Fields → List (String × Value)
  | .nil => []
  | .cons name value tail => (name, value.toJson) :: tail.toJson
end

/-- The report of one value with constraints. -/
def report (x : Loc × Constraints × Measure × Value) : List (Loc × Kind) :=
  (violations x.2.1 x.2.2.1).map (fun k => (x.1, k))

mutual
/-- The report of a body is the report of each of its values with
constraints, in walk order, and nothing else: with `violations_sound` and
`violations_complete`, every violated constraint of every value is
reported, and only those. -/
theorem validate_eq_leaves : (n : Node) → (loc : Loc) →
    n.validate loc = (n.leaves loc).flatMap report
  | .leaf c m json, loc => by simp [Node.validate, Node.leaves, report]
  | .list items, loc => by
    simp only [Node.validate, Node.leaves]
    exact Items.validate_eq_leaves items loc 0
  | .record fields, loc => by
    simp only [Node.validate, Node.leaves]
    exact Fields.validate_eq_leaves fields loc

theorem Items.validate_eq_leaves : (items : Items) → (loc : Loc) → (i : Nat) →
    items.validate loc i = (items.leaves loc i).flatMap report
  | .nil, _, _ => by simp [Items.validate, Items.leaves]
  | .cons head tail, loc, i => by
    simp only [Items.validate, Items.leaves, List.flatMap_append]
    rw [validate_eq_leaves head, Items.validate_eq_leaves tail]

theorem Fields.validate_eq_leaves : (fields : Fields) → (loc : Loc) →
    fields.validate loc = (fields.leaves loc).flatMap report
  | .nil, _ => by simp [Fields.validate, Fields.leaves]
  | .cons name value tail, loc => by
    simp only [Fields.validate, Fields.leaves, List.flatMap_append]
    rw [validate_eq_leaves value, Fields.validate_eq_leaves tail]
end

theorem lookup_skip (name other : String) (v : Value) (rest : List (String × Value))
    (h : name ≠ other) : lookup other ((name, v) :: rest) = lookup other rest := by
  simp [lookup, h]

mutual
/-- Every value with constraints lies below the location the walk started
at, and is found there in the JSON. -/
theorem Node.leaves_below : (n : Node) → n.distinct → (loc : Loc) →
    ∀ x ∈ n.leaves loc, ∃ r, x.1 = loc ++ r ∧ resolve n.toJson r = some x.2.2.2
  | .leaf c m json, _, loc, x, hx => by
    simp only [Node.leaves, List.mem_singleton] at hx
    subst hx
    exact ⟨[], by simp, rfl⟩
  | .list items, hd, loc, x, hx => by
    simp only [Node.leaves] at hx
    obtain ⟨k, r, v, hloc, hv, hr⟩ := Items.leaves_below items hd loc 0 x hx
    refine ⟨.index k :: r, by simp [hloc], ?_⟩
    simp only [Node.toJson, resolve, step, hv, Option.bind_some, hr]
  | .record fields, hd, loc, x, hx => by
    simp only [Node.leaves] at hx
    obtain ⟨name, r, v, hloc, _, hv, hr⟩ := Fields.leaves_below fields hd.2 hd.1 loc x hx
    refine ⟨.key name :: r, hloc, ?_⟩
    simp only [Node.toJson, resolve, step, hv, Option.bind_some, hr]

theorem Items.leaves_below : (items : Items) → items.distinct → (loc : Loc) → (i : Nat) →
    ∀ x ∈ items.leaves loc i, ∃ k r v, x.1 = loc ++ .index (i + k) :: r ∧
      items.toJson[k]? = some v ∧ resolve v r = some x.2.2.2
  | .nil, _, _, _, x, hx => by simp [Items.leaves] at hx
  | .cons head tail, hd, loc, i, x, hx => by
    simp only [Items.leaves, List.mem_append] at hx
    rcases hx with hx | hx
    · obtain ⟨r, hloc, hr⟩ := Node.leaves_below head hd.1 (loc ++ [.index i]) x hx
      exact ⟨0, r, head.toJson, by simp [hloc], by simp [Items.toJson], hr⟩
    · obtain ⟨k, r, v, hloc, hv, hr⟩ := Items.leaves_below tail hd.2 loc (i + 1) x hx
      refine ⟨k + 1, r, v, ?_, by simpa [Items.toJson] using hv, hr⟩
      rw [hloc]
      simp only [List.append_cancel_left_eq, List.cons.injEq, Seg.index.injEq, and_true]
      omega

theorem Fields.leaves_below : (fields : Fields) → fields.distinct → fields.names.Nodup →
    (loc : Loc) → ∀ x ∈ fields.leaves loc, ∃ name r v, x.1 = loc ++ .key name :: r ∧
      name ∈ fields.names ∧ lookup name fields.toJson = some v ∧ resolve v r = some x.2.2.2
  | .nil, _, _, _, x, hx => by simp [Fields.leaves] at hx
  | .cons name value tail, hd, hn, loc, x, hx => by
    simp only [Fields.leaves, List.mem_append] at hx
    simp only [Fields.names, List.nodup_cons] at hn
    rcases hx with hx | hx
    · obtain ⟨r, hloc, hr⟩ := Node.leaves_below value hd.1 (loc ++ [.key name]) x hx
      exact ⟨name, r, value.toJson, by simp [hloc], by simp [Fields.names],
        by simp [Fields.toJson, lookup], hr⟩
    · obtain ⟨other, r, v, hloc, hmem, hv, hr⟩ :=
        Fields.leaves_below tail hd.2 hn.2 loc x hx
      have hne : name ≠ other := fun h => hn.1 (h ▸ hmem)
      refine ⟨other, r, v, hloc, by simp [Fields.names, hmem], ?_, hr⟩
      simp only [Fields.toJson]
      rw [lookup_skip name other _ _ hne]
      exact hv
end

/-- C6 on nested values: every value with constraints is found, in the JSON
the body was sent as, at the location its errors are reported at. -/
theorem leaves_resolve (n : Node) (hd : n.distinct) :
    ∀ x ∈ n.leaves [], resolve n.toJson x.1 = some x.2.2.2 := by
  intro x hx
  obtain ⟨r, hloc, hr⟩ := n.leaves_below hd [] x hx
  simpa [hloc] using hr

mutual
/-- Every error of a walk started at `loc` is reported below `loc`. -/
theorem Node.validate_below : (n : Node) → (loc : Loc) →
    ∀ e ∈ n.validate loc, ∃ r, e.1 = loc ++ r
  | .leaf c m json, loc, e, he => by
    simp only [Node.validate, List.mem_map] at he
    obtain ⟨_, _, rfl⟩ := he
    exact ⟨[], by simp⟩
  | .list items, loc, e, he => by
    simp only [Node.validate] at he
    obtain ⟨k, r, hloc⟩ := Items.validate_below items loc 0 e he
    exact ⟨.index k :: r, by simp [hloc]⟩
  | .record fields, loc, e, he => by
    simp only [Node.validate] at he
    obtain ⟨name, r, _, hloc⟩ := Fields.validate_below fields loc e he
    exact ⟨.key name :: r, hloc⟩

theorem Items.validate_below : (items : Items) → (loc : Loc) → (i : Nat) →
    ∀ e ∈ items.validate loc i, ∃ k r, e.1 = loc ++ .index (i + k) :: r
  | .nil, _, _, e, he => by simp [Items.validate] at he
  | .cons head tail, loc, i, e, he => by
    simp only [Items.validate, List.mem_append] at he
    rcases he with he | he
    · obtain ⟨r, hloc⟩ := Node.validate_below head (loc ++ [.index i]) e he
      exact ⟨0, r, by simp [hloc]⟩
    · obtain ⟨k, r, hloc⟩ := Items.validate_below tail loc (i + 1) e he
      refine ⟨k + 1, r, ?_⟩
      rw [hloc]
      simp only [List.append_cancel_left_eq, List.cons.injEq, Seg.index.injEq, and_true]
      omega

theorem Fields.validate_below : (fields : Fields) → (loc : Loc) →
    ∀ e ∈ fields.validate loc, ∃ name r, name ∈ fields.names ∧ e.1 = loc ++ .key name :: r
  | .nil, _, e, he => by simp [Fields.validate] at he
  | .cons name value tail, loc, e, he => by
    simp only [Fields.validate, List.mem_append] at he
    rcases he with he | he
    · obtain ⟨r, hloc⟩ := Node.validate_below value (loc ++ [.key name]) e he
      exact ⟨name, r, by simp [Fields.names], by simp [hloc]⟩
    · obtain ⟨other, r, hmem, hloc⟩ := Fields.validate_below tail loc e he
      exact ⟨other, r, by simp [Fields.names, hmem], hloc⟩
end

mutual
/-- Each error of a body is reported once: no two errors have the same
location and the same constraint. -/
theorem validate_nodup : (n : Node) → n.distinct → (loc : Loc) → (n.validate loc).Nodup
  | .leaf c m json, _, loc => by
    simp only [Node.validate]
    exact List.pairwise_map.mpr ((violations_nodup c m).imp fun h e => h (Prod.ext_iff.mp e).2)
  | .list items, hd, loc => by
    simp only [Node.validate]
    exact Items.validate_nodup items hd loc 0
  | .record fields, hd, loc => by
    simp only [Node.validate]
    exact Fields.validate_nodup fields hd.2 hd.1 loc

theorem Items.validate_nodup : (items : Items) → items.distinct → (loc : Loc) → (i : Nat) →
    (items.validate loc i).Nodup
  | .nil, _, _, _ => by simp [Items.validate]
  | .cons head tail, hd, loc, i => by
    simp only [Items.validate]
    refine List.nodup_append.mpr ⟨validate_nodup head hd.1 _, Items.validate_nodup tail hd.2 loc (i + 1), ?_⟩
    intro a ha b hb hab
    obtain ⟨r, hr⟩ := Node.validate_below head (loc ++ [.index i]) a ha
    obtain ⟨k, r', hr'⟩ := Items.validate_below tail loc (i + 1) b hb
    have := congrArg Prod.fst hab
    rw [hr, hr'] at this
    simp only [List.append_assoc, List.singleton_append, List.append_cancel_left_eq,
      List.cons.injEq, Seg.index.injEq] at this
    omega

theorem Fields.validate_nodup : (fields : Fields) → fields.distinct → fields.names.Nodup →
    (loc : Loc) → (fields.validate loc).Nodup
  | .nil, _, _, _ => by simp [Fields.validate]
  | .cons name value tail, hd, hn, loc => by
    simp only [Fields.names, List.nodup_cons] at hn
    simp only [Fields.validate]
    refine List.nodup_append.mpr
      ⟨validate_nodup value hd.1 _, Fields.validate_nodup tail hd.2 hn.2 loc, ?_⟩
    intro a ha b hb hab
    obtain ⟨r, hr⟩ := Node.validate_below value (loc ++ [.key name]) a ha
    obtain ⟨other, r', hmem, hr'⟩ := Fields.validate_below tail loc b hb
    have := congrArg Prod.fst hab
    rw [hr, hr'] at this
    simp only [List.append_assoc, List.singleton_append, List.append_cancel_left_eq,
      List.cons.injEq, Seg.key.injEq] at this
    exact hn.1 (this.1 ▸ hmem)
end

/-! ## C6 once located: `Json::from_body` -/

/-- The input `locate` reports is decided by the location it reports: two
errors located at the same place carry the same input. So reporting
identical details once is reporting each location and constraint once. -/
theorem locate_input (v : Value) (a b : Loc) (h : (locate v a).1 = (locate v b).1) :
    (locate v a).2 = (locate v b).2 := by
  have missing : ∀ p k fields w, resolve v p = some (.object fields) →
      lookup k fields = none → resolve v (p ++ [.key k]) ≠ some w := by
    intro p k fields w hp hk hw
    rw [resolve_append, hp] at hw
    simp [resolve, step, hk] at hw
  rcases locate_spec v a with ⟨_, ha⟩ | ⟨pa, ka, fa, hla, hlocA, hpa, hka⟩ <;>
    rcases locate_spec v b with ⟨_, hb⟩ | ⟨pb, kb, fb, hlb, hlocB, hpb, hkb⟩
  · rw [h] at ha
    exact Option.some.inj (ha.symm.trans hb)
  · rw [h, hlocB] at ha
    exact absurd (hlb ▸ ha) (missing pb kb fb _ hpb hkb)
  · rw [← h, hlocA] at hb
    exact absurd (hla ▸ hb) (missing pa ka fa _ hpa hka)
  · rw [hlocA, hlocB] at h ⊢
    simp only at h
    subst h
    rw [hlocA] at hlocB
    simpa using hlocB

/-- The elements of `l` not in `seen`, each once, first occurrence first:
Rust keeps a detail unless an identical one was kept before. -/
def dedupFrom {α : Type} [DecidableEq α] (seen : List α) : List α → List α
  | [] => []
  | x :: xs => if x ∈ seen then dedupFrom seen xs else x :: dedupFrom (x :: seen) xs

theorem mem_dedupFrom {α : Type} [DecidableEq α] (seen l : List α) (a : α) :
    a ∈ dedupFrom seen l ↔ a ∈ l ∧ a ∉ seen := by
  induction l generalizing seen with
  | nil => simp [dedupFrom]
  | cons x xs ih =>
    unfold dedupFrom
    by_cases hx : x ∈ seen
    · simp only [hx, ↓reduceIte, ih, List.mem_cons]
      constructor
      · rintro ⟨h1, h2⟩
        exact ⟨Or.inr h1, h2⟩
      · rintro ⟨h1 | h1, h2⟩
        · subst h1
          exact absurd hx h2
        · exact ⟨h1, h2⟩
    · simp only [hx, ↓reduceIte, List.mem_cons, ih]
      constructor
      · rintro (h | ⟨h1, h2⟩)
        · subst h
          exact ⟨Or.inl rfl, hx⟩
        · exact ⟨Or.inr h1, fun h => h2 (Or.inr h)⟩
      · rintro ⟨h1 | h1, h2⟩
        · exact Or.inl h1
        · by_cases hax : a = x
          · exact Or.inl hax
          · exact Or.inr ⟨h1, fun h => h.elim hax h2⟩

theorem dedupFrom_nodup {α : Type} [DecidableEq α] (seen l : List α) :
    (dedupFrom seen l).Nodup := by
  induction l generalizing seen with
  | nil => simp [dedupFrom]
  | cons x xs ih =>
    unfold dedupFrom
    split
    · exact ih seen
    · refine List.nodup_cons.mpr ⟨?_, ih _⟩
      intro h
      exact ((mem_dedupFrom _ _ _).mp h).2 (by simp)

theorem dedupFrom_of_nodup {α : Type} [DecidableEq α] (seen l : List α) (h : l.Nodup)
    (hs : ∀ a ∈ l, a ∉ seen) : dedupFrom seen l = l := by
  induction l generalizing seen with
  | nil => rfl
  | cons x xs ih =>
    obtain ⟨hx, hxs⟩ := List.nodup_cons.mp h
    unfold dedupFrom
    have hnot : x ∉ seen := hs x (by simp)
    simp only [hnot, ↓reduceIte]
    congr 1
    refine ih (x :: seen) hxs fun a ha hin => ?_
    rcases List.mem_cons.mp hin with rfl | hin
    · exact hx ha
    · exact hs a (by simp [ha]) hin

/-- Rust: `Json::from_body` once `validate` found errors: each error is
located in the body as sent (`locate`, the body's own key `"body"` left
out), then identical errors are reported once. -/
def fromBody (v : Value) (errors : List (Loc × Kind)) : List (Loc × Kind) :=
  dedupFrom [] (errors.map fun e => ((locate v e.1).1, e.2))

/-- No error is reported twice once located. -/
theorem fromBody_nodup (v : Value) (errors : List (Loc × Kind)) :
    (fromBody v errors).Nodup :=
  dedupFrom_nodup _ _

/-- Every error `validate` found is reported, at its located place. -/
theorem fromBody_complete (v : Value) (errors : List (Loc × Kind)) (e : Loc × Kind)
    (he : e ∈ errors) : ((locate v e.1).1, e.2) ∈ fromBody v errors := by
  refine (mem_dedupFrom _ _ _).mpr ⟨List.mem_map.mpr ⟨e, he, rfl⟩, by simp⟩

/-- Every error reported is one `validate` found, located. -/
theorem fromBody_sound (v : Value) (errors : List (Loc × Kind)) (d : Loc × Kind)
    (hd : d ∈ fromBody v errors) : ∃ e ∈ errors, d = ((locate v e.1).1, e.2) := by
  obtain ⟨e, he, rfl⟩ := List.mem_map.mp ((mem_dedupFrom _ _ _).mp hd).1
  exact ⟨e, he, rfl⟩

/-- C6 for a body that matches its type: locating changes nothing, so the
errors reported are exactly those `validate` found, in its order. -/
theorem fromBody_validate (n : Node) (hd : n.distinct) :
    fromBody n.toJson (n.validate []) = n.validate [] := by
  unfold fromBody
  have hkeep : ∀ e ∈ n.validate [], ((locate n.toJson e.1).1, e.2) = e := by
    intro e he
    rw [validate_eq_leaves] at he
    obtain ⟨x, hx, he⟩ := List.mem_flatMap.mp he
    simp only [report, List.mem_map] at he
    obtain ⟨_, _, rfl⟩ := he
    rw [locate_of_resolves _ _ _ (leaves_resolve n hd x hx)]
  rw [List.map_congr_left hkeep, List.map_id']
  exact dedupFrom_of_nodup _ _ (validate_nodup n hd []) (by simp)

/-! ## Test vectors, shared with `crates/fastapi-rust/tests/constraints.rs` -/

/-- `every_violated_constraint_is_reported_once_even_on_the_same_side`:
`le(10).lt(5)`, value 20: both, `le` first; value 7: only `lt`. -/
example :
    violations ⟨none, none, some 5, some 10, none, none⟩ (.integer 20) = [.le, .lt] ∧
      violations ⟨none, none, some 5, some 10, none, none⟩ (.integer 7) = [.lt] := by
  decide

/-- `an_empty_or_inapplicable_constraint_set_is_refused_when_the_app_is_built`:
`gt(5).lt(3)` and `gt(1).lt(2)` on an `i32`, `ge(300)` on a `u8`. -/
example :
    satisfiable ⟨some 5, none, some 3, none, none, none⟩ (some (-2147483648)) (some 2147483647)
        = false ∧
      satisfiable ⟨some 1, none, some 2, none, none, none⟩ (some (-2147483648)) (some 2147483647)
        = false ∧
      satisfiable ⟨none, some 300, none, none, none, none⟩ (some 0) (some 255) = false := by
  decide

end FastapiRustProofs.Constraints
