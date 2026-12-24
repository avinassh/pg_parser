/-
How the proofs run scan.l's machine: a turn at a time (`run_go`, `run_stop`),
each turn from what flex chooses there (`step_eq`), and the choice from the
states of flex's automaton (`Start.after`).
-/
import PgLexer.Proofs.Classes
import PgLexer.Spec.Machine
open Aeneas Aeneas.Std Result pg_lexer Flex

namespace ScanL

/-! ### Turns -/

theorem run_go {c : Ctx} {st st' : St} (h : step c st = some (.go st')) : run c st = run c st' := by
  rw [run.eq_def, h]

theorem run_stop {c : Ctx} {st : St} {o : Outcome} (h : step c st = some (.stop o)) :
    run c st = some o := by
  rw [run.eq_def, h]

/-- What is left of a run after an action. -/
def after (c : Ctx) : Step → Option Outcome
  | .go st => run c st
  | .stop o => some o

theorem run_step {c : Ctx} {st : St} {a : Step} (h : step c st = some a) :
    run c st = after c a := by
  cases a with
  | go st' => exact run_go h
  | stop o => exact run_stop h

theorem step_eof {c : Ctx} {st : St} (h : c.src.length ≤ st.pos) : step c st = eofAction c st := by
  unfold step; rw [List.drop_eq_nil_of_le h]

theorem run_eof {c : Ctx} {st : St} {a : Step} (h : c.src.length ≤ st.pos)
    (ha : eofAction c st = some a) : run c st = after c a :=
  run_step (by rw [step_eof h, ha])

theorem step_eq {c : Ctx} {st : St} {k n : Nat} {p : Pat} (hlt : st.pos < c.src.length)
    (h : choose (st.start.pats.map Pat.re) (c.src.drop st.pos) = some (k, n))
    (hp : st.start.pats[k]? = some p) :
    step c st = action c st p ((c.src.drop st.pos).take n) := by
  unfold step
  split
  · next he => rw [List.drop_eq_nil_iff] at he; omega
  · simp [h, hp]

/-! ### The states of flex's automaton -/

/-- The rules of a start condition that can still match after the bytes `w`. -/
def Start.after (s : Start) (w : List Nat) : Alive :=
  w.foldl (fun a c => a.next c) (.init (s.pats.map Pat.re))

theorem choose_eq (s : Start) (w : List U8) :
    choose (s.pats.map Pat.re) w = scan (s.after []) none 0 w := choose_eq_scan _ _

/-- One more byte. -/
theorem after_next (s : Start) (w : List Nat) (c : Nat) :
    (s.after w).next c = s.after (w ++ [c]) := by
  simp [Start.after, List.foldl_append]

/-- Check a fact about every byte on the 256 of them. -/
macro "each_byte" : tactic => `(tactic| (apply forall_u8; decide +kernel))

/-- Does a byte with the property `p`, after `w`, lead to one of the states `S`? -/
def enters (s : Start) (w : List Nat) (p : U8 → Bool) (S : List Alive) : Bool :=
  (List.range 256).all fun n => !p ⟨BitVec.ofNat 8 n⟩ || S.contains (s.after (w ++ [n]))

theorem mem_of_enters {s : Start} {w : List Nat} {p : U8 → Bool} {S : List Alive}
    (h : enters s w p S = true) {c : U8} (hc : p c = true) : s.after (w ++ [c.val]) ∈ S := by
  simp only [enters, List.all_eq_true] at h
  have := h c.val (by simp [List.mem_range]; scalar_tac)
  rw [Classes.ofNat_val] at this
  simpa [hc] using this

/-! The automaton over the input, from an offset. `choice` is what flex chooses
at `i`: the number of the rule, and the length of its match. -/

/-- What flex chooses in `s` at offset `i`. -/
def choice (s : Start) (src : List U8) (i : Nat) : Option (Nat × Nat) :=
  scan (s.after []) none 0 (src.drop i)

/-- It reads the byte `b`. -/
theorem scan_byte {s : Start} {w : List Nat} {src : List U8} {i : Nat} {b : U8}
    (hb : byteAt src i = b) (h0 : b ≠ 0#u8) (best : Option (Nat × Nat)) (n : Nat) :
    scan (s.after w) best n (src.drop i) =
      scan (s.after (w ++ [b.val])) (((s.after w).accept.map (·, n)).or best) (n + 1)
        (src.drop (i + 1)) := by
  have hlt : i < src.length := by
    by_contra h; exact h0 (by rw [← hb]; exact byteAt_of_le (by omega))
  rw [drop_eq_cons hlt, scan, after_next, hb]

/-- It reads whatever byte is there, in whichever state of `S`. -/
theorem scan_byte_in {a : Alive} {src : List U8} {i : Nat} (hlt : i < src.length)
    (best : Option (Nat × Nat)) (n : Nat) :
    scan a best n (src.drop i) =
      scan (a.next (byteAt src i).val) ((a.accept.map (·, n)).or best) (n + 1)
        (src.drop (i + 1)) := by
  rw [drop_eq_cons hlt, scan]

/-- Do all the rules end after `w` when a byte with the property `p` comes? -/
def dies (s : Start) (w : List Nat) (p : U8 → Bool) : Bool :=
  (List.range 256).all fun n => !p ⟨BitVec.ofNat 8 n⟩ || (s.after (w ++ [n])).isEmpty

/-- All the rules end after `w`: the best match so far is the choice. -/
theorem scan_dies {s : Start} {w : List Nat} {p : U8 → Bool} (h : dies s w p = true)
    {src : List U8} {i : Nat} (hp : i < src.length → p (byteAt src i) = true)
    (best : Option (Nat × Nat)) (n : Nat) :
    scan (s.after w) best n (src.drop i) = ((s.after w).accept.map (·, n)).or best := by
  by_cases hlt : i < src.length
  · simp only [dies, List.all_eq_true] at h
    have := h (byteAt src i).val (by simp [List.mem_range]; scalar_tac)
    rw [Classes.ofNat_val] at this
    simp only [hp hlt, Bool.not_true, Bool.false_or, List.isEmpty_iff] at this
    rw [scan_byte_in hlt, after_next, this, scan_nil_alive]
  · rw [List.drop_eq_nil_of_le (by omega), scan]

/-- A turn: the action of the rule that flex chooses, on the bytes that it
matches. -/
theorem turn {c : Ctx} {st : St} {k n : Nat} {p : Pat}
    (h : choice st.start c.src st.pos = some (k, n)) (hn : 0 < n)
    (hp : st.start.pats[k]? = some p) :
    step c st = action c st p ((c.src.drop st.pos).take n) ∧
      ((c.src.drop st.pos).take n).length = n ∧ st.pos + n ≤ c.src.length := by
  rw [choice, ← choose_eq] at h
  have hle := choose_le h
  simp only [List.length_drop] at hle
  refine ⟨step_eq (by omega) h hp, ?_, by omega⟩
  simp only [List.length_take, List.length_drop]; omega

/-- A match is no longer than what is left of the input. -/
theorem choice_le {s : Start} {src : List U8} {i k n : Nat} (h : choice s src i = some (k, n)) :
    n ≤ src.length - i := by
  rw [choice, ← choose_eq] at h
  simpa using choose_le h

/-- A turn in INITIAL. -/
theorem turn_initial {c : Ctx} {st : St} {k n : Nat} {p : Pat} (hs : st.start = .initial)
    (h : choice .initial c.src st.pos = some (k, n)) (hn : 0 < n)
    (hp : Start.initial.pats[k]? = some p) :
    step c st = initialAction c { st with pos := st.pos + n } st.pos p
      ((c.src.drop st.pos).take n) := by
  obtain ⟨h1, h2, -⟩ := turn (c := c) (st := st) (by rw [hs]; exact h) hn (by rw [hs]; exact hp)
  rw [h1, action, h2, hs]

theorem turn_xc {c : Ctx} {st : St} {k n : Nat} {p : Pat} (hs : st.start = .xc)
    (h : choice .xc c.src st.pos = some (k, n)) (hn : 0 < n) (hp : Start.xc.pats[k]? = some p) :
    step c st = xcAction { st with pos := st.pos + n } st.pos p := by
  obtain ⟨h1, h2, -⟩ := turn (c := c) (st := st) (by rw [hs]; exact h) hn (by rw [hs]; exact hp)
  rw [h1, action, h2, hs]

/-! ### What the scanner's answer has to be -/

/-- The value of a token, as `yylval` has it. -/
def valOf (src buf : List U8) : token.TokenValue → Val
  | .None => .none
  | .Int i => .int i.val
  | .Keyword k => .keyword k
  | .Str (.Source s l) => .str ((src.drop s.val).take l.val)
  | .Str (.Buffer s l) => .str ((buf.drop s.val).take l.val)

/-- The span of a string value lies inside the text it points into. -/
def spanOk (src buf : List U8) : token.TokenValue → Prop
  | .Str (.Source s l) => s.val + l.val ≤ src.length
  | .Str (.Buffer s l) => s.val + l.val ≤ buf.length
  | _ => True

/-- A state between two tokens, or before the first. -/
structure Idle (st : St) (pos : Nat) : Prop where
  start : st.start = .initial
  pos : st.pos = pos
  notices : st.notices = []

/-- From any state that flex can be in between two tokens, at `pos`, the call
of `core_yylex` ends in `o`. -/
def Answers (c : Ctx) (pos : Nat) (o : Outcome) : Prop := ∀ st, Idle st pos → run c st = some o

/-- The bytes of a `str`, which is how Aeneas models it. -/
def strBytes (s : Str) : Slice U8 := s

theorem as_bytes_eq (s : Str) : core.str.Str.as_bytes s = ok (strBytes s) := rfl

theorem bytes_eq (self : lexer.Lexer) : lexer.Lexer.bytes self = ok (strBytes self.src) := rfl

/-- The input of a scanner. -/
abbrev text (self : lexer.Lexer) : List U8 := (strBytes self.src).val

/-- The context of a call of the scanner. -/
abbrev ctx (self : lexer.Lexer) : Ctx := ⟨self.cfg, text self⟩

/-- `r`, `self'` and `sink'` are the outcome `o`: the same token with the same
value, or the same error, after the same notices. -/
structure Matches (self : lexer.Lexer) (start : Nat) (sink : token.Sink) (o : Outcome)
    (r : core.result.Result token.Token diag.PgError) (self' : lexer.Lexer)
    (sink' : token.Sink) : Prop where
  src : self'.src = self.src
  cfg : self'.cfg = self.cfg
  notices : sink'.notices.val = sink.notices.val ++ o.notices
  /-- The texts of earlier tokens stay where they are. -/
  buf : sink.buf.val <+: sink'.buf.val
  result : match r, o.result with
    | .Ok t, .Ok t' => t'.code = t.code ∧ t'.yylloc = t.start.val ∧ t'.pos = t.end.val ∧
        self'.pos.val = t.end.val ∧ t.end.val ≤ (text self).length ∧
        t'.val = valOf (text self) sink'.buf.val t.value ∧
        spanOk (text self) sink'.buf.val t.value ∧
        /- The scanner writes no more than it reads. -/
        sink'.buf.val.length + start ≤ sink.buf.val.length + t.end.val ∧
        o.notices.length + start ≤ t.end.val
    | .Err e, .Err e' => e' = e
    | _, _ => False

/-- The functions that lex one token answer what scan.l's machine does. -/
def Lexes (self : lexer.Lexer) (start : Nat) (sink : token.Sink)
    (r : core.result.Result token.Token diag.PgError) (self' : lexer.Lexer)
    (sink' : token.Sink) : Prop :=
  ∃ o, Answers (ctx self) start o ∧ Matches self start sink o r self' sink'

/-- What the scanner may assume of its input. `Lexer::new` cuts the source at
the first NUL, and `next_token` refuses a longer one than PostgreSQL can hold. -/
structure Input (s : List U8) : Prop where
  noNul : NoNul s
  len : s.length ≤ 2 ^ 30 - 3

/-- Room in the caller's buffer and list, so that offsets fit in a `u32`. A
token takes no more of it than it is long, so what is left is enough for the
rest of the input (`Matches.room`). -/
structure Room (s : List U8) (pos : Nat) (sink : token.Sink) : Prop where
  buf : sink.buf.val.length + (s.length - pos) < 2 ^ 32
  notices : sink.notices.val.length + (s.length - pos) < 2 ^ 32

theorem Matches.room {self self' : lexer.Lexer} {start : Nat} {sink sink' : token.Sink}
    {o : Outcome} {t : token.Token} (h : Matches self start sink o (.Ok t) self' sink')
    (hr : Room (text self) start sink) : Room (text self') t.end.val sink' := by
  obtain ⟨h1, -, h3, -, h5⟩ := h
  obtain ⟨r1, r2⟩ := hr
  unfold text at *
  rw [h1]
  obtain ⟨res, notices⟩ := o
  cases res with
  | Err e => exact h5.elim
  | Ok t' =>
    obtain ⟨-, -, -, -, h6, -, -, h7, h8⟩ := h5
    constructor
    · omega
    · simp only at h3 h8
      rw [h3, List.length_append]; omega

end ScanL
