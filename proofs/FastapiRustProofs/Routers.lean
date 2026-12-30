import FastapiRustProofs.PathTemplate

/-!
# Routers (critical algorithms C13 and C14)

A model of `crates/fastapi-rust/src/router.rs`:

| Rust                                     | Lean         |
|------------------------------------------|--------------|
| `format!("{prefix}{path}")`              | `++`         |
| `Shared`, with the prefix of its router  | `Settings`   |
| `ApiRouter`                              | `Router`     |
| `ApiRouter::items`                       | `Items`      |
| `Pending`                                | `Route`      |
| `FlatRoute`                              | `Flat`       |
| `Shared::within`                         | `Settings.within` |
| `ApiRouter::flatten_into`                | `flatten`    |

A tag, a dependency and a handler are only passed along, so each is an
abstract type here. A path is text too, except for one check that is not
modelled: a route whose own path is neither empty nor starts with `/` keeps
that path alone, and is refused.

**C13, joining** (`join_parse`): a valid prefix followed by a valid path has
the segments of both, in order, and is refused only for a repeated parameter
name or for too many parameters.

**C14, inheritance** (`flatten_eq`): what comes out of a router is, in order,
each route in it exactly once, with the prefixes, the tags and the
dependencies of exactly the routers around it, from the outside in, and then
its own; and in the place of a router whose prefix is refused, that prefix.

Property tests of the same names are in `crates/fastapi-rust/src/router.rs`.
-/

namespace FastapiRustProofs.Routers

open FastapiRustProofs.PathTemplate

/-! ## C13: joining -/

theorem paramNames_append (t u : List Segment) :
    paramNames (t ++ u) = paramNames t ++ paramNames u := by
  induction t with
  | nil => rfl
  | cons s rest ih => cases s <;> simp [paramNames, ih]

theorem joinSlash_append {ps qs : List (List Char)} (hp : ps ≠ []) (hq : qs ≠ []) :
    joinSlash (ps ++ qs) = joinSlash ps ++ '/' :: joinSlash qs := by
  induction ps with
  | nil => contradiction
  | cons p rest ih =>
    cases rest with
    | nil => simp [joinSlash_cons_of_ne_nil _ hq, joinSlash]
    | cons r rest =>
      have := ih (by simp)
      simp only [List.cons_append] at this ⊢
      simp [joinSlash, this]

theorem print_append {t u : List Segment} (ht : t ≠ []) (hu : u ≠ []) :
    print (t ++ u) = print t ++ print u := by
  simp [print, joinSlash_append (ps := t.map printSegment) (qs := u.map printSegment)
    (by simpa using ht) (by simpa using hu)]

theorem slash_not_mem_printSegment {s : Segment} (h : validSegment s) :
    '/' ∉ printSegment s := by
  cases s with
  | literal text =>
    intro hslash
    have := h.1 '/' hslash
    simp [isLiteralChar_slash] at this
  | param name =>
    have hn : '/' ∉ name := fun hm => by
      simpa [isNameChar_slash] using validName_all h '/' hm
    simp [printSegment, hn]

/-- Two lists of valid segments that print alike are the same. -/
theorem map_printSegment_injective {t u : List Segment} (ht : ∀ s ∈ t, validSegment s)
    (hu : ∀ s ∈ u, validSegment s) (h : t.map printSegment = u.map printSegment) : t = u := by
  induction t generalizing u with
  | nil => simpa using h.symm
  | cons s t ih =>
    cases u with
    | nil => simp at h
    | cons r u =>
      simp only [List.map_cons, List.cons.injEq] at h
      have hs := parseSegment_printSegment (ht s List.mem_cons_self)
      have hr := parseSegment_printSegment (hu r List.mem_cons_self)
      rw [h.1, hr] at hs
      simp only [Except.ok.injEq] at hs
      rw [hs, ih (fun s hs => ht s (List.mem_cons_of_mem _ hs))
        (fun s hs => hu s (List.mem_cons_of_mem _ hs)) h.2]

/-- **C13.** A valid prefix `a` and a valid path `b` give the segments of
both, in order, exactly when no parameter name is in both and they do not have
too many; otherwise the whole path is refused. -/
theorem join_parse {a b : List Char} {t u : List Segment} (ha : parse a = .ok t)
    (hb : parse b = .ok u) (s : List Segment) :
    parse (a ++ b) = .ok s ↔
      s = t ++ u ∧ (∀ name ∈ paramNames t, name ∉ paramNames u) ∧
        (paramNames t).length + (paramNames u).length ≤ maxParams := by
  obtain ⟨htne, htv, htd, _⟩ := parse_wellFormed ha
  obtain ⟨hune, huv, hud, _⟩ := parse_wellFormed hb
  have hprint : print (t ++ u) = a ++ b := by
    rw [print_append htne hune, parse_print ha, parse_print hb]
  have hvalid : ∀ s ∈ t ++ u, validSegment s := by
    intro s hs
    rcases List.mem_append.mp hs with hs | hs
    · exact htv s hs
    · exact huv s hs
  constructor
  · intro h
    obtain ⟨hsne, hsv, hsd, hsc⟩ := parse_wellFormed h
    have hsame : s = t ++ u := by
      have hs : print s = print (t ++ u) := by rw [parse_print h, hprint]
      have noSlash : ∀ {v : List Segment}, (∀ s ∈ v, validSegment s) →
          ∀ q ∈ v.map printSegment, '/' ∉ q := by
        intro v hv q hq
        obtain ⟨s, hs, rfl⟩ := List.mem_map.mp hq
        exact slash_not_mem_printSegment (hv s hs)
      have split : ∀ {v : List Segment}, v ≠ [] → (∀ s ∈ v, validSegment s) →
          splitSlash (joinSlash (v.map printSegment)) = v.map printSegment := by
        intro v hne hv
        cases v with
        | nil => contradiction
        | cons s rest =>
          have := splitFrom_joinSlash [] (printSegment s) (rest.map printSegment)
            (by simpa using noSlash hv)
          simpa [splitSlash] using this
      simp only [print, List.cons.injEq, true_and] at hs
      have hmap : s.map printSegment = (t ++ u).map printSegment := by
        rw [← split hsne hsv, hs, split (by simp [htne]) hvalid]
      exact map_printSegment_injective hsv hvalid hmap
    subst hsame
    rw [paramNames_append] at hsd hsc
    refine ⟨rfl, ?_, by simpa using hsc⟩
    intro name hn hm
    exact (List.nodup_append.mp hsd).2.2 name hn name hm rfl
  · rintro ⟨rfl, hdisjoint, hcount⟩
    rw [← hprint]
    refine print_parse ⟨by simp [htne], hvalid, ?_, by simpa [paramNames_append] using hcount⟩
    rw [paramNames_append]
    refine List.nodup_append.mpr ⟨htd, hud, ?_⟩
    rintro x hx y hy rfl
    exact hdisjoint x hx hy

/-! ## C14: inheritance -/

variable {Tag Dep Handler : Type}

/-- What a router gives to its routes. -/
structure Settings (Tag Dep : Type) where
  pre : List Char
  tags : List Tag
  deps : List Dep
  deprecated : Bool
  hidden : Bool

/-- A route as it was added, with its options in `own`: its path is
`own.pre`. -/
structure Route (Tag Dep Handler : Type) where
  own : Settings Tag Dep
  handler : Handler

mutual
/-- Rust: `ApiRouter`. -/
inductive Router (Tag Dep Handler : Type) where
  | mk (settings : Settings Tag Dep) (items : Items Tag Dep Handler)

/-- Rust: the `Vec<Item>` of a router. -/
inductive Items (Tag Dep Handler : Type) where
  | nil
  | route (route : Route Tag Dep Handler) (rest : Items Tag Dep Handler)
  | router (router : Router Tag Dep Handler) (rest : Items Tag Dep Handler)
end

/-- Rust: `Shared::within`, and the join of the prefixes. -/
def Settings.within (outer inner : Settings Tag Dep) : Settings Tag Dep where
  pre := outer.pre ++ inner.pre
  tags := outer.tags ++ inner.tags
  deps := outer.deps ++ inner.deps
  deprecated := outer.deprecated || inner.deprecated
  hidden := outer.hidden || inner.hidden

def Settings.none : Settings Tag Dep := ⟨[], [], [], false, false⟩

/-- Rust: `Flat`: a route with all it inherits, or a refused prefix. -/
abbrev Flat (Tag Dep Handler : Type) := Except (List Char) (Route Tag Dep Handler)

mutual
/-- Rust: `ApiRouter::flatten_into`. `ok` is `check_prefix`, and `valid` says
whether the prefixes around are (Rust: `around.is_some()`). -/
def flatten (ok : List Char → Bool) (valid : Bool) (outer : Settings Tag Dep) :
    Router Tag Dep Handler → List (Flat Tag Dep Handler)
  | .mk settings items =>
    (if ok settings.pre then [] else [.error settings.pre]) ++
      flattenItems ok (valid && ok settings.pre) (outer.within settings) items

def flattenItems (ok : List Char → Bool) (valid : Bool) (shared : Settings Tag Dep) :
    Items Tag Dep Handler → List (Flat Tag Dep Handler)
  | .nil => []
  | .route route rest =>
    (if valid then [.ok ⟨shared.within route.own, route.handler⟩] else []) ++
      flattenItems ok valid shared rest
  | .router router rest => flatten ok valid shared router ++ flattenItems ok valid shared rest
end

/-- What is met while reading a router from top to bottom: a router or a
route, each with the settings of the routers around it, outermost first (for a
router, itself included). -/
inductive Met (Tag Dep Handler : Type) where
  | router (around : List (Settings Tag Dep)) (settings : Settings Tag Dep)
  | route (around : List (Settings Tag Dep)) (route : Route Tag Dep Handler)

mutual
def met (around : List (Settings Tag Dep)) :
    Router Tag Dep Handler → List (Met Tag Dep Handler)
  | .mk settings items => .router around settings :: metItems (around ++ [settings]) items

def metItems (around : List (Settings Tag Dep)) :
    Items Tag Dep Handler → List (Met Tag Dep Handler)
  | .nil => []
  | .route route rest => .route around route :: metItems around rest
  | .router router rest => met around router ++ metItems around rest
end

/-- What the routers `around` give to a route, written field by field from
the design: everything of each of them, from the outside in. -/
def inherited (around : List (Settings Tag Dep)) (own : Settings Tag Dep) :
    Settings Tag Dep where
  pre := (around.map (·.pre)).flatten ++ own.pre
  tags := (around.map (·.tags)).flatten ++ own.tags
  deps := (around.map (·.deps)).flatten ++ own.deps
  deprecated := around.any (·.deprecated) || own.deprecated
  hidden := around.any (·.hidden) || own.hidden

/-- What comes out for each thing that is met: a router gives its prefix if it
is refused, and a route itself if no prefix around it is. -/
def outcome (ok : List Char → Bool) : Met Tag Dep Handler → Option (Flat Tag Dep Handler)
  | .router _ settings => if ok settings.pre then none else some (.error settings.pre)
  | .route around route =>
    if around.all (fun s => ok s.pre) then
      some (.ok ⟨inherited around route.own, route.handler⟩)
    else none

theorem inherited_within (around : List (Settings Tag Dep)) (own inner : Settings Tag Dep) :
    (inherited around own).within inner = inherited (around ++ [own]) inner := by
  simp [inherited, Settings.within, List.append_assoc, Bool.or_assoc]

theorem inherited_none (around : List (Settings Tag Dep)) (own : Settings Tag Dep) :
    (inherited around Settings.none).within own = inherited around own := by
  simp [inherited, Settings.within, Settings.none]

mutual
theorem flatten_met (ok : List Char → Bool) (around : List (Settings Tag Dep)) :
    (router : Router Tag Dep Handler) →
    flatten ok (around.all (fun s => ok s.pre)) (inherited around Settings.none) router =
      (met around router).filterMap (outcome ok)
  | .mk settings items => by
    have ih := flattenItems_met ok (around ++ [settings]) items
    have hvalid : (around ++ [settings]).all (fun s => ok s.pre) =
        (around.all (fun s => ok s.pre) && ok settings.pre) := by simp
    have hshared : (inherited around Settings.none).within settings =
        inherited (around ++ [settings]) Settings.none := by
      rw [inherited_none]
      simp [inherited, Settings.none]
    rw [flatten, met, hshared, ← hvalid, ih]
    cases h : ok settings.pre <;> simp [outcome, h]

theorem flattenItems_met (ok : List Char → Bool) (around : List (Settings Tag Dep)) :
    (items : Items Tag Dep Handler) →
    flattenItems ok (around.all (fun s => ok s.pre)) (inherited around Settings.none) items =
      (metItems around items).filterMap (outcome ok)
  | .nil => by simp [flattenItems, metItems]
  | .route route rest => by
    rw [flattenItems, metItems, flattenItems_met ok around rest, inherited_none]
    cases h : around.all (fun s => ok s.pre) <;> simp [outcome, h]
  | .router router rest => by
    rw [flattenItems, metItems, flatten_met ok around router, flattenItems_met ok around rest,
      List.filterMap_append]
end

/-- **C14.** Flattening gives, in the order they are met, each route under
valid prefixes once, with everything of exactly the routers around it, and
each refused prefix once. -/
theorem flatten_eq (ok : List Char → Bool) (router : Router Tag Dep Handler) :
    flatten ok true Settings.none router = (met [] router).filterMap (outcome ok) := by
  have := flatten_met ok [] router
  simpa [inherited, Settings.none] using this

end FastapiRustProofs.Routers
