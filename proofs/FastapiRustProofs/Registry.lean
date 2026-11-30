import FastapiRustProofs.PathTemplate

/-!
# Route registry (critical algorithm C2)

A model of `crates/fastapi-rust/src/registry.rs`. Each Rust function has a Lean
function of the same role, written to follow it step by step:

| Rust                                    | Lean            |
|-----------------------------------------|-----------------|
| `Method` (declaration order)            | `Method`, `Method.index` |
| `same_shape(a, b)`                      | `shape a = shape b` |
| the checking loop of `register`         | `check`         |
| the `<` on `(text, method)` tuples      | `keyLt`         |
| `position(..)` + `Vec::insert`          | `insertSorted`  |
| `RouteRegistry::register`               | `register`      |
| `RouteRegistry::routes`                 | the list itself |

`register` returns the registry after the call together with the error, if
any, because the Rust method takes `&mut self`: the registry it leaves behind
is observable even when it returns `Err`.

Rust sorts paths by comparing `&str` values byte by byte. The model compares
characters by code point (`textLt`). Both orders agree, because UTF-8 keeps
code point order; and parsed templates only hold ASCII.

Theorems: `register_unique`, `register_error_unchanged`,
`routes_order_independent`. Each one has a property test of the same name in
`crates/fastapi-rust/tests/registry.rs`.
-/

namespace FastapiRustProofs.Registry

open FastapiRustProofs.PathTemplate

/-- Rust: `Method`, whose derived order follows the declaration order. -/
inductive Method where
  | get | put | post | delete | patch
  deriving DecidableEq, Repr

def Method.index : Method → Nat
  | .get => 0
  | .put => 1
  | .post => 2
  | .delete => 3
  | .patch => 4

theorem Method.index_injective {a b : Method} (h : a.index = b.index) : a = b := by
  cases a <;> cases b <;> simp_all [Method.index]

/-- One registered route. -/
structure Route where
  template : List Segment
  method : Method
  deriving DecidableEq, Repr

/-- A segment with its parameter name erased. -/
def shapeOf : Segment → Option (List Char)
  | .literal text => some text
  | .param _ => none

/-- A template with its parameter names erased. Rust's `same_shape(a, b)` is
`shape a = shape b`. -/
def shape (t : List Segment) : List (Option (List Char)) := t.map shapeOf

/-- Rust: `RegistryError`. -/
inductive RegistryError where
  | duplicateRoute (method : Method) (path : List Char)
  | conflictingParamNames (path : List Char) (existing : List Char)
  deriving DecidableEq, Repr

/-- Rust: the loop at the start of `register`, which compares the new route
with every registered one before anything changes. -/
def check (r : Route) : List Route → Option RegistryError
  | [] => none
  | e :: es =>
    if shape e.template = shape r.template then
      if e.template ≠ r.template then
        some (.conflictingParamNames (print r.template) (print e.template))
      else if e.method = r.method then some (.duplicateRoute r.method (print e.template))
      else check r es
    else check r es

/-- Text order, comparing characters by code point. -/
def textLt : List Char → List Char → Bool
  | [], [] => false
  | [], _ :: _ => true
  | _ :: _, [] => false
  | a :: as, b :: bs =>
    if a.toNat < b.toNat then true
    else if a.toNat = b.toNat then textLt as bs
    else false

/-- Rust: `(text, method) < (route.text, route.method)`: path text first,
then method order. -/
def keyLt (a b : Route) : Bool :=
  if textLt (print a.template) (print b.template) then true
  else if print a.template = print b.template then decide (a.method.index < b.method.index)
  else false

/-- Rust: `position(|route| new < route)` followed by `Vec::insert`. -/
def insertSorted (r : Route) : List Route → List Route
  | [] => [r]
  | e :: es => if keyLt r e then r :: e :: es else e :: insertSorted r es

/-- Rust: `RouteRegistry::register`. Returns the registry after the call and
the error, if any. -/
def register (reg : List Route) (r : Route) : List Route × Option RegistryError :=
  match check r reg with
  | some err => (reg, some err)
  | none => (insertSorted r reg, none)

/-- Registers routes one by one, stopping at the first error. -/
def registerAll (reg : List Route) : List Route → Except RegistryError (List Route)
  | [] => .ok reg
  | r :: rs =>
    match check r reg with
    | some err => .error err
    | none => registerAll (register reg r).1 rs

/-- The registries a program can reach: start empty, call `register` any
number of times, whether each call succeeds or not. -/
inductive Reachable : List Route → Prop where
  | empty : Reachable []
  | step {reg : List Route} (r : Route) : Reachable reg → Reachable (register reg r).1

/-- Two routes the registry does not allow together: the same shape, and
either other parameter names or the same method. -/
def Conflict (a b : Route) : Prop :=
  shape a.template = shape b.template ∧ (a.template ≠ b.template ∨ a.method = b.method)

/-! ## Facts about the order -/

theorem textLt_irrefl (a : List Char) : textLt a a = false := by
  induction a with
  | nil => rfl
  | cons c cs ih => simp [textLt, ih]

theorem textLt_trans {a b c : List Char} (hab : textLt a b = true) (hbc : textLt b c = true) :
    textLt a c = true := by
  induction a generalizing b c with
  | nil =>
    cases b with
    | nil => simp [textLt] at hab
    | cons _ _ =>
      cases c with
      | nil => simp [textLt] at hbc
      | cons _ _ => rfl
  | cons x xs ih =>
    cases b with
    | nil => simp [textLt] at hab
    | cons y ys =>
      cases c with
      | nil => simp [textLt] at hbc
      | cons z zs =>
        simp only [textLt] at hab hbc ⊢
        by_cases hxy : x.toNat < y.toNat
        · by_cases hyz : y.toNat < z.toNat
          · simp [show x.toNat < z.toNat by omega]
          · by_cases hyz' : y.toNat = z.toNat
            · simp [show x.toNat < z.toNat by omega]
            · simp [hyz, hyz'] at hbc
        · by_cases hxy' : x.toNat = y.toNat
          · have hab' : textLt xs ys = true := by simpa [hxy'] using hab
            by_cases hyz : y.toNat < z.toNat
            · simp [show x.toNat < z.toNat by omega]
            · by_cases hyz' : y.toNat = z.toNat
              · have hbc' : textLt ys zs = true := by simpa [hyz'] using hbc
                have hxz : x.toNat = z.toNat := by omega
                simp [hxz, ih hab' hbc']
              · simp [hyz, hyz'] at hbc
          · simp [hxy, hxy'] at hab

theorem textLt_asymm {a b : List Char} (hab : textLt a b = true) : textLt b a = false := by
  cases h : textLt b a
  · rfl
  · have := textLt_trans hab h
    simp [textLt_irrefl] at this

theorem textLt_total {a b : List Char} (hne : a ≠ b) : textLt a b = true ∨ textLt b a = true := by
  induction a generalizing b with
  | nil =>
    cases b with
    | nil => contradiction
    | cons _ _ => exact Or.inl rfl
  | cons x xs ih =>
    cases b with
    | nil => exact Or.inr rfl
    | cons y ys =>
      simp only [textLt]
      by_cases hxy : x.toNat < y.toNat
      · simp [hxy]
      · by_cases hyx : y.toNat < x.toNat
        · simp [hyx]
        · have heq : x.toNat = y.toNat := by omega
          have hxy' : x = y := Char.toNat_inj.mp heq
          subst hxy'
          have hxs : xs ≠ ys := fun h => hne (h ▸ rfl)
          simp [ih hxs]

theorem keyLt_iff {a b : Route} :
    keyLt a b = true ↔
      textLt (print a.template) (print b.template) = true ∨
        (print a.template = print b.template ∧ a.method.index < b.method.index) := by
  unfold keyLt
  split
  · simp_all
  · split <;> simp_all

theorem keyLt_trans {a b c : Route} (hab : keyLt a b = true) (hbc : keyLt b c = true) :
    keyLt a c = true := by
  rw [keyLt_iff] at *
  rcases hab with hab | ⟨hab, hiab⟩ <;> rcases hbc with hbc | ⟨hbc, hibc⟩
  · exact Or.inl (textLt_trans hab hbc)
  · exact Or.inl (hbc ▸ hab)
  · exact Or.inl (hab ▸ hbc)
  · exact Or.inr ⟨hab.trans hbc, by omega⟩

theorem keyLt_irrefl (a : Route) : keyLt a a = false := by
  cases h : keyLt a a
  · rfl
  · rw [keyLt_iff] at h
    rcases h with h | ⟨-, h⟩
    · simp [textLt_irrefl] at h
    · omega

theorem keyLt_asymm {a b : Route} (hab : keyLt a b = true) : keyLt b a = false := by
  cases h : keyLt b a
  · rfl
  · have := keyLt_trans hab h
    simp [keyLt_irrefl] at this

/-! ## Facts about `check`, `insertSorted` and conflicts -/

theorem Conflict.symm {a b : Route} (h : Conflict a b) : Conflict b a := by
  obtain ⟨hs, ht | hm⟩ := h
  · exact ⟨hs.symm, Or.inl (Ne.symm ht)⟩
  · exact ⟨hs.symm, Or.inr hm.symm⟩

theorem check_eq_none_iff {r : Route} {reg : List Route} :
    check r reg = none ↔ ∀ e ∈ reg, ¬Conflict e r := by
  induction reg with
  | nil => simp [check]
  | cons e es ih =>
    simp only [check, List.mem_cons, forall_eq_or_imp]
    by_cases hs : shape e.template = shape r.template
    · by_cases ht : e.template = r.template
      · by_cases hm : e.method = r.method
        · simp [ht, hm, Conflict]
        · simp [ht, hm, Conflict, ih]
      · simp [hs, ht, Conflict]
    · simp [hs, Conflict, ih]

theorem mem_insertSorted {x r : Route} {l : List Route} :
    x ∈ insertSorted r l ↔ x = r ∨ x ∈ l := by
  induction l with
  | nil => simp [insertSorted]
  | cons e es ih =>
    simp only [insertSorted]
    split
    · simp
    · simp only [List.mem_cons, ih]
      constructor
      · rintro (h | h | h) <;> simp [h]
      · rintro (h | h | h) <;> simp [h]

theorem pairwise_insertSorted {R : Route → Route → Prop} {r : Route} {l : List Route}
    (hl : l.Pairwise R) (hr : ∀ e ∈ l, R r e ∧ R e r) : (insertSorted r l).Pairwise R := by
  induction l with
  | nil => simp [insertSorted]
  | cons e es ih =>
    rw [List.pairwise_cons] at hl
    simp only [insertSorted]
    split
    · refine List.pairwise_cons.mpr ⟨fun x hx => (hr x hx).1, List.pairwise_cons.mpr hl⟩
    · refine List.pairwise_cons.mpr ⟨fun x hx => ?_, ih hl.2 (fun x hx => hr x (List.mem_cons_of_mem _ hx))⟩
      rcases mem_insertSorted.mp hx with rfl | hx
      · exact (hr e List.mem_cons_self).2
      · exact hl.1 x hx

/-- Inserting two routes with different keys in either order gives the same
list. -/
theorem insertSorted_comm_of_lt {a b : Route} (hab : keyLt a b = true) (l : List Route) :
    insertSorted a (insertSorted b l) = insertSorted b (insertSorted a l) := by
  have hba := keyLt_asymm hab
  induction l with
  | nil => simp [insertSorted, hab, hba]
  | cons e es ih =>
    by_cases hbe : keyLt b e = true
    · have hae := keyLt_trans hab hbe
      simp [insertSorted, hbe, hae, hab, hba]
    · by_cases hae : keyLt a e = true
      · simp [insertSorted, hbe, hae, hba]
      · simp [insertSorted, hbe, hae, ih]

theorem insertSorted_comm {a b : Route} (h : keyLt a b = true ∨ keyLt b a = true) (l : List Route) :
    insertSorted a (insertSorted b l) = insertSorted b (insertSorted a l) := by
  rcases h with h | h
  · exact insertSorted_comm_of_lt h l
  · exact (insertSorted_comm_of_lt h l).symm

/-! ## Registering a list -/

/-- What `registerAll` builds when nothing fails. -/
def insertAll (reg : List Route) : List Route → List Route
  | [] => reg
  | r :: rs => insertAll (insertSorted r reg) rs

theorem registerAll_eq_ok {reg l out : List Route} (h : registerAll reg l = .ok out) :
    (∀ r ∈ l, ∀ e ∈ reg, ¬Conflict e r) ∧ l.Pairwise (fun a b => ¬Conflict a b) ∧
      out = insertAll reg l := by
  induction l generalizing reg with
  | nil =>
    simp only [registerAll, Except.ok.injEq] at h
    simp [insertAll, h]
  | cons r rs ih =>
    simp only [registerAll] at h
    split at h
    · simp at h
    · next hc =>
      simp only [register, hc] at h
      obtain ⟨hA, hP, hout⟩ := ih h
      refine ⟨?_, ?_, hout⟩
      · intro x hx e he
        rcases List.mem_cons.mp hx with rfl | hx
        · exact check_eq_none_iff.mp hc e he
        · exact hA x hx e (mem_insertSorted.mpr (Or.inr he))
      · exact List.pairwise_cons.mpr
          ⟨fun x hx => hA x hx r (mem_insertSorted.mpr (Or.inl rfl)), hP⟩

theorem registerAll_of_noConflict {reg l : List Route}
    (hA : ∀ r ∈ l, ∀ e ∈ reg, ¬Conflict e r) (hP : l.Pairwise (fun a b => ¬Conflict a b)) :
    registerAll reg l = .ok (insertAll reg l) := by
  induction l generalizing reg with
  | nil => rfl
  | cons r rs ih =>
    rw [List.pairwise_cons] at hP
    have hc : check r reg = none := check_eq_none_iff.mpr (hA r List.mem_cons_self)
    simp only [registerAll, hc, register, insertAll]
    apply ih _ hP.2
    intro x hx e he
    rcases mem_insertSorted.mp he with rfl | he
    · exact hP.1 x hx
    · exact hA x (List.mem_cons_of_mem _ hx) e he

/-- Routes with distinct keys can be inserted in any order. -/
theorem insertAll_perm {l l' : List Route} (hp : l.Perm l') :
    ∀ reg, l.Pairwise (fun a b => keyLt a b = true ∨ keyLt b a = true) →
      insertAll reg l = insertAll reg l' := by
  induction hp with
  | nil => intro reg _; rfl
  | cons x _ ih =>
    intro reg hP
    exact ih _ (List.pairwise_cons.mp hP).2
  | swap x y l =>
    intro reg hP
    have hyx := (List.pairwise_cons.mp hP).1 x List.mem_cons_self
    simp only [insertAll]
    rw [insertSorted_comm hyx]
  | trans h₁ _ ih₁ ih₂ =>
    intro reg hP
    rw [ih₁ reg hP, ih₂ reg (hP.perm h₁ (fun h => Or.symm h))]

/-- Two parsed templates that do not conflict have different keys. -/
theorem keyLt_total_of_not_conflict {a b : Route} (hwa : WellFormed a.template)
    (hwb : WellFormed b.template) (h : ¬Conflict a b) : keyLt a b = true ∨ keyLt b a = true := by
  simp only [keyLt_iff]
  by_cases ht : print a.template = print b.template
  · have hsame : a.template = b.template := print_injective hwa hwb ht
    have hm : a.method ≠ b.method := fun hm => h ⟨congrArg shape hsame, Or.inr hm⟩
    have hi : a.method.index ≠ b.method.index := fun hi => hm (Method.index_injective hi)
    by_cases hlt : a.method.index < b.method.index
    · exact Or.inl (Or.inr ⟨ht, hlt⟩)
    · exact Or.inr (Or.inr ⟨ht.symm, by omega⟩)
  · rcases textLt_total ht with hlt | hlt
    · exact Or.inl (Or.inl hlt)
    · exact Or.inr (Or.inl hlt)

/-! ## Theorems -/

/-- In any registry a program can reach, no two entries share a method and a
shape. -/
theorem register_unique {reg : List Route} (h : Reachable reg) :
    reg.Pairwise (fun a b => ¬(a.method = b.method ∧ shape a.template = shape b.template)) := by
  have hno : reg.Pairwise (fun a b => ¬Conflict a b) := by
    induction h with
    | empty => exact List.Pairwise.nil
    | step r _ ih =>
      rename_i reg
      unfold register
      split
      · exact ih
      · next hc =>
        apply pairwise_insertSorted ih
        intro e he
        have hne := check_eq_none_iff.mp hc e he
        exact ⟨fun hcon => hne hcon.symm, hne⟩
  exact hno.imp (fun hne ⟨hm, hs⟩ => hne ⟨hs, Or.inr hm⟩)

/-- A failed `register` returns the registry it was given. -/
theorem register_error_unchanged {reg : List Route} {r : Route} {err : RegistryError}
    (h : (register reg r).2 = some err) : (register reg r).1 = reg := by
  unfold register at *
  split
  · rfl
  · next hc => simp [hc] at h

/-- If registering a list of parsed routes one by one never fails, registering
any permutation of it never fails either and yields the same listing. (That the
listing is sorted is not proven here; the Rust tests check it.)
"Parsed" is what Rust's `PathTemplate` type guarantees: `parse` is its only
constructor. -/
theorem routes_order_independent {l l' reg : List Route}
    (hparsed : ∀ r ∈ l, ∃ s, parse s = .ok r.template) (hp : l.Perm l')
    (h : registerAll [] l = .ok reg) : registerAll [] l' = .ok reg := by
  obtain ⟨-, hP, rfl⟩ := registerAll_eq_ok h
  have hwf : ∀ r ∈ l, WellFormed r.template := by
    intro r hr
    obtain ⟨s, hs⟩ := hparsed r hr
    exact parse_wellFormed hs
  have hP' : l'.Pairwise (fun a b => ¬Conflict a b) :=
    hP.perm hp (fun hne hcon => hne hcon.symm)
  rw [registerAll_of_noConflict (by simp) hP']
  have hD : l.Pairwise (fun a b => keyLt a b = true ∨ keyLt b a = true) :=
    hP.imp_of_mem (fun ha hb hne => keyLt_total_of_not_conflict (hwf _ ha) (hwf _ hb) hne)
  rw [insertAll_perm hp [] hD]

/-! ## Shared vectors

The same examples are unit tests in `crates/fastapi-rust/tests/registry.rs`. -/

/-- The template of a text that parses (empty otherwise; only used on valid
examples below). -/
def template (s : String) : List Segment :=
  match parse s.toList with
  | .ok t => t
  | .error _ => []

def route (m : Method) (s : String) : Route := ⟨template s, m⟩

def texts (out : Except RegistryError (List Route)) : Except RegistryError (List (String × Method)) :=
  out.map (·.map fun r => (String.ofList (print r.template), r.method))

-- The same path with different methods is allowed, listed in method order.
#guard texts (registerAll [] [route .post "/items", route .get "/items"]) ==
  .ok [("/items", .get), ("/items", .post)]
-- The same method and path twice is a duplicate.
#guard registerAll [] [route .get "/items", route .get "/items"] ==
  .error (.duplicateRoute .get "/items".toList)
-- The same shape with other parameter names conflicts, under any method.
#guard registerAll [] [route .get "/items/{id}", route .delete "/items/{item_id}"] ==
  .error (.conflictingParamNames "/items/{item_id}".toList "/items/{id}".toList)
-- A parameter and a literal at the same place are different shapes.
#guard (registerAll [] [route .get "/items/{id}", route .get "/items/all"]).toBool
-- Sorted by path text, then by method.
#guard texts (registerAll []
    [route .get "/b", route .patch "/a", route .get "/a/{id}", route .get "/a/b", route .get "/a"]) ==
  .ok [("/a", .get), ("/a", .patch), ("/a/b", .get), ("/a/{id}", .get), ("/b", .get)]

end FastapiRustProofs.Registry
