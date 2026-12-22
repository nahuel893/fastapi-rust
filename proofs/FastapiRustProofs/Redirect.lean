import FastapiRustProofs.PathTemplate

/-!
# The trailing slash redirect (critical algorithm C10)

A model of `crates/fastapi-rust/src/redirect.rs`:

| Rust                                                | Lean         |
|-----------------------------------------------------|--------------|
| a path split on `/`, after its first `/`            | `List (List Char)` |
| `toggled`                                           | `toggled`    |
| `matches`                                           | `segsMatch`  |
| the router: a path has a route                      | `routed`     |
| `Redirects::answer`, called when nothing is routed  | `answer`     |

A path is the list of its segments, so a trailing slash is a last segment
that is empty: `/items/` is `["items", ""]`. Removing every trailing slash is
dropping the empty segments at the end, and adding one is appending `""`.

The router of `axum` is an assumption, `routed`: it has a route for every
path `matches` accepts (`hrouter` below). It accepts a few more, those with an
empty parameter before another segment. The property test
`redirect_never_chains` in `crates/fastapi-rust/tests/redirect.rs` checks the
assumption and the theorems against the real router.

Theorems: `redirect_source_has_no_route`, `redirect_target_has_route`,
`redirect_never_chains`, `redirect_complete` and `toggled_ne`.
-/

namespace FastapiRustProofs.Redirect

open FastapiRustProofs.PathTemplate

/-- A request path, split on `/` after its first `/`. -/
abbrev Path := List (List Char)

/-- The path without its trailing slashes. -/
def trimmed (p : Path) : Path := (p.reverse.dropWhile List.isEmpty).reverse

/-- Rust: `toggled`. -/
def toggled (p : Path) : Option Path :=
  if trimmed p = [] then none
  else if trimmed p = p then some (p ++ [[]])
  else some (trimmed p)

/-- Rust: `matches`. -/
def segsMatch : List Segment → Path → Bool
  | [], [] => true
  | .literal text :: ts, part :: ps => decide (text = part) && segsMatch ts ps
  | .param _ :: ts, part :: ps => !part.isEmpty && segsMatch ts ps
  | _, _ => false

/-- Some template of the app has the path. -/
def hasTemplate (templates : List (List Segment)) (p : Path) : Bool :=
  templates.any (fun t => segsMatch t p)

/-- What a request gets. -/
inductive Answer where
  | route
  | redirect (target : Path)
  | notFound
  deriving DecidableEq

/-- The router first; its fallback is Rust's `Redirects::answer`. -/
def answer (routed : Path → Bool) (templates : List (List Segment)) (p : Path) : Answer :=
  if routed p then .route
  else match toggled p with
    | none => .notFound
    | some target => if hasTemplate templates target then .redirect target else .notFound

/-- Only a path without a route is redirected. -/
theorem redirect_source_has_no_route (routed : Path → Bool) (templates : List (List Segment))
    (p target : Path) (h : answer routed templates p = .redirect target) : routed p = false := by
  unfold answer at h
  cases hp : routed p with
  | false => rfl
  | true => simp [hp] at h

/-- The target is the path with its slash toggled, and it has a route. -/
theorem redirect_target_has_route (routed : Path → Bool) (templates : List (List Segment))
    (hrouter : ∀ q, hasTemplate templates q = true → routed q = true)
    (p target : Path) (h : answer routed templates p = .redirect target) :
    toggled p = some target ∧ routed target = true := by
  unfold answer at h
  split at h
  · simp at h
  · split at h
    · simp at h
    · rename_i t ht
      split at h
      · rename_i hm
        simp only [Answer.redirect.injEq] at h
        subst h
        exact ⟨ht, hrouter _ hm⟩
      · simp at h

/-- The target of a redirect is answered by its route: never by another
redirect, and never with `404`. -/
theorem redirect_never_chains (routed : Path → Bool) (templates : List (List Segment))
    (hrouter : ∀ q, hasTemplate templates q = true → routed q = true)
    (p target : Path) (h : answer routed templates p = .redirect target) :
    answer routed templates target = .route := by
  have hroute := (redirect_target_has_route routed templates hrouter p target h).2
  simp [answer, hroute]

/-- A path without a route is redirected whenever a template has its other
form: a `404` means neither form has one. -/
theorem redirect_complete (routed : Path → Bool) (templates : List (List Segment))
    (p target : Path) (hp : routed p = false) (ht : toggled p = some target)
    (hm : hasTemplate templates target = true) :
    answer routed templates p = .redirect target := by
  simp [answer, hp, ht, hm]

/-- The target is never the path itself. -/
theorem toggled_ne (p target : Path) (h : toggled p = some target) : target ≠ p := by
  unfold toggled at h
  split at h
  · simp at h
  · split at h
    · simp only [Option.some.injEq] at h
      subst h
      intro heq
      have := congrArg List.length heq
      simp at this
    · rename_i hne
      simp only [Option.some.injEq] at h
      subst h
      exact hne

/-! ## Test vectors, shared with `crates/fastapi-rust/tests/redirect.rs` -/

example : toggled ["items".toList, []] = some ["items".toList] := by decide
example : toggled ["items".toList, "7".toList, [], [], []] =
    some ["items".toList, "7".toList] := by decide
example : toggled ["slash".toList] = some ["slash".toList, []] := by decide
example : toggled [[]] = none := by decide
example : toggled [[], []] = none := by decide

end FastapiRustProofs.Redirect
