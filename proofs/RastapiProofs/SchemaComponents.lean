/-!
# Schema component collection (critical algorithm C3)

A model of `crates/rastapi/src/definitions.rs`: how the named schemas
(`components.schemas`) of a route are gathered while its schemas are built,
how the result is checked, and how the app merges the results of its routes.

| Rust                                                     | Lean            |
|----------------------------------------------------------|-----------------|
| a type `T` with `Schema::definitions`                    | `Node`          |
| `TypeId::of::<T>()`                                      | the node's index in the graph |
| the types a program has                                  | `Graph`         |
| `Definitions::entries`: name → (`TypeId`, schema)        | `State.reserved` (name, id) and `State.defs` (name, refs) |
| `Definitions::conflicts`                                 | `State.conflicts` |
| `Definitions::define` + `schema_of` of each child        | `visit`         |
| a route's `schema_of` calls from an empty collection     | `collect`       |
| `Definitions::problems`, `finish`                        | `problems`, `finish` |
| `Definitions::conflicts_with`, `absorb`                  | `conflictsWith`, `absorb`, `merge` |

What the model abstracts away:

- A schema is reduced to the names it refers to (`refsOf`): the names of the
  child types it asked for through `schema_of` (each one renders as a
  `$ref` to the child's name), followed by `extra`, names written by hand
  with `JsonSchema::reference` without asking for a type. A child index
  outside the graph is a type that defines nothing (`String`, `u32`): it
  contributes no name. `Option<T>` and `Vec<T>` forward to `T`, so they are
  an edge to `T`, not a node.
- A node's `build` closure is the sequence "ask for every child, in order,
  then return the schema". Rust lets `build` do anything; the model covers
  the closures that do this, which is what a struct schema does.
- Rust keeps the entries in a `BTreeMap`, sorted by name, and a schema that
  is still being built as `None`. The model keeps two lists: `reserved`
  (claimed names, the map's keys) and `defs` (finished schemas, the
  entries whose schema is `Some`). The theorems are about membership, so
  the order of the lists is not modeled; Rust sorts the output by name.
- `finish` in Rust sorts and deduplicates the invalid and dangling names;
  the model lists them as found. `valid` stands for the check of a name
  against `^[a-zA-Z0-9._-]+$`.
- `absorb` in Rust inserts the other collection's entries one by one into
  the map, skipping a name already held. The other collection's names are
  unique (they are map keys), so this is the same as keeping, at once, the
  entries whose name the first collection does not hold, which is what the
  model does.

Termination: `visit` is defined by well-founded recursion, with no fuel and
no `partial`. The measure is the number of graph nodes whose name is not
claimed yet, then the length of the list of nodes left to visit. Descending
into a node's children only happens right after claiming its name, so the
first part decreases; the subtype in `visit`'s result (claimed names only
grow) is what lets Lean check that the next sibling does not go up again.
So the collection is total on every graph, cyclic ones included.

The app also checks the references an operation holds outside the named
schemas (its body's top-level `$ref`, written by `schema_of` or by hand):
Rust's `problems_with`. `collect_roots_defined` says that for root types
the collection already defines them.

Theorems: `collect_total`, `collect_no_clash`, `collect_roots_defined`,
`finish_refs_defined`, `collect_closed`, `merge_no_clash`, `merge_closed`.
`finish_refs_defined` and `collect_closed` have property tests of the same
names in `crates/rastapi/tests/definitions.rs`; the other five look at the
collection's private state, so their property tests, of the same names, are
in the `tests` module of `crates/rastapi/src/definitions.rs`.
-/

namespace RastapiProofs.SchemaComponents

/-- Rust: a type with `Schema::definitions`. -/
structure Node where
  /-- The name it defines. -/
  name : String
  /-- The types its schema asks for, in order, by index in the graph. -/
  children : List Nat
  /-- Names its schema refers to without asking for a type. -/
  extra : List String

/-- The types of a program; a node's id (Rust: its `TypeId`) is its index. -/
abbrev Graph := List Node

/-- Rust: `Definitions`. -/
structure State where
  /-- Every claimed name, with the id of the type that claimed it. -/
  reserved : List (String × Nat)
  /-- Every finished schema: its name and the names it refers to. -/
  defs : List (String × List String)
  /-- Names a second, different type tried to define. -/
  conflicts : List String

def names (st : State) : List String := st.reserved.map (·.1)

def defNames (st : State) : List String := st.defs.map (·.1)

/-- Rust: `entries.get(name)`, the type id part. -/
def lookup (s : String) : List (String × Nat) → Option Nat
  | [] => none
  | (k, v) :: rest => if k = s then some v else lookup s rest

/-- The names the schema of `n` refers to. -/
def refsOf (g : Graph) (n : Node) : List String :=
  n.children.filterMap (fun c => g[c]?.map (·.name)) ++ n.extra

/-- Rust: the `Some(_)` arm of `define`: record the clash, once. -/
def addConflict (st : State) (s : String) : State :=
  { st with conflicts := if s ∈ st.conflicts then st.conflicts else st.conflicts ++ [s] }

/-- How many nodes have a name that is not claimed yet. -/
def unclaimed (g : Graph) (st : State) : Nat :=
  (g.filter (fun n => !decide (n.name ∈ names st))).length

theorem lookup_none_iff {s : String} {l : List (String × Nat)} :
    lookup s l = none ↔ s ∉ l.map (·.1) := by
  induction l with
  | nil => simp [lookup]
  | cons p rest ih =>
    obtain ⟨k, v⟩ := p
    by_cases h : k = s
    · simp [lookup, h]
    · simp [lookup, h, ih, Ne.symm h]

theorem mem_of_lookup_some {s : String} {l : List (String × Nat)} {j : Nat}
    (h : lookup s l = some j) : s ∈ l.map (·.1) :=
  Classical.byContradiction fun hm => by rw [lookup_none_iff.mpr hm] at h; cases h

theorem length_filter_le_of_imp {α : Type} {l : List α} {p q : α → Bool}
    (h : ∀ a ∈ l, p a = true → q a = true) : (l.filter p).length ≤ (l.filter q).length := by
  induction l with
  | nil => simp
  | cons a rest ih =>
    have ih := ih (fun x hx => h x (List.mem_cons_of_mem _ hx))
    have ha := h a List.mem_cons_self
    simp only [List.filter_cons]
    cases hp : p a <;> cases hq : q a <;> simp_all <;> omega

theorem length_filter_lt_of_imp {α : Type} {l : List α} {p q : α → Bool}
    (h : ∀ a ∈ l, p a = true → q a = true) {x : α} (hx : x ∈ l) (hq : q x = true)
    (hp : p x = false) : (l.filter p).length < (l.filter q).length := by
  induction l with
  | nil => simp at hx
  | cons a rest ih =>
    have hle := length_filter_le_of_imp (fun y hy => h y (List.mem_cons_of_mem _ hy))
    have ha := h a List.mem_cons_self
    simp only [List.filter_cons]
    rcases List.mem_cons.mp hx with rfl | hx
    · simp [hp, hq]
      omega
    · have := ih (fun y hy => h y (List.mem_cons_of_mem _ hy)) hx
      cases hpa : p a <;> cases hqa : q a <;> simp_all <;> omega

theorem unclaimed_le {g : Graph} {st st' : State} (h : names st ⊆ names st') :
    unclaimed g st' ≤ unclaimed g st := by
  unfold unclaimed
  apply length_filter_le_of_imp
  intro a _ ha
  simp only [Bool.not_eq_true', decide_eq_false_iff_not] at ha ⊢
  exact fun hm => ha (h hm)

theorem unclaimed_lt {g : Graph} {st st' : State} {n : Node} (h : names st ⊆ names st')
    (hn : n ∈ g) (hout : n.name ∉ names st) (hin : n.name ∈ names st') :
    unclaimed g st' < unclaimed g st := by
  unfold unclaimed
  apply length_filter_lt_of_imp _ hn
  · simpa using hout
  · simpa using hin
  · intro a _ ha
    simp only [Bool.not_eq_true', decide_eq_false_iff_not] at ha ⊢
    exact fun hm => ha (h hm)

-- `hn` and `hl` are only used by the termination proof.
set_option linter.unusedVariables false in
/-- Rust: `Definitions::define` for each node of `todo` in turn, which is what
the `schema_of` calls of a schema do. A node outside the graph is a type that
defines nothing. A name held by the same node ends the descent (this is where
a cycle stops); a name held by another node is a conflict and the node's
schema is not built; a free name is claimed, then the node's children are
visited, then its schema is stored. The result also says that claimed names
only grow. -/
def visit (g : Graph) (st : State) : (todo : List Nat) → {st' : State // names st ⊆ names st'}
  | [] => ⟨st, fun _ h => h⟩
  | i :: rest =>
    match hn : g[i]? with
    | none =>
      let r := visit g st rest
      ⟨r.1, r.2⟩
    | some n =>
      match hl : lookup n.name st.reserved with
      | some j =>
        if j = i then
          let r := visit g st rest
          ⟨r.1, r.2⟩
        else
          let r := visit g (addConflict st n.name) rest
          ⟨r.1, r.2⟩
      | none =>
        let st1 : State := { st with reserved := (n.name, i) :: st.reserved }
        let r1 := visit g st1 n.children
        let st2 : State := { r1.1 with defs := (n.name, refsOf g n) :: r1.1.defs }
        let r2 := visit g st2 rest
        ⟨r2.1, fun x hx => r2.2 (r1.2 (List.mem_cons_of_mem _ hx))⟩
termination_by todo => (unclaimed g st, todo.length)
decreasing_by
  all_goals first
    | (apply Prod.Lex.right; simp)
    | skip
  · -- the children of a node whose name was just claimed
    apply Prod.Lex.left
    have hmem : n ∈ g := List.mem_of_getElem? hn
    have hout : n.name ∉ names st := lookup_none_iff.mp hl
    exact unclaimed_lt (fun x hx => List.mem_cons_of_mem _ hx) hmem hout List.mem_cons_self
  · -- the next sibling, after the children were visited
    apply Prod.Lex.left
    have hmem : n ∈ g := List.mem_of_getElem? hn
    have hout : n.name ∉ names st := lookup_none_iff.mp hl
    exact unclaimed_lt (fun x hx => r1.2 (List.mem_cons_of_mem _ hx)) hmem hout
      (r1.2 List.mem_cons_self)

/-- The collection of a route: its `schema_of` calls, from an empty
`Definitions`. -/
def collect (g : Graph) (roots : List Nat) : State :=
  (visit g ⟨[], [], []⟩ roots).1

/-- Rust: `SchemaError`. -/
inductive Problem where
  | conflict (name : String)
  | invalid (name : String)
  | dangling (name : String)

/-- The names finished schemas refer to that no finished schema defines. -/
def dangling (st : State) : List String :=
  (st.defs.flatMap (·.2)).filter (fun r => !decide (r ∈ defNames st))

/-- Rust: `Definitions::problems`. -/
def problems (valid : String → Bool) (st : State) : List Problem :=
  st.conflicts.map .conflict ++ ((names st).filter (fun s => !valid s)).map .invalid ++
    (dangling st).map .dangling

/-- Rust: `Definitions::finish`. -/
def finish (valid : String → Bool) (st : State) : Except (List Problem) (List (String × List String)) :=
  match problems valid st with
  | [] => .ok st.defs
  | ps => .error ps

/-- Rust: `Definitions::conflicts_with`: the names `b` gives to another id
than `a` does. -/
def conflictsWith (a b : State) : List String :=
  (b.reserved.filter (fun p => match lookup p.1 a.reserved with
    | some j => j != p.2
    | none => false)).map (·.1)

/-- Rust: `Definitions::absorb`: `a` plus the entries of `b` whose name `a`
does not hold. -/
def absorb (a b : State) : State :=
  { reserved := a.reserved ++ b.reserved.filter (fun p => (lookup p.1 a.reserved).isNone)
    defs := a.defs ++ b.defs.filter (fun d => (lookup d.1 a.reserved).isNone)
    conflicts := a.conflicts }

/-- Rust: what the app does with the collection `b` of a new route, given the
collection `a` of the routes accepted before: reject it on a conflict,
otherwise absorb it. -/
def merge (a b : State) : Except (List String) State :=
  match conflictsWith a b with
  | [] => .ok (absorb a b)
  | cs => .error cs

/-- Every claimed name is held by a node of that name. -/
def Faithful (g : Graph) (st : State) : Prop :=
  ∀ p ∈ st.reserved, ∃ n, g[p.2]? = some n ∧ n.name = p.1

/-- The state right after claiming the name of node `n` (id `i`). -/
def claim (st : State) (n : Node) (i : Nat) : State :=
  { st with reserved := (n.name, i) :: st.reserved }

/-- The state right after storing the schema of node `n`. -/
def store (g : Graph) (n : Node) (st : State) : State :=
  { st with defs := (n.name, refsOf g n) :: st.defs }

theorem visit_nil (g : Graph) (st : State) : (visit g st []).1 = st := by
  rw [visit]

theorem visit_outside {g : Graph} {st : State} {i : Nat} {rest : List Nat} (hn : g[i]? = none) :
    (visit g st (i :: rest)).1 = (visit g st rest).1 := by
  rw [visit]; split <;> simp_all

theorem visit_held {g : Graph} {st : State} {i : Nat} {rest : List Nat} {n : Node}
    (hn : g[i]? = some n) (hl : lookup n.name st.reserved = some i) :
    (visit g st (i :: rest)).1 = (visit g st rest).1 := by
  rw [visit]; split
  · simp_all
  · rename_i n' hn'
    have : n' = n := by simp_all
    subst this
    split <;> simp_all

theorem visit_conflict {g : Graph} {st : State} {i j : Nat} {rest : List Nat} {n : Node}
    (hn : g[i]? = some n) (hl : lookup n.name st.reserved = some j) (hji : j ≠ i) :
    (visit g st (i :: rest)).1 = (visit g (addConflict st n.name) rest).1 := by
  rw [visit]; split
  · simp_all
  · rename_i n' hn'
    have : n' = n := by simp_all
    subst this
    split <;> simp_all

theorem visit_new {g : Graph} {st : State} {i : Nat} {rest : List Nat} {n : Node}
    (hn : g[i]? = some n) (hl : lookup n.name st.reserved = none) :
    (visit g st (i :: rest)).1 =
      (visit g (store g n (visit g (claim st n i) n.children).1) rest).1 := by
  rw [visit]; split
  · simp_all
  · rename_i n' hn'
    have : n' = n := by simp_all
    subst this
    split
    · simp_all
    · rfl

/-- The cases of `visit` on a non-empty list, as one induction principle
stated with the equations above. -/
theorem visit_cases (g : Graph) (motive : State → List Nat → Prop)
    (nil : ∀ st, motive st [])
    (outside : ∀ st i rest, g[i]? = none → motive st rest → motive st (i :: rest))
    (held : ∀ st i rest n, g[i]? = some n → lookup n.name st.reserved = some i →
      motive st rest → motive st (i :: rest))
    (conflict : ∀ st i rest n j, g[i]? = some n → lookup n.name st.reserved = some j → j ≠ i →
      motive (addConflict st n.name) rest → motive st (i :: rest))
    (new : ∀ st i rest n, g[i]? = some n → lookup n.name st.reserved = none →
      motive (claim st n i) n.children →
      motive (store g n (visit g (claim st n i) n.children).1) rest → motive st (i :: rest))
    (st : State) (todo : List Nat) : motive st todo := by
  induction st, todo using visit.induct g with
  | case1 st => exact nil st
  | case2 st i rest hn ih => exact outside st i rest hn ih
  | case3 st rest n j hl hn ih => exact held st j rest n hn hl ih
  | case4 st i rest n hn j hl hji ih => exact conflict st i rest n j hn hl hji ih
  | case5 st i rest n hn hl _ _ _ ih1 _ _ ih2 => exact new st i rest n hn hl ih1 ih2

/-! ## What `visit` keeps -/

theorem visit_names_mono (g : Graph) (st : State) (todo : List Nat) :
    names st ⊆ names (visit g st todo).1 :=
  (visit g st todo).2

theorem visit_defs_mono (g : Graph) (st : State) (todo : List Nat) :
    st.defs ⊆ (visit g st todo).1.defs := by
  induction st, todo using visit_cases g with
  | nil st => simp [visit_nil]
  | outside st i rest hn ih => rwa [visit_outside hn]
  | held st i rest n hn hl ih => rwa [visit_held hn hl]
  | conflict st i rest n j hn hl hji ih => rw [visit_conflict hn hl hji]; exact ih
  | new st i rest n hn hl ih1 ih2 =>
    rw [visit_new hn hl]
    exact fun x hx => ih2 (List.mem_cons_of_mem _ (ih1 hx))

theorem visit_conflicts_mono (g : Graph) (st : State) (todo : List Nat) :
    st.conflicts ⊆ (visit g st todo).1.conflicts := by
  induction st, todo using visit_cases g with
  | nil st => simp [visit_nil]
  | outside st i rest hn ih => rwa [visit_outside hn]
  | held st i rest n hn hl ih => rwa [visit_held hn hl]
  | conflict st i rest n j hn hl hji ih =>
    rw [visit_conflict hn hl hji]
    refine fun x hx => ih ?_
    simp only [addConflict]
    split
    · exact hx
    · exact List.mem_append_left _ hx
  | new st i rest n hn hl ih1 ih2 =>
    rw [visit_new hn hl]
    exact fun x hx => ih2 (ih1 hx)

theorem lookup_cons_ne {s k : String} {v : Nat} {l : List (String × Nat)} (h : k ≠ s) :
    lookup s ((k, v) :: l) = lookup s l := by
  simp [lookup, h]

/-- A claimed name keeps the id it was claimed for. -/
theorem visit_lookup_mono (g : Graph) (st : State) (todo : List Nat) {s : String} {j : Nat}
    (h : lookup s st.reserved = some j) : lookup s (visit g st todo).1.reserved = some j := by
  induction st, todo using visit_cases g with
  | nil st => simpa [visit_nil] using h
  | outside st i rest hn ih => rw [visit_outside hn]; exact ih h
  | held st i rest n hn hl ih => rw [visit_held hn hl]; exact ih h
  | conflict st i rest n j' hn hl hji ih => rw [visit_conflict hn hl hji]; exact ih h
  | new st i rest n hn hl ih1 ih2 =>
    rw [visit_new hn hl]
    have hne : n.name ≠ s := by
      intro heq
      rw [heq] at hl
      simp_all
    exact ih2 (ih1 (by simpa [claim, lookup_cons_ne hne] using h))

/-- Every node of `todo` that is in the graph has its name claimed. -/
theorem visit_claims (g : Graph) (st : State) (todo : List Nat) :
    ∀ i ∈ todo, ∀ n, g[i]? = some n → n.name ∈ names (visit g st todo).1 := by
  induction st, todo using visit_cases g with
  | nil st => simp
  | outside st i rest hn ih =>
    rw [visit_outside hn]
    intro k hk m hm
    rcases List.mem_cons.mp hk with rfl | hk
    · simp_all
    · exact ih k hk m hm
  | held st i rest n hn hl ih =>
    rw [visit_held hn hl]
    intro k hk m hm
    rcases List.mem_cons.mp hk with rfl | hk
    · have : m = n := by simp_all
      subst this
      exact visit_names_mono g st rest (mem_of_lookup_some hl)
    · exact ih k hk m hm
  | conflict st i rest n j hn hl hji ih =>
    rw [visit_conflict hn hl hji]
    intro k hk m hm
    rcases List.mem_cons.mp hk with rfl | hk
    · have : m = n := by simp_all
      subst this
      exact visit_names_mono g _ rest (mem_of_lookup_some hl)
    · exact ih k hk m hm
  | new st i rest n hn hl ih1 ih2 =>
    rw [visit_new hn hl]
    intro k hk m hm
    rcases List.mem_cons.mp hk with rfl | hk
    · have : m = n := by simp_all
      subst this
      apply visit_names_mono g _ rest
      exact visit_names_mono g (claim st m k) m.children List.mem_cons_self
    · exact ih2 k hk m hm

/-- Claimed names stay unique. -/
theorem visit_nodup (g : Graph) (st : State) (todo : List Nat) (h : (names st).Nodup) :
    (names (visit g st todo).1).Nodup := by
  induction st, todo using visit_cases g with
  | nil st => simpa [visit_nil] using h
  | outside st i rest hn ih => rw [visit_outside hn]; exact ih h
  | held st i rest n hn hl ih => rw [visit_held hn hl]; exact ih h
  | conflict st i rest n j hn hl hji ih => rw [visit_conflict hn hl hji]; exact ih h
  | new st i rest n hn hl ih1 ih2 =>
    rw [visit_new hn hl]
    apply ih2
    have h1 : (names (claim st n i)).Nodup := by
      simp only [names, claim, List.map_cons, List.nodup_cons]
      exact ⟨lookup_none_iff.mp hl, h⟩
    exact ih1 h1

/-- Every claimed name is held by a node of that name. -/
theorem visit_faithful (g : Graph) (st : State) (todo : List Nat) (h : Faithful g st) :
    Faithful g (visit g st todo).1 := by
  induction st, todo using visit_cases g with
  | nil st => simpa [visit_nil] using h
  | outside st i rest hn ih => rw [visit_outside hn]; exact ih h
  | held st i rest n hn hl ih => rw [visit_held hn hl]; exact ih h
  | conflict st i rest n j hn hl hji ih => rw [visit_conflict hn hl hji]; exact ih h
  | new st i rest n hn hl ih1 ih2 =>
    rw [visit_new hn hl]
    apply ih2
    have h1 : Faithful g (claim st n i) := by
      intro p hp
      rcases List.mem_cons.mp hp with rfl | hp
      · exact ⟨n, hn, rfl⟩
      · exact h p hp
    exact ih1 h1

/-- Every node of `todo` that is in the graph is either the node held under
its name, or its name is recorded as a conflict. -/
theorem visit_held_or_conflict (g : Graph) (st : State) (todo : List Nat) :
    ∀ i ∈ todo, ∀ n, g[i]? = some n →
      lookup n.name (visit g st todo).1.reserved = some i ∨ n.name ∈ (visit g st todo).1.conflicts := by
  induction st, todo using visit_cases g with
  | nil st => simp
  | outside st i rest hn ih =>
    rw [visit_outside hn]
    intro k hk m hm
    rcases List.mem_cons.mp hk with rfl | hk
    · simp_all
    · exact ih k hk m hm
  | held st i rest n hn hl ih =>
    rw [visit_held hn hl]
    intro k hk m hm
    rcases List.mem_cons.mp hk with rfl | hk
    · have : m = n := by simp_all
      subst this
      exact Or.inl (visit_lookup_mono g st rest hl)
    · exact ih k hk m hm
  | conflict st i rest n j hn hl hji ih =>
    rw [visit_conflict hn hl hji]
    intro k hk m hm
    rcases List.mem_cons.mp hk with rfl | hk
    · have : m = n := by simp_all
      subst this
      refine Or.inr (visit_conflicts_mono g _ rest ?_)
      simp only [addConflict]
      split
      · assumption
      · exact List.mem_append_right _ List.mem_cons_self
    · exact ih k hk m hm
  | new st i rest n hn hl ih1 ih2 =>
    rw [visit_new hn hl]
    intro k hk m hm
    rcases List.mem_cons.mp hk with rfl | hk
    · have : m = n := by simp_all
      subst this
      refine Or.inl (visit_lookup_mono g _ rest ?_)
      exact visit_lookup_mono g (claim st m k) m.children (by simp [claim, lookup])
    · exact ih2 k hk m hm

/-- Every reference of a finished schema is a claimed name. -/
def Closed (st : State) : Prop := ∀ d ∈ st.defs, ∀ r ∈ d.2, r ∈ names st

/-- Without names written by hand, references stay among the claimed names. -/
theorem visit_closed (g : Graph) (hg : ∀ n ∈ g, n.extra = []) (st : State) (todo : List Nat)
    (h : Closed st) : Closed (visit g st todo).1 := by
  induction st, todo using visit_cases g with
  | nil st => simpa [visit_nil] using h
  | outside st i rest hn ih => rw [visit_outside hn]; exact ih h
  | held st i rest n hn hl ih => rw [visit_held hn hl]; exact ih h
  | conflict st i rest n j hn hl hji ih => rw [visit_conflict hn hl hji]; exact ih h
  | new st i rest n hn hl ih1 ih2 =>
    rw [visit_new hn hl]
    apply ih2
    have h1 : Closed (claim st n i) := fun d hd r hr => List.mem_cons_of_mem _ (h d hd r hr)
    have hr1 := ih1 h1
    intro d hd r hr
    rcases List.mem_cons.mp hd with rfl | hd
    · have hextra : n.extra = [] := hg n (List.mem_of_getElem? hn)
      simp only [refsOf, hextra, List.append_nil, List.mem_filterMap, Option.map_eq_some_iff] at hr
      obtain ⟨c, hc, m, hm, rfl⟩ := hr
      exact visit_claims g (claim st n i) n.children c hc m hm
    · exact hr1 d hd r hr

/-- Every name `visit` claims gets its schema stored. -/
theorem visit_completes (g : Graph) (st : State) (todo : List Nat) :
    ∀ s ∈ names (visit g st todo).1, s ∈ names st ∨ s ∈ defNames (visit g st todo).1 := by
  induction st, todo using visit_cases g with
  | nil st => intro s hs; exact Or.inl (by simpa [visit_nil] using hs)
  | outside st i rest hn ih => rw [visit_outside hn]; exact ih
  | held st i rest n hn hl ih => rw [visit_held hn hl]; exact ih
  | conflict st i rest n j hn hl hji ih => rw [visit_conflict hn hl hji]; exact ih
  | new st i rest n hn hl ih1 ih2 =>
    rw [visit_new hn hl]
    intro s hs
    have hdm := visit_defs_mono g (store g n (visit g (claim st n i) n.children).1) rest
    have hdefs : ∀ x ∈ defNames (store g n (visit g (claim st n i) n.children).1),
        x ∈ defNames (visit g (store g n (visit g (claim st n i) n.children).1) rest).1 := by
      intro x hx
      simp only [defNames, List.mem_map] at hx ⊢
      obtain ⟨d, hd, rfl⟩ := hx
      exact ⟨d, hdm hd, rfl⟩
    rcases ih2 s hs with hs | hs
    · rcases ih1 s hs with hs | hs
      · rcases List.mem_cons.mp hs with rfl | hs
        · exact Or.inr (hdefs _ (by simp [defNames, store]))
        · exact Or.inl hs
      · exact Or.inr (hdefs _ (by simp only [defNames, store, List.map_cons]; exact List.mem_cons_of_mem _ hs))
    · exact Or.inr hs

/-! ## Theorems -/

/-- The collection is total (`visit` is accepted with a decreasing measure,
on any graph, cyclic ones included) and claims the name of every root type
that defines one. -/
theorem collect_total (g : Graph) (roots : List Nat) :
    ∀ i ∈ roots, ∀ n, g[i]? = some n → n.name ∈ names (collect g roots) :=
  visit_claims g _ roots

/-- One name never holds two different types: claimed names are unique, each
is held by a type of that name, and every root type is either the one held
under its name or its name is reported as a conflict. (The same holds for the
children of every node, since they are visited by `visit` too:
`visit_held_or_conflict`.) -/
theorem collect_no_clash (g : Graph) (roots : List Nat) :
    (names (collect g roots)).Nodup ∧ Faithful g (collect g roots) ∧
      ∀ i ∈ roots, ∀ n, g[i]? = some n →
        lookup n.name (collect g roots).reserved = some i ∨ n.name ∈ (collect g roots).conflicts :=
  ⟨visit_nodup g _ roots (by simp [names]), visit_faithful g _ roots (by simp [Faithful]),
    visit_held_or_conflict g _ roots⟩

/-- The name every root type refers to (its schema is a `$ref` to it) gets a
finished schema: the references an operation holds outside the named
schemas are never dangling either. -/
theorem collect_roots_defined (g : Graph) (roots : List Nat) :
    ∀ i ∈ roots, ∀ n, g[i]? = some n → n.name ∈ defNames (collect g roots) := by
  intro i hi n hn
  rcases visit_completes g ⟨[], [], []⟩ roots n.name (collect_total g roots i hi n hn) with h | h
  · simp [names] at h
  · exact h

/-- A checked result defines every name its schemas refer to. -/
theorem finish_refs_defined {valid : String → Bool} {st : State} {defs : List (String × List String)}
    (h : finish valid st = .ok defs) : ∀ d ∈ defs, ∀ r ∈ d.2, r ∈ defs.map (·.1) := by
  unfold finish at h
  split at h
  · rename_i hp
    simp only [Except.ok.injEq] at h
    subst h
    simp only [problems, List.append_eq_nil_iff, List.map_eq_nil_iff] at hp
    have hd := hp.2
    simp only [dangling, List.filter_eq_nil_iff, Bool.not_eq_true', decide_eq_false_iff_not,
      Classical.not_not, List.mem_flatMap] at hd
    intro d hdm r hr
    exact hd r ⟨d, hdm, hr⟩
  · simp at h

/-- Without names written by hand, the collection itself leaves no reference
dangling: the check of `finish` never fires for it, cycles included. -/
theorem collect_closed (g : Graph) (hg : ∀ n ∈ g, n.extra = []) (roots : List Nat) :
    dangling (collect g roots) = [] := by
  have hc := visit_closed g hg ⟨[], [], []⟩ roots (by simp [Closed])
  have hd := visit_completes g ⟨[], [], []⟩ roots
  simp only [dangling, List.filter_eq_nil_iff, Bool.not_eq_true', decide_eq_false_iff_not,
    Classical.not_not, List.mem_flatMap]
  intro r ⟨d, hdm, hr⟩
  rcases hd r (hc d hdm r hr) with h | h
  · simp [names] at h
  · exact h

theorem lookup_append {s : String} {l₁ l₂ : List (String × Nat)} :
    lookup s (l₁ ++ l₂) = match lookup s l₁ with
      | some v => some v
      | none => lookup s l₂ := by
  induction l₁ with
  | nil => simp [lookup]
  | cons p rest ih =>
    obtain ⟨k, v⟩ := p
    by_cases h : k = s <;> simp [lookup, h, ih]

theorem lookup_of_mem {l : List (String × Nat)} (h : (l.map (·.1)).Nodup) {p : String × Nat}
    (hp : p ∈ l) : lookup p.1 l = some p.2 := by
  induction l with
  | nil => simp at hp
  | cons q rest ih =>
    obtain ⟨k, v⟩ := q
    simp only [List.map_cons, List.nodup_cons] at h
    rcases List.mem_cons.mp hp with rfl | hp
    · simp [lookup]
    · have hne : k ≠ p.1 := by
        intro heq
        exact h.1 (heq ▸ List.mem_map_of_mem hp)
      rw [lookup_cons_ne hne]
      exact ih h.2 hp

/-- The app's merge never puts two different types under one name: on
success, names stay unique and every entry of either side is found, with its
id, in the result. -/
theorem merge_no_clash {a b c : State} (ha : (names a).Nodup) (hb : (names b).Nodup)
    (h : merge a b = .ok c) :
    (names c).Nodup ∧ ∀ p ∈ a.reserved ++ b.reserved, lookup p.1 c.reserved = some p.2 := by
  unfold merge at h
  split at h
  · rename_i hcw
    simp only [Except.ok.injEq] at h
    subst h
    have hfilter : ∀ p ∈ b.reserved, ∀ j, lookup p.1 a.reserved = some j → j = p.2 := by
      intro p hp j hj
      simp only [conflictsWith, List.map_eq_nil_iff, List.filter_eq_nil_iff] at hcw
      have := hcw p hp
      rw [hj] at this
      simpa using this
    have hfb : ((b.reserved.filter (fun p => (lookup p.1 a.reserved).isNone)).map (·.1)).Nodup :=
      hb.sublist ((List.filter_sublist).map _)
    constructor
    · simp only [names, absorb, List.map_append]
      refine List.nodup_append.mpr ⟨ha, hfb, ?_⟩
      intro x hx y hy hxy
      subst hxy
      simp only [List.mem_map, List.mem_filter, Option.isNone_iff_eq_none] at hy
      obtain ⟨p, ⟨_, hp⟩, rfl⟩ := hy
      exact lookup_none_iff.mp hp hx
    · intro p hp
      simp only [absorb, lookup_append]
      rcases List.mem_append.mp hp with hp | hp
      · rw [lookup_of_mem ha hp]
      · cases hl : lookup p.1 a.reserved with
        | some j => simp [hfilter p hp j hl]
        | none =>
          simp only
          exact lookup_of_mem hfb (List.mem_filter.mpr ⟨hp, by simp [hl]⟩)
  · simp at h

/-- Merging two collections that leave nothing dangling, the first one with
every claimed name finished (as the app's is), leaves nothing dangling. -/
theorem merge_closed {a b c : State} (ha : dangling a = []) (hb : dangling b = [])
    (hfin : ∀ s ∈ names a, s ∈ defNames a) (h : merge a b = .ok c) : dangling c = [] := by
  unfold merge at h
  split at h
  · simp only [Except.ok.injEq] at h
    subst h
    simp only [dangling, List.filter_eq_nil_iff, Bool.not_eq_true', decide_eq_false_iff_not,
      Classical.not_not, List.mem_flatMap] at ha hb ⊢
    intro r ⟨d, hdm, hr⟩
    have hmono : ∀ x ∈ defNames a, x ∈ defNames (absorb a b) := by
      intro x hx
      simp only [defNames, absorb, List.map_append]
      exact List.mem_append_left _ hx
    simp only [absorb, List.mem_append, List.mem_filter] at hdm
    rcases hdm with hdm | ⟨hdm, _⟩
    · exact hmono r (ha r ⟨d, hdm, hr⟩)
    · have hrb := hb r ⟨d, hdm, hr⟩
      cases hl : lookup r a.reserved with
      | some j => exact hmono r (hfin r (mem_of_lookup_some hl))
      | none =>
        simp only [defNames, List.mem_map] at hrb ⊢
        obtain ⟨d', hd', hname⟩ := hrb
        refine ⟨d', ?_, hname⟩
        simp only [absorb, List.mem_append, List.mem_filter]
        exact Or.inr ⟨hd', by simp [hname, hl]⟩
  · simp at h

/-! ## Shared vectors

The same examples are unit tests in `crates/rastapi/tests/definitions.rs`. -/

/-- `struct Node { children: Vec<Node> }`. -/
def nodeGraph : Graph := [⟨"Node", [0], []⟩]

-- A type that refers to itself is defined once, referring to itself.
#guard (collect nodeGraph [0]).defs == [("Node", ["Node"])]
#guard (collect nodeGraph [0]).conflicts == []

/-- `A { b: Option<B> }`, `B { a: Vec<A> }`. -/
def pairGraph : Graph := [⟨"A", [1], []⟩, ⟨"B", [0], []⟩]

-- Two types that refer to each other are both defined.
#guard (collect pairGraph [0]).defs == [("A", ["B"]), ("B", ["A"])]
#guard dangling (collect pairGraph [0]) == []

/-- `Item` and another type also named `Item`. -/
def clashGraph : Graph := [⟨"Item", [], []⟩, ⟨"Item", [], []⟩]

-- The second type is a conflict, reported once, and is not built.
#guard (collect clashGraph [0, 1, 1]).conflicts == ["Item"]
#guard (collect clashGraph [0, 1, 1]).reserved == [("Item", 0)]

/-- A type whose schema refers by hand to a name nothing defines. -/
def danglingGraph : Graph := [⟨"Item", [], ["Missing", "Missing"]⟩]

#guard dangling (collect danglingGraph [0]) == ["Missing", "Missing"]

end RastapiProofs.SchemaComponents
