/-!
# Path template parsing (critical algorithm C1)

A model of `crates/fastapi-rust/src/path_template.rs`. Each Rust function has a
Lean function of the same role, written to follow it step by step:

| Rust                        | Lean                  |
|-----------------------------|-----------------------|
| `PathTemplate::parse`       | `parse`               |
| `PathTemplate::MAX_PARAMS`  | `maxParams`           |
| `rest.split('/')`           | `splitSlash`          |
| the loop over segments      | `parseSegments`       |
| `parse_segment`             | `parseSegment`        |
| `parse_literal`             | `parseLiteral`        |
| `parse_param_name`          | `parseParamName`      |
| `has_brace`                 | `hasBrace`            |
| `braces_balanced`           | `bracesBalanced`      |
| `strip_prefix`/`strip_suffix` + `!has_brace(name)` | `closeParam` |
| `is_valid_name`             | `validName`           |
| `is_literal_char`           | `isLiteralChar`       |
| `impl Display for PathTemplate` | `print`           |

Text is modelled as `List Char`, the sequence of characters of a Rust `&str`.

Theorems: `parse_print`, `print_parse`, `parse_params_nodup`. Each one has a
property test of the same name in `crates/fastapi-rust/tests/path_template.rs`.
-/

namespace FastapiRustProofs.PathTemplate

/-- One `/`-separated piece of a template (Rust: `Segment`). -/
inductive Segment where
  | literal (text : List Char)
  | param (name : List Char)
  deriving DecidableEq, Repr

/-- Why a template was rejected (Rust: `PathTemplateError`). -/
inductive PathError where
  | missingLeadingSlash
  | unbalancedBrace (segment : List Char)
  | emptyParamName
  | invalidParamName (name : List Char)
  | mixedSegment (segment : List Char)
  | duplicateParamName (name : List Char)
  | forbiddenChar (character : Char)
  | reservedPrefix (segment : List Char)
  | tooManyParams (count max : Nat)
  deriving DecidableEq, Repr

-- Lets `#guard` compare parse results below.
deriving instance DecidableEq for Except

/-- Rust: `PathTemplate::MAX_PARAMS`, the most parameters the router under
`axum` supports in one route. -/
def maxParams : Nat := 25

/-! ## Character classes -/

def isBrace (c : Char) : Bool := c == '{' || c == '}'

def hasBrace (cs : List Char) : Bool := cs.any isBrace

/-- Rust: `LITERAL_PUNCTUATION`. -/
def literalPunctuation : List Char :=
  ['-', '.', '_', '~', '!', '$', '&', '\'', '(', ')', '*', '+', ',', ';', '=', ':', '@']

def isLiteralChar (c : Char) : Bool := c.isAlphanum || literalPunctuation.contains c

def isNameStart (c : Char) : Bool := c.isAlpha || c == '_'

def isNameChar (c : Char) : Bool := c.isAlphanum || c == '_'

/-- Rust: `is_valid_name`. -/
def validName : List Char → Bool
  | [] => false
  | c :: cs => isNameStart c && cs.all isNameChar

/-- Rust: `braces_balanced`, with its `open` variable as the first argument. -/
def bracesBalancedFrom : Bool → List Char → Bool
  | isOpen, [] => !isOpen
  | isOpen, c :: cs =>
    if c = '{' then (if isOpen then false else bracesBalancedFrom true cs)
    else if c = '}' then (if isOpen then bracesBalancedFrom false cs else false)
    else bracesBalancedFrom isOpen cs

def bracesBalanced (cs : List Char) : Bool := bracesBalancedFrom false cs

/-- What follows the opening `{` of a parameter segment: the name if the rest
is a name with no brace followed by one final `}`, as Rust's
`rest.strip_suffix('}')` followed by `!has_brace(name)`. -/
def closeParam : List Char → Option (List Char)
  | [] => none
  | c :: cs =>
    if c = '}' then (if cs = [] then some [] else none)
    else if c = '{' then none
    else (closeParam cs).map (c :: ·)

/-! ## Parsing -/

/-- Rust: `parse_literal`, for a segment with no brace. -/
def parseLiteral (raw : List Char) : Except PathError Segment :=
  if raw.head? = some ':' ∨ raw.head? = some '*' then .error (.reservedPrefix raw)
  else match raw.find? (fun c => !isLiteralChar c) with
    | some c => .error (.forbiddenChar c)
    | none => .ok (.literal raw)

/-- Rust: `parse_param_name`, for the text between the braces. -/
def parseParamName (name : List Char) : Except PathError Segment :=
  if name = [] then .error .emptyParamName
  else if validName name then .ok (.param name)
  else .error (.invalidParamName name)

/-- Rust: `parse_segment`. -/
def parseSegment (raw : List Char) : Except PathError Segment :=
  if hasBrace raw = false then parseLiteral raw
  else if bracesBalanced raw = false then .error (.unbalancedBrace raw)
  else match raw with
    | c :: rest =>
      if c = '{' then
        match closeParam rest with
        | some name => parseParamName name
        | none => .error (.mixedSegment raw)
      else .error (.mixedSegment raw)
    | [] => .error (.mixedSegment raw)

/-- Rust: the `for raw in rest.split('/')` loop of `parse`; `seen` holds the
parameter names met so far. -/
def parseSegments : List (List Char) → List (List Char) → Except PathError (List Segment)
  | [], _ => .ok []
  | raw :: raws, seen =>
    match parseSegment raw with
    | .error e => .error e
    | .ok (.literal text) =>
      match parseSegments raws seen with
      | .error e => .error e
      | .ok segments => .ok (.literal text :: segments)
    | .ok (.param name) =>
      if name ∈ seen then .error (.duplicateParamName name)
      else
        match parseSegments raws (seen ++ [name]) with
        | .error e => .error e
        | .ok segments => .ok (.param name :: segments)

/-- Rust's `str::split('/')`: `current` is the segment being read. -/
def splitFrom : List Char → List Char → List (List Char)
  | current, [] => [current]
  | current, c :: cs => if c = '/' then current :: splitFrom [] cs else splitFrom (current ++ [c]) cs

def splitSlash (s : List Char) : List (List Char) := splitFrom [] s

/-- The parameter names of a template, in order (Rust: `param_names`). -/
def paramNames : List Segment → List (List Char)
  | [] => []
  | .param name :: rest => name :: paramNames rest
  | .literal _ :: rest => paramNames rest

/-- Rust: `PathTemplate::parse`. -/
def parse : List Char → Except PathError (List Segment)
  | [] => .error .missingLeadingSlash
  | c :: rest =>
    if c = '/' then
      match parseSegments (splitSlash rest) [] with
      | .error e => .error e
      | .ok segments =>
        -- Rust counts `seen`, which holds exactly `paramNames segments`.
        if (paramNames segments).length > maxParams then
          .error (.tooManyParams (paramNames segments).length maxParams)
        else .ok segments
    else .error .missingLeadingSlash

/-! ## Printing -/

def printSegment : Segment → List Char
  | .literal text => text
  | .param name => '{' :: name ++ ['}']

/-- Joins pieces with `/` between them. -/
def joinSlash : List (List Char) → List Char
  | [] => []
  | [s] => s
  | s :: t :: rest => s ++ '/' :: joinSlash (t :: rest)

/-- Rust: `impl Display for PathTemplate`. -/
def print (t : List Segment) : List Char := '/' :: joinSlash (t.map printSegment)

/-! ## Well-formed templates

The values Rust's `PathTemplate` can hold: what `parse` produces. -/

def validLiteral (text : List Char) : Prop :=
  (∀ c ∈ text, isLiteralChar c = true) ∧ text.head? ≠ some ':' ∧ text.head? ≠ some '*'

def validSegment : Segment → Prop
  | .literal text => validLiteral text
  | .param name => validName name = true

/-- A template is well formed when it has at least one segment, every segment
is valid, no parameter name repeats, and it has at most `maxParams`
parameters. -/
def WellFormed (t : List Segment) : Prop :=
  t ≠ [] ∧ (∀ s ∈ t, validSegment s) ∧ (paramNames t).Nodup ∧
    (paramNames t).length ≤ maxParams

/-! ## Facts about characters -/

theorem isLiteralChar_slash : isLiteralChar '/' = false := by decide
theorem isLiteralChar_open : isLiteralChar '{' = false := by decide
theorem isLiteralChar_close : isLiteralChar '}' = false := by decide
theorem isNameChar_slash : isNameChar '/' = false := by decide
theorem isNameChar_open : isNameChar '{' = false := by decide
theorem isNameChar_close : isNameChar '}' = false := by decide

theorem isNameStart_isNameChar {c : Char} (h : isNameStart c = true) : isNameChar c = true := by
  unfold isNameStart at h
  unfold isNameChar Char.isAlphanum
  cases ha : c.isAlpha <;> simp_all

/-- Every character of a valid name is a name character. -/
theorem validName_all {name : List Char} (h : validName name = true) :
    ∀ c ∈ name, isNameChar c = true := by
  cases name with
  | nil => simp [validName] at h
  | cons d ds =>
    simp only [validName, Bool.and_eq_true, List.all_eq_true] at h
    intro c hc
    rcases List.mem_cons.mp hc with rfl | hc
    · exact isNameStart_isNameChar h.1
    · exact h.2 c hc

theorem not_brace_of_isNameChar {c : Char} (h : isNameChar c = true) : c ≠ '{' ∧ c ≠ '}' := by
  constructor <;> (intro hc; subst hc; simp_all [isNameChar_open, isNameChar_close])

theorem not_brace_of_isLiteralChar {c : Char} (h : isLiteralChar c = true) :
    c ≠ '{' ∧ c ≠ '}' := by
  constructor <;> (intro hc; subst hc; simp_all [isLiteralChar_open, isLiteralChar_close])

theorem hasBrace_false_iff {cs : List Char} : hasBrace cs = false ↔ ∀ c ∈ cs, c ≠ '{' ∧ c ≠ '}' := by
  simp [hasBrace, isBrace]

/-! ## Splitting and joining -/

theorem splitFrom_ne_nil (current s : List Char) : splitFrom current s ≠ [] := by
  induction s generalizing current with
  | nil => simp [splitFrom]
  | cons c cs ih =>
    simp only [splitFrom]
    split
    · simp
    · exact ih _

theorem joinSlash_cons_of_ne_nil (s : List Char) {rest : List (List Char)} (h : rest ≠ []) :
    joinSlash (s :: rest) = s ++ '/' :: joinSlash rest := by
  cases rest with
  | nil => contradiction
  | cons t rest => rfl

/-- Joining the pieces of a split gives the text back. -/
theorem joinSlash_splitFrom (current s : List Char) :
    joinSlash (splitFrom current s) = current ++ s := by
  induction s generalizing current with
  | nil => simp [splitFrom, joinSlash]
  | cons c cs ih =>
    simp only [splitFrom]
    split
    · next hc =>
      rw [joinSlash_cons_of_ne_nil _ (splitFrom_ne_nil _ _), ih, hc]
      simp
    · rw [ih]
      simp

/-- Splitting a text with no `/` only adds it to the current segment. -/
theorem splitFrom_append_of_no_slash (current p rest : List Char) (hp : '/' ∉ p) :
    splitFrom current (p ++ rest) = splitFrom (current ++ p) rest := by
  induction p generalizing current with
  | nil => simp
  | cons c cs ih =>
    have hc : c ≠ '/' := fun h => hp (h ▸ List.mem_cons_self)
    have hcs : '/' ∉ cs := fun h => hp (List.mem_cons_of_mem _ h)
    simp only [List.cons_append, splitFrom, hc, ite_false]
    rw [ih _ hcs]
    simp

/-- Splitting joined pieces that hold no `/` gives the pieces back. -/
theorem splitFrom_joinSlash (current p : List Char) (ps : List (List Char))
    (h : ∀ q ∈ p :: ps, '/' ∉ q) :
    splitFrom current (joinSlash (p :: ps)) = (current ++ p) :: ps := by
  induction ps generalizing current p with
  | nil =>
    have := splitFrom_append_of_no_slash current p [] (h p List.mem_cons_self)
    simp only [List.append_nil] at this
    simp [joinSlash, this, splitFrom]
  | cons q qs ih =>
    simp only [joinSlash]
    rw [splitFrom_append_of_no_slash _ _ _ (h p List.mem_cons_self)]
    simp only [splitFrom, ite_true]
    rw [ih [] q (fun r hr => h r (List.mem_cons_of_mem _ hr))]
    simp

/-! ## Braces -/

theorem bracesBalancedFrom_append_of_no_brace (isOpen : Bool) (name rest : List Char)
    (h : ∀ c ∈ name, c ≠ '{' ∧ c ≠ '}') :
    bracesBalancedFrom isOpen (name ++ rest) = bracesBalancedFrom isOpen rest := by
  induction name with
  | nil => simp
  | cons c cs ih =>
    have hc := h c List.mem_cons_self
    simp only [List.cons_append, bracesBalancedFrom, hc.1, hc.2, ite_false]
    exact ih (fun d hd => h d (List.mem_cons_of_mem _ hd))

theorem closeParam_eq_some {rest name : List Char} (h : closeParam rest = some name) :
    rest = name ++ ['}'] := by
  induction rest generalizing name with
  | nil => simp [closeParam] at h
  | cons c cs ih =>
    simp only [closeParam] at h
    split at h
    · next hc =>
      split at h
      · next hcs => simp_all
      · simp at h
    · split at h
      · simp at h
      · cases hcl : closeParam cs with
        | none => simp [hcl] at h
        | some n =>
          simp only [hcl, Option.map_some, Option.some.injEq] at h
          subst h
          simp [ih hcl]

theorem closeParam_append {name : List Char} (h : ∀ c ∈ name, c ≠ '{' ∧ c ≠ '}') :
    closeParam (name ++ ['}']) = some name := by
  induction name with
  | nil => simp [closeParam]
  | cons c cs ih =>
    have hc := h c List.mem_cons_self
    simp only [List.cons_append, closeParam, hc.1, hc.2, ite_false]
    rw [ih (fun d hd => h d (List.mem_cons_of_mem _ hd))]
    rfl

/-! ## One segment -/

theorem parseLiteral_ok {raw : List Char} {s : Segment} (h : parseLiteral raw = .ok s) :
    s = .literal raw ∧ validLiteral raw := by
  unfold parseLiteral at h
  split at h
  · simp at h
  · next hprefix =>
    split at h
    · simp at h
    · next hfind =>
      simp only [Except.ok.injEq] at h
      refine ⟨h.symm, ?_, ?_, ?_⟩
      · intro c hc
        have := List.find?_eq_none.mp hfind c hc
        simpa using this
      · exact fun e => hprefix (Or.inl e)
      · exact fun e => hprefix (Or.inr e)

theorem parseParamName_ok {name : List Char} {s : Segment} (h : parseParamName name = .ok s) :
    s = .param name ∧ validName name = true := by
  unfold parseParamName at h
  split at h
  · simp at h
  · split at h
    · next hv =>
      simp only [Except.ok.injEq] at h
      exact ⟨h.symm, hv⟩
    · simp at h

/-- A parsed segment prints back to its text, and is valid. -/
theorem parseSegment_ok {raw : List Char} {s : Segment} (h : parseSegment raw = .ok s) :
    printSegment s = raw ∧ validSegment s := by
  unfold parseSegment at h
  split at h
  · obtain ⟨rfl, hv⟩ := parseLiteral_ok h
    exact ⟨rfl, hv⟩
  · split at h
    · simp at h
    · split at h
      · next c rest =>
        split at h
        · next hc =>
          split at h
          · next name hclose =>
            obtain ⟨rfl, hv⟩ := parseParamName_ok h
            refine ⟨?_, hv⟩
            simp [printSegment, hc, closeParam_eq_some hclose]
          · simp at h
        · simp at h
      · simp at h

/-- A valid segment parses back to itself. -/
theorem parseSegment_printSegment {s : Segment} (h : validSegment s) :
    parseSegment (printSegment s) = .ok s := by
  cases s with
  | literal text =>
    obtain ⟨hchars, hcolon, hstar⟩ := h
    have hnb : hasBrace text = false :=
      hasBrace_false_iff.mpr (fun c hc => not_brace_of_isLiteralChar (hchars c hc))
    have hfind : text.find? (fun c => !isLiteralChar c) = none :=
      List.find?_eq_none.mpr (fun c hc => by simp [hchars c hc])
    simp only [parseSegment, printSegment, hnb, ite_true, parseLiteral]
    simp [hcolon, hstar, hfind]
  | param name =>
    have hall := validName_all h
    have hnb : ∀ c ∈ name, c ≠ '{' ∧ c ≠ '}' := fun c hc => not_brace_of_isNameChar (hall c hc)
    have hne : name ≠ [] := by
      intro e
      simp [e, validSegment, validName] at h
    have hhas : hasBrace ('{' :: (name ++ ['}'])) = true := by simp [hasBrace, isBrace]
    have hbal : bracesBalanced ('{' :: (name ++ ['}'])) = true := by
      simp only [bracesBalanced, bracesBalancedFrom, ite_true]
      rw [bracesBalancedFrom_append_of_no_brace _ _ _ hnb]
      decide
    show parseSegment ('{' :: (name ++ ['}'])) = .ok (.param name)
    rw [parseSegment, hhas, hbal]
    simp only [Bool.true_eq_false, ite_false, ite_true]
    rw [closeParam_append hnb]
    have hv : validName name = true := h
    simp [parseParamName, hne, hv]

/-! ## All segments -/

theorem parseSegments_ok {raws seen : List (List Char)} {segments : List Segment}
    (h : parseSegments raws seen = .ok segments) :
    segments.map printSegment = raws ∧ (∀ s ∈ segments, validSegment s) ∧
      (paramNames segments).Nodup ∧ ∀ n ∈ paramNames segments, n ∉ seen := by
  induction raws generalizing seen segments with
  | nil =>
    simp only [parseSegments, Except.ok.injEq] at h
    subst h
    simp [paramNames]
  | cons raw raws ih =>
    simp only [parseSegments] at h
    split at h
    · simp at h
    · next text hseg =>
      split at h
      · simp at h
      · next rest hrest =>
        simp only [Except.ok.injEq] at h
        subst h
        obtain ⟨hprint, hvalid⟩ := parseSegment_ok hseg
        obtain ⟨hmap, hall, hnodup, hfresh⟩ := ih hrest
        refine ⟨by simp [hmap, ← hprint, printSegment], ?_, ?_, ?_⟩
        · intro s hs
          rcases List.mem_cons.mp hs with rfl | hs
          · exact hvalid
          · exact hall s hs
        · simpa [paramNames] using hnodup
        · simpa [paramNames] using hfresh
    · next name hseg =>
      split at h
      · simp at h
      · next hnotin =>
        split at h
        · simp at h
        · next rest hrest =>
          simp only [Except.ok.injEq] at h
          subst h
          obtain ⟨hprint, hvalid⟩ := parseSegment_ok hseg
          obtain ⟨hmap, hall, hnodup, hfresh⟩ := ih hrest
          refine ⟨by simp [hmap, ← hprint, printSegment], ?_, ?_, ?_⟩
          · intro s hs
            rcases List.mem_cons.mp hs with rfl | hs
            · exact hvalid
            · exact hall s hs
          · simp only [paramNames, List.nodup_cons]
            refine ⟨fun hmem => ?_, hnodup⟩
            exact hfresh name hmem (List.mem_append_right _ List.mem_cons_self)
          · intro n hn
            simp only [paramNames, List.mem_cons] at hn
            rcases hn with rfl | hn
            · exact hnotin
            · exact fun hs => hfresh n hn (List.mem_append_left _ hs)

theorem parseSegments_printSegment (segments : List Segment) (seen : List (List Char))
    (hvalid : ∀ s ∈ segments, validSegment s) (hnodup : (paramNames segments).Nodup)
    (hfresh : ∀ n ∈ paramNames segments, n ∉ seen) :
    parseSegments (segments.map printSegment) seen = .ok segments := by
  induction segments generalizing seen with
  | nil => rfl
  | cons s rest ih =>
    have hs := parseSegment_printSegment (hvalid s List.mem_cons_self)
    have hrest : ∀ t ∈ rest, validSegment t := fun t ht => hvalid t (List.mem_cons_of_mem _ ht)
    cases s with
    | literal text =>
      simp only [paramNames] at hnodup hfresh
      simp only [List.map_cons, parseSegments, hs]
      rw [ih seen hrest hnodup hfresh]
    | param name =>
      simp only [paramNames, List.nodup_cons, List.mem_cons] at hnodup hfresh
      have hnotin : name ∉ seen := hfresh name (Or.inl rfl)
      have hfresh' : ∀ n ∈ paramNames rest, n ∉ seen ++ [name] := by
        intro n hn hmem
        rcases List.mem_append.mp hmem with hseen | hlast
        · exact hfresh n (Or.inr hn) hseen
        · simp only [List.mem_singleton] at hlast
          exact hnodup.1 (hlast ▸ hn)
      simp only [List.map_cons, parseSegments, hs, hnotin, ite_false]
      rw [ih (seen ++ [name]) hrest hnodup.2 hfresh']

/-- What a successful `parse` tells: the text is `/` followed by `rest`, the
segments of `rest` parse to `t`, and `t` has at most `maxParams` parameters. -/
theorem parse_eq_ok {s : List Char} {t : List Segment} (h : parse s = .ok t) :
    ∃ rest, s = '/' :: rest ∧ parseSegments (splitSlash rest) [] = .ok t ∧
      (paramNames t).length ≤ maxParams := by
  cases s with
  | nil => simp [parse] at h
  | cons c rest =>
    simp only [parse] at h
    split at h
    · next hc =>
      split at h
      · simp at h
      · next segments hseg =>
        split at h
        · simp at h
        · next hle =>
          simp only [Except.ok.injEq] at h
          subst h
          exact ⟨rest, by rw [hc], hseg, by omega⟩
    · simp at h

/-! ## Theorems -/

/-- Parsing then printing gives the original text back. -/
theorem parse_print {s : List Char} {t : List Segment} (h : parse s = .ok t) : print t = s := by
  obtain ⟨rest, rfl, hseg, -⟩ := parse_eq_ok h
  obtain ⟨hmap, -⟩ := parseSegments_ok hseg
  simp [print, hmap, splitSlash, joinSlash_splitFrom]

/-- Printing a well-formed template then parsing it gives the template back. -/
theorem print_parse {t : List Segment} (h : WellFormed t) : parse (print t) = .ok t := by
  obtain ⟨hne, hvalid, hnodup, hcount⟩ := h
  cases t with
  | nil => contradiction
  | cons s rest =>
    have hnoslash : ∀ q ∈ (s :: rest).map printSegment, '/' ∉ q := by
      intro q hq
      obtain ⟨seg, hseg, rfl⟩ := List.mem_map.mp hq
      have hv := hvalid seg hseg
      cases seg with
      | literal text =>
        intro hslash
        have := hv.1 '/' hslash
        simp [isLiteralChar_slash] at this
      | param name =>
        have hn : '/' ∉ name := fun hm => by
          simpa [isNameChar_slash] using validName_all hv '/' hm
        simp [printSegment, hn]
    simp only [print, parse, ite_true, splitSlash, List.map_cons]
    rw [splitFrom_joinSlash [] _ _ (by simpa using hnoslash)]
    simp only [List.nil_append]
    rw [← List.map_cons, parseSegments_printSegment _ [] hvalid hnodup (by simp)]
    simp only [show ¬(paramNames (s :: rest)).length > maxParams by omega, ite_false]

/-- The parameter names of a parsed template are unique. -/
theorem parse_params_nodup {s : List Char} {t : List Segment} (h : parse s = .ok t) :
    (paramNames t).Nodup := by
  obtain ⟨rest, -, hseg, -⟩ := parse_eq_ok h
  exact (parseSegments_ok hseg).2.2.1

/-- Every parsed template is well formed. Used by the registry proofs: Rust's
`PathTemplate` can only be built by `parse`. -/
theorem parse_wellFormed {s : List Char} {t : List Segment} (h : parse s = .ok t) :
    WellFormed t := by
  obtain ⟨rest, -, hseg, hcount⟩ := parse_eq_ok h
  obtain ⟨hmap, hvalid, hnodup, -⟩ := parseSegments_ok hseg
  refine ⟨?_, hvalid, hnodup, hcount⟩
  intro ht
  subst ht
  simp only [List.map_nil, splitSlash] at hmap
  exact splitFrom_ne_nil [] rest hmap.symm

/-- `print` is one-to-one on well-formed templates. -/
theorem print_injective {t u : List Segment} (ht : WellFormed t) (hu : WellFormed u)
    (h : print t = print u) : t = u := by
  have h1 := print_parse ht
  have h2 := print_parse hu
  rw [h] at h1
  rw [h1] at h2
  simpa using h2

/-! ## Shared vectors

The same examples are unit tests in `crates/fastapi-rust/tests/path_template.rs`. -/

#guard parse "/".toList == .ok [.literal []]
#guard parse "/items/{id}".toList == .ok [.literal "items".toList, .param "id".toList]
#guard parse "/a//b".toList == .ok [.literal "a".toList, .literal [], .literal "b".toList]
#guard parse "/items/{a}-{b}".toList == .error (.mixedSegment "{a}-{b}".toList)
#guard parse "/files/{file_path:path}".toList == .error (.invalidParamName "file_path:path".toList)
#guard parse "/x?y".toList == .error (.forbiddenChar '?')
#guard parse "/:x".toList == .error (.reservedPrefix ":x".toList)
#guard parse "items".toList == .error .missingLeadingSlash
#guard parse "/items/{id".toList == .error (.unbalancedBrace "{id".toList)
#guard parse "/items/{}".toList == .error .emptyParamName
#guard parse "/{id}/items/{id}".toList == .error (.duplicateParamName "id".toList)
#guard parse "/a%20b".toList == .error (.forbiddenChar '%')
#guard parse "/café".toList == .error (.forbiddenChar 'é')
-- Precedence: braces are checked before the reserved prefix.
#guard parse "/:{a}".toList == .error (.mixedSegment ":{a}".toList)
#guard parse "/*{a}".toList == .error (.mixedSegment "*{a}".toList)
#guard parse "/:{a".toList == .error (.unbalancedBrace ":{a".toList)

/-- `/{p0}/{p1}/.../{p(n-1)}`. -/
def manyParams (n : Nat) : String :=
  String.join ((List.range n).map fun i => "/{p" ++ toString i ++ "}")

-- The boundary: `maxParams` parameters are accepted, one more is rejected.
#guard (parse (manyParams 25).toList).toBool
#guard (match parse (manyParams 25).toList with
  | .ok t => (paramNames t).length == 25
  | .error _ => false)
#guard parse (manyParams 26).toList == .error (.tooManyParams 26 25)
-- A bad segment and a repeated name are reported before the count.
#guard parse ((manyParams 26) ++ "/x?y").toList == .error (.forbiddenChar '?')
#guard parse ((manyParams 26) ++ "/{p0}").toList == .error (.duplicateParamName "p0".toList)

example : print [.literal "items".toList, .param "id".toList] = "/items/{id}".toList := by decide

end FastapiRustProofs.PathTemplate
