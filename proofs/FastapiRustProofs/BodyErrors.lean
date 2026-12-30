import FastapiRustProofs.ErrorLoc

/-!
# The errors of a JSON body (critical algorithm C9)

A model of the walk of `crates/fastapi-rust/src/body_errors.rs`:

| Rust                                              | Lean            |
|---------------------------------------------------|-----------------|
| `serde_json::Value`                               | `ErrorLoc.Value` |
| `JsonSchema`, unwrapped (`Unwrapped`)             | `Schema`        |
| `ObjectSchema`                                    | `Props`         |
| `Walk::value`                                     | `walk`          |
| the loop over an array                            | `walkItems`     |
| `Walk::object`                                    | `walkProps`     |
| `ErrorDetail` (`loc` inside the body, `input`)    | `Err`           |
| `truncate(MAX_ERRORS)`                            | `List.take`     |

A scalar schema is `leaf ok`, where `ok` says whether a value has the type,
its range and its constraints: `type_error`, `check_json` and `range_error`
in Rust report nothing exactly when it does. That the constraints are checked
right is C4 and C5 (`Constraints.lean`). Which of the errors of a leaf is
reported, and with which words, is not modelled: a leaf that fails has one
error here and one or more in Rust, at the same location.

An enum (`JsonSchema::StringEnum`) is the leaf `oneOf values`, and
`oneOf_nil_iff` says that it accepts exactly the texts it lists.

References are resolved before the walk. A Rust schema may be recursive,
but the walk only goes as deep as the body, so for one body it is the walk of
a finite unfolding of the schema.

`conforms` is written from the meaning of the JSON Schema keywords (`type`,
`properties`, `required`, `items`, `anyOf` with `null`), not from the code.

Theorems: `walk_nil_iff_conforms`, `walk_loc_real`, `capped_nil_iff` and
`oneOf_nil_iff`, with
property tests of the same names in `crates/fastapi-rust/src/body_errors.rs`.
-/

namespace FastapiRustProofs.BodyErrors

open FastapiRustProofs.ErrorLoc

mutual
/-- Rust: a `JsonSchema`, with references resolved. -/
inductive Schema where
  | any
  | leaf (ok : Value → Bool)
  | nullable (inner : Schema)
  | array (items : Schema)
  | object (props : Props)

/-- Rust: the properties of an `ObjectSchema`: name, required, schema. -/
inductive Props where
  | nil
  | cons (name : String) (required : Bool) (schema : Schema) (rest : Props)
end

/-- Rust: an `ErrorDetail`; `missing` tells the `missing` type apart. -/
structure Err where
  loc : Loc
  input : Value
  missing : Bool

/-- The error seen from one level up. -/
def Err.within (s : Seg) (e : Err) : Err := { e with loc := s :: e.loc }

mutual
/-- Rust: `Walk::value`. -/
def walk : Schema → Value → List Err
  | .any, _ => []
  | .leaf ok, v => if ok v then [] else [⟨[], v, false⟩]
  | .nullable inner, v => match v with
    | .null => []
    | v => walk inner v
  | .array items, v => match v with
    | .array values => walkItems items values 0
    | v => [⟨[], v, false⟩]
  | .object props, v => match v with
    | .object fields => walkProps props fields
    | v => [⟨[], v, false⟩]

/-- Rust: the loop over the items of an array, from position `i`. -/
def walkItems (schema : Schema) : List Value → Nat → List Err
  | [], _ => []
  | v :: vs, i => (walk schema v).map (Err.within (.index i)) ++ walkItems schema vs (i + 1)

/-- Rust: `Walk::object`. -/
def walkProps : Props → List (String × Value) → List Err
  | .nil, _ => []
  | .cons name required schema rest, fields =>
    (match lookup name fields with
      | some v => (walk schema v).map (Err.within (.key name))
      | none => if required then [⟨[.key name], .object fields, true⟩] else [])
    ++ walkProps rest fields
end

mutual
/-- What the published JSON Schema means. -/
def conforms : Schema → Value → Prop
  | .any, _ => True
  | .leaf ok, v => ok v = true
  | .nullable inner, v => v = .null ∨ conforms inner v
  | .array items, v => ∃ values, v = .array values ∧ ∀ w ∈ values, conforms items w
  | .object props, v => ∃ fields, v = .object fields ∧ conformsProps props fields

/-- `required` and `properties`, for each property. -/
def conformsProps : Props → List (String × Value) → Prop
  | .nil, _ => True
  | .cons name required schema rest, fields =>
    (required = true → (lookup name fields).isSome = true) ∧
    (∀ v, lookup name fields = some v → conforms schema v) ∧
    conformsProps rest fields
end

/-! ## An error exactly when the body does not conform -/

theorem walkItems_nil_iff (schema : Schema) (h : ∀ v, walk schema v = [] ↔ conforms schema v)
    (values : List Value) (i : Nat) :
    walkItems schema values i = [] ↔ ∀ w ∈ values, conforms schema w := by
  induction values generalizing i with
  | nil => simp [walkItems]
  | cons v vs ih => simp [walkItems, ih, h]

mutual
/-- The walk reports no error exactly when the body conforms to the schema:
nothing wrong is missed, and nothing right is reported. -/
theorem walk_nil_iff_conforms : (schema : Schema) → (v : Value) →
    (walk schema v = [] ↔ conforms schema v)
  | .any, _ => by simp [walk, conforms]
  | .leaf ok, v => by
    simp only [walk, conforms]
    split <;> simp_all
  | .nullable inner, v => by
    have ih := walk_nil_iff_conforms inner v
    cases v <;> simp_all [walk, conforms]
  | .array items, v => by
    have ih := walkItems_nil_iff items (walk_nil_iff_conforms items)
    cases v <;> simp [walk, conforms, ih]
  | .object props, v => by
    cases v with
    | object fields => simp [walk, conforms, walkProps_nil_iff props fields]
    | _ => simp [walk, conforms]

theorem walkProps_nil_iff : (props : Props) → (fields : List (String × Value)) →
    (walkProps props fields = [] ↔ conformsProps props fields)
  | .nil, _ => by simp [walkProps, conformsProps]
  | .cons name required schema rest, fields => by
    have ih := walk_nil_iff_conforms schema
    have ihr := walkProps_nil_iff rest fields
    simp only [walkProps, conformsProps, List.append_eq_nil_iff, ihr]
    cases hl : lookup name fields with
    | some v => simp [ih]
    | none => cases required <;> simp
end

/-! ## Every location is real -/

/-- The location leads to the input; or, for a `missing` field, all of it but
its last step leads to the input, an object without that key. -/
def Real (v : Value) (e : Err) : Prop :=
  (e.missing = false ∧ resolve v e.loc = some e.input) ∨
  (e.missing = true ∧ ∃ p k fields, e.loc = p ++ [.key k] ∧ e.input = .object fields ∧
    resolve v p = some (.object fields) ∧ lookup k fields = none)

theorem Real.within {v w : Value} {s : Seg} {e : Err} (hs : step v s = some w)
    (h : Real w e) : Real v (e.within s) := by
  rcases h with ⟨hm, hr⟩ | ⟨hm, p, k, fields, hl, hi, hr, hk⟩
  · exact Or.inl ⟨hm, by simp [Err.within, resolve, hs, hr]⟩
  · exact Or.inr ⟨hm, s :: p, k, fields, by simp [Err.within, hl], hi,
      by simp [resolve, hs, hr], hk⟩

theorem walkItems_real (schema : Schema) (h : ∀ v, ∀ e ∈ walk schema v, Real v e)
    (before values : List Value) :
    ∀ e ∈ walkItems schema values before.length, Real (.array (before ++ values)) e := by
  induction values generalizing before with
  | nil => simp [walkItems]
  | cons v vs ih =>
    intro e he
    simp only [walkItems, List.mem_append, List.mem_map] at he
    rcases he with ⟨inner, hin, rfl⟩ | hrest
    · exact Real.within (w := v) (by simp [step]) (h v inner hin)
    · have := ih (before ++ [v]) e (by simpa using hrest)
      simpa using this

mutual
/-- Every reported location is a real place of the body, with the value that
is there as input. -/
theorem walk_loc_real : (schema : Schema) → (v : Value) → ∀ e ∈ walk schema v, Real v e
  | .any, _ => by simp [walk]
  | .leaf ok, v => by
    intro e he
    simp only [walk] at he
    split at he
    · simp at he
    · simp only [List.mem_singleton] at he
      subst he
      exact Or.inl ⟨rfl, rfl⟩
  | .nullable inner, v => by
    have ih := walk_loc_real inner v
    cases v <;> simp_all [walk]
  | .array items, v => by
    intro e he
    cases v with
    | array values =>
      simp only [walk] at he
      exact walkItems_real items (walk_loc_real items) [] values e he
    | _ =>
      simp only [walk, List.mem_singleton] at he
      subst he
      exact Or.inl ⟨rfl, rfl⟩
  | .object props, v => by
    intro e he
    cases v with
    | object fields =>
      simp only [walk] at he
      exact walkProps_real props fields e he
    | _ =>
      simp only [walk, List.mem_singleton] at he
      subst he
      exact Or.inl ⟨rfl, rfl⟩

theorem walkProps_real : (props : Props) → (fields : List (String × Value)) →
    ∀ e ∈ walkProps props fields, Real (.object fields) e
  | .nil, _ => by simp [walkProps]
  | .cons name required schema rest, fields => by
    intro e he
    have ih := walk_loc_real schema
    simp only [walkProps, List.mem_append] at he
    rcases he with hhead | hrest
    · cases hl : lookup name fields with
      | some v =>
        simp only [hl, List.mem_map] at hhead
        obtain ⟨inner, hin, rfl⟩ := hhead
        exact Real.within (w := v) (by simp [step, hl]) (ih v inner hin)
      | none =>
        simp only [hl] at hhead
        cases required with
        | false => simp at hhead
        | true =>
          simp only [ite_true, List.mem_singleton] at hhead
          subst hhead
          exact Or.inr ⟨rfl, [], name, fields, rfl, rfl, rfl, hl⟩
    · exact walkProps_real rest fields e hrest
end

/-! ## The limit -/

/-- Keeping the first `n + 1` errors never turns a refused body into one
without errors. -/
theorem capped_nil_iff (schema : Schema) (v : Value) (n : Nat) :
    (walk schema v).take (n + 1) = [] ↔ conforms schema v := by
  rw [← walk_nil_iff_conforms]
  cases walk schema v <;> simp

/-- Rust: `JsonSchema::StringEnum`, as `type_error` reads it. A scalar is its
JSON text, so each of `values` is one of the texts, in quotes. -/
def oneOf (values : List String) : Schema :=
  .leaf fun v => match v with
    | .scalar text => values.contains text
    | _ => false

/-- An enum reports no error exactly for one of its values. -/
theorem oneOf_nil_iff (values : List String) (v : Value) :
    walk (oneOf values) v = [] ↔ ∃ text ∈ values, v = .scalar text := by
  rw [walk_nil_iff_conforms]
  cases v <;> simp [oneOf, conforms]

/-! ## A test vector, shared with `crates/fastapi-rust/tests/body_errors.rs` -/

/-- `every_missing_field_is_reported_with_the_object_as_input`. -/
example :
    (walk (.object (.cons "b" true .any (.cons "n" true .any .nil)))
      (.object [("x", .scalar "1")])).map (fun e => (e.loc, e.missing)) =
    [([.key "b"], true), ([.key "n"], true)] := by
  simp [walk, walkProps, lookup]

end FastapiRustProofs.BodyErrors
