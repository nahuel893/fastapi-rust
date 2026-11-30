/-!
# Cookie header parsing (critical algorithm C7)

A model of `crates/fastapi-rust/src/cookie.rs`. Each Rust function has a Lean
function of the same role, written to follow it step by step:

| Rust                                    | Lean                   |
|-----------------------------------------|------------------------|
| `parse` with `Parse::next`              | `parse`                |
| `header.split(IS_SEMICOLON)`            | `pieces`               |
| `parse_piece`                           | `parsePiece`           |
| `splitn(2, \|byte\| *byte == b'=')`     | `splitEq`              |
| `trim`, `trim_start`, `trim_end`        | `trim`, `trimStart`, `trimEnd` |
| `is_space`                              | `isSpace`              |
| `unquote`                               | `unquote`, `isQuoted`  |
| `serialize`                             | `serialize`, `render`  |

A header is modelled as `List UInt8`, the bytes of a Rust `&[u8]`. What the
model abstracts away: Rust's `Parse` is a lazy iterator of slices borrowed
from the header; the model returns the list of pairs that iterator yields, as
byte lists. `trimEnd` is written as `trimStart` on the reversed bytes, which
removes the same bytes as Rust's loop from the end.

The grammar (module documentation of `cookie.rs`): split on `;`; trim spaces
and tabs from each piece; skip a piece without `=`; the name is the text
before the first `=` and the value the text after it, each trimmed again;
skip an empty name; remove one pair of quotes from a value of at least two
bytes that starts and ends with `"`; keep duplicates.

Theorems: `parse_valid`, `parse_append`, `parse_serialize`,
`parse_serialize_iff`. Each one has a property test of the same name in
`crates/fastapi-rust/tests/cookie.rs`. `parse_serialize_iff` shows that
`WellFormed` is the weakest predicate under which the round trip holds: a
list of pairs comes back unchanged exactly when every pair is well formed.
-/

namespace FastapiRustProofs.Cookie

/-- The bytes of a header, a name or a value (Rust: `&[u8]`). -/
abbrev Bytes := List UInt8

/-- A cookie: its name and its value. -/
abbrev Pair := Bytes × Bytes

def semicolon : UInt8 := 59
def equals : UInt8 := 61
def space : UInt8 := 32
def tab : UInt8 := 9
def quote : UInt8 := 34

/-! ## Trimming (rule 2) -/

/-- Rust: `is_space`. -/
def isSpace (b : UInt8) : Bool := b == space || b == tab

/-- Rust: `trim_start`. -/
def trimStart : Bytes → Bytes
  | [] => []
  | b :: bs => if isSpace b then trimStart bs else b :: bs

/-- Rust: `trim_end`. -/
def trimEnd (s : Bytes) : Bytes := (trimStart s.reverse).reverse

/-- Rust: `trim`. -/
def trim (s : Bytes) : Bytes := trimEnd (trimStart s)

/-! ## Quotes (rule 5) -/

/-- At least two bytes, starting and ending with `"` (Rust: the pattern
`[b'"', inner @ .., b'"']`). -/
def isQuoted (v : Bytes) : Bool :=
  decide (2 ≤ v.length) && v.head? == some quote && v.getLast? == some quote

/-- Rust: `unquote`. -/
def unquote (v : Bytes) : Bytes := if isQuoted v then v.tail.dropLast else v

/-! ## Parsing -/

/-- Puts `b` in front of the first piece. -/
def consHead (b : UInt8) : List Bytes → List Bytes
  | [] => [[b]]
  | p :: ps => (b :: p) :: ps

/-- Rust: `header.split(IS_SEMICOLON)` (rule 1). Like Rust's `split`, the
empty header is one empty piece, and `;` at either end gives an empty piece
there. -/
def pieces : Bytes → List Bytes
  | [] => [[]]
  | b :: bs => if b = semicolon then [] :: pieces bs else consHead b (pieces bs)

/-- Rust: `splitn(2, |byte| *byte == b'=')`: the text before the first `=`
and the text after it, or `none` when there is no `=` (rule 3). -/
def splitEq : Bytes → Option (Bytes × Bytes)
  | [] => none
  | b :: bs => if b = equals then some ([], bs) else (splitEq bs).map (fun h => (b :: h.1, h.2))

/-- Rust: `parse_piece` (rules 2 to 5). -/
def parsePiece (piece : Bytes) : Option Pair :=
  match splitEq (trim piece) with
  | none => none
  | some (n, v) => if trim n = [] then none else some (trim n, unquote (trim v))

/-- Rust: `parse`, collected. Duplicates are kept (rule 6). -/
def parse (header : Bytes) : List Pair := (pieces header).filterMap parsePiece

/-! ## Serializing -/

/-- `name=value`. -/
def render (p : Pair) : Bytes := p.1 ++ equals :: p.2

/-- Rust: `serialize`: the rendered pairs joined with `"; "`. -/
def serialize : List Pair → Bytes
  | [] => []
  | [p] => render p
  | p :: q :: rest => render p ++ semicolon :: space :: serialize (q :: rest)

/-- The pairs `serialize` writes and `parse` reads back unchanged: the name
is not empty, holds no `=` and no `;`, and does not start or end with a space
or a tab; the value holds no `;`, does not start or end with a space or a
tab, and is not quoted. `parse_serialize_iff` proves it is exactly the right
condition, and the vectors at the end of this file break each condition
alone. -/
def WellFormed (p : Pair) : Prop :=
  p.1 ≠ [] ∧ equals ∉ p.1 ∧ semicolon ∉ p.1 ∧ trim p.1 = p.1 ∧
    semicolon ∉ p.2 ∧ trim p.2 = p.2 ∧ isQuoted p.2 = false

instance (p : Pair) : Decidable (WellFormed p) := by
  unfold WellFormed
  infer_instance

/-! ## Facts about bytes -/

theorem isSpace_space : isSpace space = true := by decide
theorem isSpace_equals : isSpace equals = false := by decide
theorem equals_ne_semicolon : equals ≠ semicolon := by decide
theorem space_ne_semicolon : space ≠ semicolon := by decide

/-! ## Trimming -/

theorem trimStart_length_le (s : Bytes) : (trimStart s).length ≤ s.length := by
  induction s with
  | nil => simp [trimStart]
  | cons b bs ih =>
    simp only [trimStart]
    split
    · simp only [List.length_cons]
      omega
    · exact Nat.le_refl _

theorem trimStart_eq_or_lt (s : Bytes) :
    trimStart s = s ∨ (trimStart s).length < s.length := by
  cases s with
  | nil => simp [trimStart]
  | cons b bs =>
    simp only [trimStart]
    split
    · have := trimStart_length_le bs
      right
      simp only [List.length_cons]
      omega
    · left
      rfl

/-- A text that trimming leaves alone does not start with a space or a tab. -/
theorem isSpace_of_trimStart_cons {b : UInt8} {bs : Bytes} (h : trimStart (b :: bs) = b :: bs) :
    isSpace b = false := by
  cases hb : isSpace b with
  | false => rfl
  | true =>
    simp only [trimStart, hb, ite_true] at h
    have := trimStart_length_le bs
    rw [h] at this
    simp only [List.length_cons] at this
    omega

theorem trimStart_append_cons (x y : Bytes) {c : UInt8} (hc : isSpace c = false) :
    trimStart (x ++ c :: y) = trimStart x ++ c :: y := by
  induction x with
  | nil => simp [trimStart, hc]
  | cons b bs ih =>
    simp only [List.cons_append, trimStart]
    split
    · exact ih
    · rfl

theorem trimStart_trimStart (s : Bytes) : trimStart (trimStart s) = trimStart s := by
  induction s with
  | nil => rfl
  | cons b bs ih =>
    simp only [trimStart]
    split
    · exact ih
    · next hb => simp [trimStart, hb]

theorem mem_trimStart {x : UInt8} {s : Bytes} (h : x ∈ trimStart s) : x ∈ s := by
  induction s with
  | nil => simp [trimStart] at h
  | cons b bs ih =>
    simp only [trimStart] at h
    split at h
    · exact List.mem_cons_of_mem _ (ih h)
    · exact h

theorem trimEnd_length_le (s : Bytes) : (trimEnd s).length ≤ s.length := by
  simpa [trimEnd] using trimStart_length_le s.reverse

theorem trimEnd_eq_or_lt (s : Bytes) : trimEnd s = s ∨ (trimEnd s).length < s.length := by
  rcases trimStart_eq_or_lt s.reverse with h | h
  · left
    simp [trimEnd, h]
  · right
    simpa [trimEnd] using h

theorem trimEnd_append_cons (x y : Bytes) {c : UInt8} (hc : isSpace c = false) :
    trimEnd (x ++ c :: y) = x ++ c :: trimEnd y := by
  have : (x ++ c :: y).reverse = y.reverse ++ c :: x.reverse := by simp
  simp only [trimEnd, this, trimStart_append_cons _ _ hc]
  simp

theorem trimEnd_trimEnd (s : Bytes) : trimEnd (trimEnd s) = trimEnd s := by
  simp [trimEnd, trimStart_trimStart]

theorem mem_trimEnd {x : UInt8} {s : Bytes} (h : x ∈ trimEnd s) : x ∈ s := by
  simp only [trimEnd, List.mem_reverse] at h
  exact List.mem_reverse.mp (mem_trimStart h)

theorem trim_length_le (s : Bytes) : (trim s).length ≤ s.length :=
  Nat.le_trans (trimEnd_length_le _) (trimStart_length_le s)

theorem mem_trim {x : UInt8} {s : Bytes} (h : x ∈ trim s) : x ∈ s :=
  mem_trimStart (mem_trimEnd h)

/-- Trimming twice is trimming once. -/
theorem trim_trim (s : Bytes) : trim (trim s) = trim s := by
  unfold trim
  cases ht : trimStart s with
  | nil => rfl
  | cons c cs =>
    have hc : isSpace c = false := by
      apply isSpace_of_trimStart_cons
      rw [← ht, trimStart_trimStart]
    have hend : ∀ y, trimEnd (c :: y) = c :: trimEnd y := fun y => by
      simpa using trimEnd_append_cons [] y hc
    rw [hend]
    simp only [trimStart, hc, Bool.false_eq_true, ite_false]
    rw [hend, trimEnd_trimEnd]

/-- A trimmed text is left alone by both halves of trimming. -/
theorem trim_eq_self {s : Bytes} (h : trim s = s) : trimStart s = s ∧ trimEnd s = s := by
  have hstart : trimStart s = s := by
    rcases trimStart_eq_or_lt s with hs | hs
    · exact hs
    · have := trimEnd_length_le (trimStart s)
      have hlen : (trim s).length = s.length := by rw [h]
      simp only [trim] at hlen
      omega
  refine ⟨hstart, ?_⟩
  simpa [trim, hstart] using h

/-! ## Quotes -/

theorem mem_unquote {x : UInt8} {v : Bytes} (h : x ∈ unquote v) : x ∈ v := by
  unfold unquote at h
  split at h
  · exact (List.tail_sublist v).subset ((List.dropLast_sublist _).subset h)
  · exact h

theorem unquote_length_lt {v : Bytes} (h : isQuoted v = true) :
    (unquote v).length < v.length := by
  have hlen : 2 ≤ v.length := by
    simp only [isQuoted, Bool.and_eq_true, decide_eq_true_eq] at h
    exact h.1.1
  simp only [unquote, h, ite_true, List.length_dropLast, List.length_tail]
  omega

/-! ## Pieces -/

theorem consHead_ne_nil (b : UInt8) (ps : List Bytes) : consHead b ps ≠ [] := by
  cases ps <;> simp [consHead]

theorem pieces_ne_nil (s : Bytes) : pieces s ≠ [] := by
  cases s with
  | nil => simp [pieces]
  | cons b bs =>
    simp only [pieces]
    split
    · simp
    · exact consHead_ne_nil _ _

theorem consHead_append (b : UInt8) {ps : List Bytes} (h : ps ≠ []) (qs : List Bytes) :
    consHead b (ps ++ qs) = consHead b ps ++ qs := by
  cases ps with
  | nil => contradiction
  | cons p ps => rfl

/-- Splitting `a`, `;`, `b` gives the pieces of `a` then those of `b`. -/
theorem pieces_append (a b : Bytes) : pieces (a ++ semicolon :: b) = pieces a ++ pieces b := by
  induction a with
  | nil => simp [pieces]
  | cons c cs ih =>
    simp only [List.cons_append, pieces]
    split
    · simp [ih]
    · rw [ih, consHead_append _ (pieces_ne_nil cs)]

/-- No piece holds a `;`. -/
theorem semicolon_not_mem_pieces (s : Bytes) : ∀ p ∈ pieces s, semicolon ∉ p := by
  induction s with
  | nil => simp [pieces]
  | cons b bs ih =>
    simp only [pieces]
    split
    · intro p hp
      rcases List.mem_cons.mp hp with rfl | hp
      · simp
      · exact ih p hp
    · next hb =>
      intro p hp
      cases hps : pieces bs with
      | nil => exact absurd hps (pieces_ne_nil bs)
      | cons q qs =>
        rw [hps] at ih
        simp only [hps, consHead, List.mem_cons] at hp
        rcases hp with rfl | hp
        · intro hm
          rcases List.mem_cons.mp hm with he | hm
          · exact hb he.symm
          · exact ih q List.mem_cons_self hm
        · exact ih p (List.mem_cons_of_mem _ hp)

/-- A text with no `;` is one piece. -/
theorem pieces_of_not_mem {s : Bytes} (h : semicolon ∉ s) : pieces s = [s] := by
  induction s with
  | nil => rfl
  | cons b bs ih =>
    have hb : b ≠ semicolon := fun e => h (e ▸ List.mem_cons_self)
    have hbs : semicolon ∉ bs := fun hm => h (List.mem_cons_of_mem _ hm)
    simp [pieces, hb, ih hbs, consHead]

/-! ## The first `=` -/

theorem splitEq_eq_some {x n v : Bytes} (h : splitEq x = some (n, v)) :
    x = n ++ equals :: v ∧ equals ∉ n := by
  induction x generalizing n with
  | nil => simp [splitEq] at h
  | cons b bs ih =>
    simp only [splitEq] at h
    split at h
    · next hb =>
      simp only [Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨rfl, rfl⟩ := h
      simp [hb]
    · next hb =>
      cases hs : splitEq bs with
      | none => simp [hs] at h
      | some r =>
        simp only [hs, Option.map_some, Option.some.injEq, Prod.mk.injEq] at h
        obtain ⟨rfl, rfl⟩ := h
        obtain ⟨hx, hn⟩ := ih hs
        refine ⟨by simp [hx], ?_⟩
        intro hm
        rcases List.mem_cons.mp hm with he | hm
        · exact hb he.symm
        · exact hn hm

theorem splitEq_append {n : Bytes} (h : equals ∉ n) (v : Bytes) :
    splitEq (n ++ equals :: v) = some (n, v) := by
  induction n with
  | nil => simp [splitEq]
  | cons b bs ih =>
    have hb : b ≠ equals := fun e => h (e ▸ List.mem_cons_self)
    have hbs : equals ∉ bs := fun hm => h (List.mem_cons_of_mem _ hm)
    simp [splitEq, hb, ih hbs]

/-! ## What a parsed pair is -/

/-- What every parsed pair satisfies: the four facts of `parse_valid`, and a
trimmed name. -/
theorem parse_mem {s : Bytes} {p : Pair} (h : p ∈ parse s) :
    p.1 ≠ [] ∧ equals ∉ p.1 ∧ semicolon ∉ p.1 ∧ trim p.1 = p.1 ∧ semicolon ∉ p.2 := by
  obtain ⟨piece, hpiece, hparse⟩ := List.mem_filterMap.mp h
  have hsemi := semicolon_not_mem_pieces s piece hpiece
  unfold parsePiece at hparse
  split at hparse
  · simp at hparse
  · next n v hsplit =>
    split at hparse
    · simp at hparse
    · next hne =>
      simp only [Option.some.injEq] at hparse
      subst hparse
      obtain ⟨hx, hn⟩ := splitEq_eq_some hsplit
      have hnotin : semicolon ∉ n ++ equals :: v := fun hm => hsemi (mem_trim (hx ▸ hm))
      have hsn : semicolon ∉ n := fun hm => hnotin (List.mem_append_left _ hm)
      have hsv : semicolon ∉ v :=
        fun hm => hnotin (List.mem_append_right _ (List.mem_cons_of_mem _ hm))
      exact ⟨hne, fun hm => hn (mem_trim hm), fun hm => hsn (mem_trim hm), trim_trim n,
        fun hm => hsv (mem_trim (mem_unquote hm))⟩

/-! ## Several lines -/

/-- Parsing `a`, `;`, `b` gives the pairs of `a` then those of `b`: several
`Cookie` lines read as one line joined with `;`. -/
theorem parse_append (a b : Bytes) : parse (a ++ semicolon :: b) = parse a ++ parse b := by
  simp [parse, pieces_append, List.filterMap_append]

/-! ## Serializing then parsing -/

theorem parse_nil : parse [] = [] := rfl

theorem parsePiece_space (q : Bytes) : parsePiece (space :: q) = parsePiece q := by
  have : trim (space :: q) = trim q := by simp [trim, trimStart, isSpace_space]
  simp only [parsePiece, this]

/-- A space before the header changes nothing. -/
theorem parse_space (s : Bytes) : parse (space :: s) = parse s := by
  have hpieces : pieces (space :: s) = consHead space (pieces s) := by
    simp [pieces, space_ne_semicolon]
  cases hs : pieces s with
  | nil => exact absurd hs (pieces_ne_nil s)
  | cons q qs =>
    simp only [parse, hpieces, hs, consHead, List.filterMap_cons, parsePiece_space]


/-- What one rendered pair parses to when its name could be a parsed name
(`parse_mem`) and its value holds no `;`: the same name, and the value
trimmed and unquoted. -/
theorem parse_render {n v : Bytes} (hne : n ≠ []) (heq : equals ∉ n) (hsn : semicolon ∉ n)
    (htrim : trim n = n) (hsv : semicolon ∉ v) :
    parse (render (n, v)) = [(n, unquote (trim (trimEnd v)))] := by
  have hnotin : semicolon ∉ n ++ equals :: v := by
    simp only [List.mem_append, List.mem_cons, not_or]
    exact ⟨hsn, fun e => equals_ne_semicolon e.symm, hsv⟩
  have hstart := (trim_eq_self htrim).1
  have hpiece : trim (n ++ equals :: v) = n ++ equals :: trimEnd v := by
    simp only [trim, trimStart_append_cons _ _ isSpace_equals, hstart,
      trimEnd_append_cons _ _ isSpace_equals]
  simp only [parse, render, pieces_of_not_mem hnotin, List.filterMap_cons, List.filterMap_nil,
    parsePiece, hpiece, splitEq_append heq, htrim, hne, ite_false]

/-- Serializing `p :: ps` then parsing gives the pairs of `p`, then those of
`ps`. -/
theorem parse_serialize_cons (p : Pair) (ps : List Pair) :
    parse (serialize (p :: ps)) = parse (render p) ++ parse (serialize ps) := by
  cases ps with
  | nil => simp [serialize, parse_nil]
  | cons q rest =>
    simp only [serialize]
    rw [parse_append, parse_space]

/-- A well-formed value comes back from `parse_render` unchanged. -/
theorem value_of_wellFormed {v : Bytes} (htrim : trim v = v) (hq : isQuoted v = false) :
    unquote (trim (trimEnd v)) = v := by
  have hend := (trim_eq_self htrim).2
  simp [hend, htrim, unquote, hq]

/-- A value that comes back from `parse_render` unchanged is well formed. -/
theorem wellFormed_of_value {v : Bytes} (h : unquote (trim (trimEnd v)) = v) :
    trim v = v ∧ isQuoted v = false := by
  have hle : (trim (trimEnd v)).length ≤ v.length :=
    Nat.le_trans (trim_length_le _) (trimEnd_length_le v)
  have hq : isQuoted (trim (trimEnd v)) = false := by
    cases hq : isQuoted (trim (trimEnd v)) with
    | false => rfl
    | true =>
      have := unquote_length_lt hq
      rw [h] at this
      omega
  have hw : trim (trimEnd v) = v := by simpa [unquote, hq] using h
  have hend : trimEnd v = v := by
    rcases trimEnd_eq_or_lt v with he | hlt
    · exact he
    · have := trim_length_le (trimEnd v)
      rw [hw] at this
      omega
  rw [hend] at hw hq
  rw [hw] at hq
  exact ⟨hw, hq⟩

theorem parse_render_wellFormed {p : Pair} (h : WellFormed p) : parse (render p) = [p] := by
  obtain ⟨n, v⟩ := p
  obtain ⟨hne, heq, hsn, htn, hsv, htv, hq⟩ := h
  rw [parse_render hne heq hsn htn hsv, value_of_wellFormed htv hq]

/-- `parse (serialize ps)` when every name could be a parsed name and no
value holds `;`. -/
theorem parse_serialize_map {ps : List Pair}
    (h : ∀ p ∈ ps,
      p.1 ≠ [] ∧ equals ∉ p.1 ∧ semicolon ∉ p.1 ∧ trim p.1 = p.1 ∧ semicolon ∉ p.2) :
    parse (serialize ps) = ps.map (fun p => (p.1, unquote (trim (trimEnd p.2)))) := by
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    obtain ⟨n, v⟩ := p
    obtain ⟨hne, heq, hsn, htn, hsv⟩ := h (n, v) List.mem_cons_self
    rw [parse_serialize_cons, parse_render hne heq hsn htn hsv,
      ih (fun q hq => h q (List.mem_cons_of_mem _ hq))]
    simp

theorem eq_of_map_eq_self {α : Type} {f : α → α} :
    ∀ {l : List α}, l.map f = l → ∀ x ∈ l, f x = x
  | [], _ => by simp
  | a :: l, h => by
    simp only [List.map_cons, List.cons.injEq] at h
    intro x hx
    rcases List.mem_cons.mp hx with rfl | hx
    · exact h.1
    · exact eq_of_map_eq_self h.2 x hx

/-! ## Theorems -/

/-- No parsed name is empty or holds `=` or `;`, and no parsed value holds
`;`. -/
theorem parse_valid {s : Bytes} {p : Pair} (h : p ∈ parse s) :
    p.1 ≠ [] ∧ equals ∉ p.1 ∧ semicolon ∉ p.1 ∧ semicolon ∉ p.2 :=
  let ⟨h1, h2, h3, _, h5⟩ := parse_mem h
  ⟨h1, h2, h3, h5⟩

/-- Serializing well-formed pairs then parsing gives the pairs back. -/
theorem parse_serialize {ps : List Pair} (h : ∀ p ∈ ps, WellFormed p) :
    parse (serialize ps) = ps := by
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    rw [parse_serialize_cons, parse_render_wellFormed (h p List.mem_cons_self),
      ih (fun q hq => h q (List.mem_cons_of_mem _ hq))]
    rfl

/-- The round trip holds exactly for lists of well-formed pairs, so
`WellFormed` is the weakest condition under which it holds. -/
theorem parse_serialize_iff (ps : List Pair) :
    parse (serialize ps) = ps ↔ ∀ p ∈ ps, WellFormed p := by
  constructor
  · intro h
    have hfacts : ∀ p ∈ ps,
        p.1 ≠ [] ∧ equals ∉ p.1 ∧ semicolon ∉ p.1 ∧ trim p.1 = p.1 ∧ semicolon ∉ p.2 := by
      intro p hp
      apply parse_mem (s := serialize ps)
      rw [h]
      exact hp
    have hmap := parse_serialize_map hfacts
    rw [h] at hmap
    intro p hp
    have hg := eq_of_map_eq_self hmap.symm p hp
    obtain ⟨n, v⟩ := p
    simp only [Prod.mk.injEq, true_and] at hg
    obtain ⟨hne, heq, hsn, htn, hsv⟩ := hfacts (n, v) hp
    obtain ⟨htv, hq⟩ := wellFormed_of_value hg
    exact ⟨hne, heq, hsn, htn, hsv, htv, hq⟩
  · exact parse_serialize

/-! ## Shared vectors

The same examples are unit tests in `crates/fastapi-rust/tests/cookie.rs`. -/

/-- The bytes of a string. -/
def b (s : String) : Bytes := s.toUTF8.data.toList

-- Rules 1 to 3: splitting, trimming spaces and tabs only, the first `=`.
#guard parse (b "a=1; b=2") == [(b "a", b "1"), (b "b", b "2")]
#guard parse (b "") == []
#guard parse (b ";;a=1;;b=2;") == [(b "a", b "1"), (b "b", b "2")]
#guard parse (b " \ta \t= \t1\t ") == [(b "a", b "1")]
#guard parse (b "\na=1\r") == [(b "\na", b "1\r")]
#guard parse (b "a; b=2; c") == [(b "b", b "2")]
#guard parse (b "a=b=c") == [(b "a", b "b=c")]
#guard parse (b "a=; b= ") == [(b "a", b ""), (b "b", b "")]
-- Rule 4: empty names.
#guard parse (b "=1; \t=2; b=3") == [(b "b", b "3")]
-- Rule 5: one pair of quotes, removed after trimming and splitting.
#guard parse (b "a=\"x y\"") == [(b "a", b "x y")]
#guard parse (b "a= \" x \" ") == [(b "a", b " x ")]
#guard parse (b "a=\"\"") == [(b "a", b "")]
#guard parse (b "a=\"\"x\"\"") == [(b "a", b "\"x\"")]
#guard parse (b "a=\"; b=\"x; c=x\"") == [(b "a", b "\""), (b "b", b "\"x"), (b "c", b "x\"")]
#guard parse (b "a=\"x;y\"") == [(b "a", b "\"x")]
#guard parse (b "a=\"x;y=\"") == [(b "a", b "\"x"), (b "y", b "\"")]
#guard parse (b "a=%20; b=\"\\073\"") == [(b "a", b "%20"), (b "b", b "\\073")]
-- Rule 6: duplicates.
#guard parse (b "a=1; a=2") == [(b "a", b "1"), (b "a", b "2")]
-- Bytes that are not UTF-8: `\xff=\xfe\x80; b=\xc3`.
#guard parse [0xff, 61, 0xfe, 0x80, 59, 32, 98, 61, 0xc3] == [([0xff], [0xfe, 0x80]), (b "b", [0xc3])]

-- `serialize`.
#guard serialize [] == []
#guard serialize [(b "a", b "1")] == b "a=1"
#guard serialize [(b "a", b "1"), (b "b", b "")] == b "a=1; b="

-- Well-formed pairs round trip.
#guard parse (serialize [(b "a", b "1"), (b "a b", b "x=y \" z"), ([0xff], b ""),
  (b "a", b "\""), (b "a", b "\"x")]) ==
  [(b "a", b "1"), (b "a b", b "x=y \" z"), ([0xff], b ""), (b "a", b "\""), (b "a", b "\"x")]
example : WellFormed (b "a b", b "x=y \" z") := by decide

/-- Breaking one condition of `WellFormed` alone breaks the round trip. -/
def breaksRoundTrip (p : Pair) : Bool :=
  !decide (WellFormed p) && parse (serialize [p]) != [p]

-- The name is not empty.
#guard breaksRoundTrip (b "", b "1")
-- It holds no `=`.
#guard breaksRoundTrip (b "a=b", b "1")
-- It holds no `;`.
#guard breaksRoundTrip (b "a;b", b "1")
-- It does not start or end with a space or a tab.
#guard [b " a", b "a ", b "\ta", b "a\t"].all (fun n => breaksRoundTrip (n, b "1"))
-- The value holds no `;`.
#guard breaksRoundTrip (b "a", b "1;2")
-- It does not start or end with a space or a tab.
#guard [b " 1", b "1 ", b "\t1", b "1\t", b " "].all (fun v => breaksRoundTrip (b "a", v))
-- It is not quoted.
#guard [b "\"1\"", b "\"\""].all (fun v => breaksRoundTrip (b "a", v))

end FastapiRustProofs.Cookie
