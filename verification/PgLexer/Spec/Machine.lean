/-
`core_yylex` as scan.l defines it: flex's machine, scan.l's patterns, and its
actions.

This file is the specification of the scanner. The patterns and the order of
the rules are not in it: `ScanL.lean` reads them from the vendored scan.l, and
`rules_are_scan_l`, below, checks the names this file gives them against that.
The actions are transcribed by hand from the C, each under its line.
`L443` is a line of vendor/postgres/pg18/src/backend/parser/scan.l.

What an action does that shows in the parser's output is in it. What does not
is left out: allocation, except where its limits raise an error; `pfree`; and
`ScanKeywordLookup`, which is `Keywords.lookup`.
-/
import PgLexer.Spec.ScanL
import PgLexer.Code.FunsExternal
open Aeneas Aeneas.Std pg_lexer

deriving instance DecidableEq for config.BackslashQuote

namespace ScanL

/-! ### Names for scan.l's start conditions and patterns -/

/-- The start conditions (scan.l L163-L188). -/
inductive Start
  | initial | xb | xc | xd | xh | xq | xqs | xe | xdolq | xui | xus | xeu
  deriving DecidableEq, Repr

def Start.name : Start → String
  | .initial => "INITIAL" | .xb => "xb" | .xc => "xc" | .xd => "xd" | .xh => "xh" | .xq => "xq"
  | .xqs => "xqs" | .xe => "xe" | .xdolq => "xdolq" | .xui => "xui" | .xus => "xus" | .xeu => "xeu"

/-- The patterns of scan.l's rules. Most rules are one name in braces; `stars`
is `\*+`, `dot` is `.` and `newlineChar` is `\n`. -/
inductive Pat
  | whitespace | xcstart | xcstop | xcinside | op_chars | stars
  | xbstart | xbinside | xhstart | xhinside | xnstart | xqstart | xestart | xusstart
  | quote | quotecontinue | quotecontinuefail | other
  | xqdouble | xqinside | xeinside | xeunicode | dot | newlineChar | xeunicodefail
  | xeescape | xeoctesc | xehexesc
  | dolqdelim | dolqfailed | dolqinside
  | xdstart | xuistart | xdstop | dquote | xddouble | xdinside | xufailed
  | typecast | dot_dot | colon_equals | equals_greater | less_equals | greater_equals
  | less_greater | not_equals | self | operator
  | param | param_junk
  | decinteger | hexinteger | octinteger | bininteger | hexfail | octfail | binfail
  | numeric | numericfail | real | realfail | integer_junk | numeric_junk | real_junk
  | identifier
  deriving DecidableEq, Repr

/-- The pattern as scan.l writes it, and the pattern. -/
def Pat.def : Pat → String × Flex.Re
  | .whitespace => ("{whitespace}", ScanL.whitespace)
  | .xcstart => ("{xcstart}", ScanL.xcstart)
  | .xcstop => ("{xcstop}", ScanL.xcstop)
  | .xcinside => ("{xcinside}", ScanL.xcinside)
  | .op_chars => ("{op_chars}", ScanL.op_chars)
  | .stars => ("\\*+", .plus (.chr 42))
  | .xbstart => ("{xbstart}", ScanL.xbstart)
  | .xbinside => ("{xbinside}", ScanL.xbinside)
  | .xhstart => ("{xhstart}", ScanL.xhstart)
  | .xhinside => ("{xhinside}", ScanL.xhinside)
  | .xnstart => ("{xnstart}", ScanL.xnstart)
  | .xqstart => ("{xqstart}", ScanL.xqstart)
  | .xestart => ("{xestart}", ScanL.xestart)
  | .xusstart => ("{xusstart}", ScanL.xusstart)
  | .quote => ("{quote}", ScanL.quote)
  | .quotecontinue => ("{quotecontinue}", ScanL.quotecontinue)
  | .quotecontinuefail => ("{quotecontinuefail}", ScanL.quotecontinuefail)
  | .other => ("{other}", ScanL.other)
  | .xqdouble => ("{xqdouble}", ScanL.xqdouble)
  | .xqinside => ("{xqinside}", ScanL.xqinside)
  | .xeinside => ("{xeinside}", ScanL.xeinside)
  | .xeunicode => ("{xeunicode}", ScanL.xeunicode)
  | .dot => (".", .cls true [(10, 10)])
  | .newlineChar => ("\\n", .chr 10)
  | .xeunicodefail => ("{xeunicodefail}", ScanL.xeunicodefail)
  | .xeescape => ("{xeescape}", ScanL.xeescape)
  | .xeoctesc => ("{xeoctesc}", ScanL.xeoctesc)
  | .xehexesc => ("{xehexesc}", ScanL.xehexesc)
  | .dolqdelim => ("{dolqdelim}", ScanL.dolqdelim)
  | .dolqfailed => ("{dolqfailed}", ScanL.dolqfailed)
  | .dolqinside => ("{dolqinside}", ScanL.dolqinside)
  | .xdstart => ("{xdstart}", ScanL.xdstart)
  | .xuistart => ("{xuistart}", ScanL.xuistart)
  | .xdstop => ("{xdstop}", ScanL.xdstop)
  | .dquote => ("{dquote}", ScanL.dquote)
  | .xddouble => ("{xddouble}", ScanL.xddouble)
  | .xdinside => ("{xdinside}", ScanL.xdinside)
  | .xufailed => ("{xufailed}", ScanL.xufailed)
  | .typecast => ("{typecast}", ScanL.typecast)
  | .dot_dot => ("{dot_dot}", ScanL.dot_dot)
  | .colon_equals => ("{colon_equals}", ScanL.colon_equals)
  | .equals_greater => ("{equals_greater}", ScanL.equals_greater)
  | .less_equals => ("{less_equals}", ScanL.less_equals)
  | .greater_equals => ("{greater_equals}", ScanL.greater_equals)
  | .less_greater => ("{less_greater}", ScanL.less_greater)
  | .not_equals => ("{not_equals}", ScanL.not_equals)
  | .self => ("{self}", ScanL.self)
  | .operator => ("{operator}", ScanL.operator)
  | .param => ("{param}", ScanL.param)
  | .param_junk => ("{param_junk}", ScanL.param_junk)
  | .decinteger => ("{decinteger}", ScanL.decinteger)
  | .hexinteger => ("{hexinteger}", ScanL.hexinteger)
  | .octinteger => ("{octinteger}", ScanL.octinteger)
  | .bininteger => ("{bininteger}", ScanL.bininteger)
  | .hexfail => ("{hexfail}", ScanL.hexfail)
  | .octfail => ("{octfail}", ScanL.octfail)
  | .binfail => ("{binfail}", ScanL.binfail)
  | .numeric => ("{numeric}", ScanL.numeric)
  | .numericfail => ("{numericfail}", ScanL.numericfail)
  | .real => ("{real}", ScanL.real)
  | .realfail => ("{realfail}", ScanL.realfail)
  | .integer_junk => ("{integer_junk}", ScanL.integer_junk)
  | .numeric_junk => ("{numeric_junk}", ScanL.numeric_junk)
  | .real_junk => ("{real_junk}", ScanL.real_junk)
  | .identifier => ("{identifier}", ScanL.identifier)

def Pat.re (p : Pat) : Flex.Re := p.def.2

/-- The patterns that are active in each start condition, in scan.l's order. -/
def Start.pats : Start → List Pat
  | .initial =>
    [.whitespace, .xcstart, .xbstart, .xhstart, .xnstart, .xqstart, .xestart, .xusstart,
     .dolqdelim, .dolqfailed, .xdstart, .xuistart, .xufailed, .typecast, .dot_dot, .colon_equals,
     .equals_greater, .less_equals, .greater_equals, .less_greater, .not_equals, .self, .operator,
     .param, .param_junk, .decinteger, .hexinteger, .octinteger, .bininteger, .hexfail, .octfail,
     .binfail, .numeric, .numericfail, .real, .realfail, .integer_junk, .numeric_junk, .real_junk,
     .identifier, .other]
  | .xc => [.xcstart, .xcstop, .xcinside, .op_chars, .stars]
  | .xb => [.xbinside, .quote]
  | .xh => [.xhinside, .quote]
  | .xq => [.quote, .xqdouble, .xqinside]
  | .xus => [.quote, .xqdouble, .xqinside]
  | .xe =>
    [.quote, .xqdouble, .xeinside, .xeunicode, .xeunicodefail, .xeescape, .xeoctesc, .xehexesc,
     .dot]
  | .xeu => [.xeunicode, .dot, .newlineChar, .xeunicodefail]
  | .xqs => [.quotecontinue, .quotecontinuefail, .other]
  | .xdolq => [.dolqdelim, .dolqinside, .dolqfailed, .dot]
  | .xd => [.xdstop, .xddouble, .xdinside]
  | .xui => [.dquote, .xddouble, .xdinside]

/-- The names and the lists above are those of scan.l's rules, and every start
condition but INITIAL has a rule for `<<EOF>>`, as INITIAL has the last one. -/
theorem rules_are_scan_l (s : Start) :
    ((rules.filter fun r => s.name ∈ r.starts && r.re.isSome).map fun r => (r.pattern, r.re)) =
      s.pats.map (fun p => (p.def.1, some p.def.2)) ∧
    ((rules.filter fun r => s.name ∈ r.starts && r.re.isNone).map (·.pattern)) = ["<<EOF>>"] := by
  cases s <;> decide +kernel

/-! ### The state of the scan -/

/-- What a call of `core_yylex` reads and never writes: the input, and the
settings (`yyextra`). -/
structure Ctx where
  cfg : config.LexConfig
  /-- `scanbuf`, up to its NUL. -/
  src : List U8

/-- flex's state, and the fields of `yyextra` that the actions use. -/
structure St where
  /-- Where flex reads on: past `yytext`, while an action runs. -/
  pos : Nat
  /-- `YY_START` -/
  start : Start := .initial
  yylloc : Nat := 0
  /-- `literalbuf[..literallen]` -/
  literal : List U8 := []
  xcdepth : Nat := 0
  state_before_str_stop : Start := .initial
  utf16_first_part : Nat := 0
  dolqstart : List U8 := []
  warn_on_first_escape : Bool := false
  saw_non_ascii : Bool := false
  /-- The WARNINGs and NOTICEs of this call, oldest first. -/
  notices : List diag.Notice := []

/-- `yylval` -/
inductive Val
  | none
  | int (i : Int)
  | str (s : List U8)
  | keyword (kwnum : U16)

/-- What a call returns: the token, its value, `yylloc`, and where the next
call reads on. -/
structure Tok where
  code : U16
  val : Val
  yylloc : Nat
  pos : Nat

/-- How a call ends: a token or an error, after some notices. -/
structure Outcome where
  result : core.result.Result Tok diag.PgError
  notices : List diag.Notice

/-- How an action ends. -/
inductive Step
  /-- Without `return`: flex goes on from this state. -/
  | go (st : St)
  /-- With `return`, or with an error. -/
  | stop (o : Outcome)

/-! ### The functions that the actions call -/

/-- `return code`, with `yylval` set. -/
def St.ret (st : St) (code : U16) (val : Val) : Step :=
  .stop ⟨.Ok ⟨code, val, st.yylloc, st.pos⟩, st.notices⟩

/-- `ereport(ERROR, ...)` -/
def St.raise (st : St) (e : diag.PgError) : Step := .stop ⟨.Err e, st.notices⟩

/-- How `pg_lexer::site` numbers the call of `yyerror` or `ereport` at a line
of scan.l. -/
def siteAt : Nat → site.Site
  | 483 => 96#u16 | 503 => 97#u16 | 517 => 98#u16 | 565 => 99#u16 | 663 => 101#u16
  | 679 => 102#u16 | 695 => 103#u16 | 700 => 104#u16 | 712 => 105#u16 | 742 => 106#u16
  | 787 => 107#u16 | 804 => 108#u16 | 814 => 109#u16 | 825 => 110#u16 | 988 => 111#u16
  | 1001 => 112#u16 | 1007 => 113#u16 | 1028 => 114#u16 | 1032 => 115#u16 | 1036 => 116#u16
  | 1056 => 117#u16 | 1060 => 118#u16 | 1064 => 119#u16 | 1068 => 120#u16 | 1385 => 124#u16
  | 1429 => 125#u16 | 1439 => 126#u16 | 1454 => 127#u16
  | _ => 0#u16

/-- `yyerror(message)` at a line of scan.l (`scanner_yyerror`, L1222-L1243):
the text "at or near" runs from `yylloc` to the end of `yytext`. -/
def yyerror (c : Ctx) (st : St) (line : Nat) (message : Str) : Step :=
  st.raise (Diag.yyerror (siteAt line) c.src message st.yylloc st.pos)

def u32 (n : Nat) : U32 := ⟨BitVec.ofNat 32 n⟩

/-! SQLSTATEs, from errcodes.txt. -/

/-- 0A000 -/
def ERRCODE_FEATURE_NOT_SUPPORTED : diag.SqlState :=
  Std.Array.make 5#usize [48#u8, 65#u8, 48#u8, 48#u8, 48#u8]
/-- 22025 -/
def ERRCODE_INVALID_ESCAPE_SEQUENCE : diag.SqlState :=
  Std.Array.make 5#usize [50#u8, 50#u8, 48#u8, 50#u8, 53#u8]
/-- 22P06 -/
def ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER : diag.SqlState :=
  Std.Array.make 5#usize [50#u8, 50#u8, 80#u8, 48#u8, 54#u8]

/-- `ereport(ERROR, ...)` at a line of scan.l, with `lexer_errposition()`. -/
def ereport (st : St) (line : Nat) (code : diag.SqlState) (message : Str)
    (detail hint : Option Str) : Step :=
  st.raise ⟨code, Str.toText message, detail.map Str.toText, hint.map Str.toText,
    some (u32 st.yylloc), siteAt line⟩

/-- The most that `literalbuf` holds: `repalloc` refuses 2^30 bytes. -/
def maxLiteral : Nat := 2 ^ 29 - 1

/-- `addlit(ytext, yleng)` (L1310-L1325). The buffer grows to a power of two
larger than its contents, and `repalloc` fails at 2^30. -/
def addlit (st : St) (text : List U8) (k : St → Step) : Step :=
  if st.literal.length + text.length ≤ maxLiteral then
    k { st with literal := st.literal ++ text }
  else st.raise Diag.literalTooLong

/-- `addlitchar(ychar)` (L1328-L1343) -/
def addlitchar (st : St) (ychar : U8) (k : St → Step) : Step := addlit st [ychar] k

/-- The WARNING of the two functions below. -/
def escapeWarning (c : Ctx) (st : St) (line : Nat) (message hint : Str) : St :=
  if st.warn_on_first_escape ∧ c.cfg.escape_string_warning then
    { st with
      warn_on_first_escape := false
      notices := st.notices ++ [⟨.Warning,
        ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER, Str.toText message, none,
        some (Str.toText hint), some (u32 st.yylloc), siteAt line⟩] }
  else { st with warn_on_first_escape := false }

/-- `check_escape_warning` (L1450-L1460) -/
def check_escape_warning (c : Ctx) (st : St) : St :=
  escapeWarning c st 1454 (toStr "nonstandard use of escape in a string literal")
    (toStr "Use the escape string syntax for escapes, e.g., E'\\r\\n'.")

/-- `check_string_escape_warning` (L1423-L1448) -/
def check_string_escape_warning (c : Ctx) (st : St) (ychar : U8) : St :=
  if ychar = 39#u8 then
    escapeWarning c st 1429 (toStr "nonstandard use of \\' in a string literal")
      (toStr "Use '' to write quotes in strings, or use the escape string syntax (E'...').")
  else if ychar = 92#u8 then
    escapeWarning c st 1439 (toStr "nonstandard use of \\\\ in a string literal")
      (toStr "Use the escape string syntax for backslashes, e.g., E'\\\\'.")
  else check_escape_warning c st

/-- Is `c` a NUL, or a byte with its high bit set? -/
def nulOrHigh (c : U8) : Bool := c.val = 0 || 128 ≤ c.val

/-- `unescape_single_char` (L1397-L1421): the byte, without its other effect,
which is to set `saw_non_ascii` for a byte that it returns unchanged when that
is `nulOrHigh`. -/
def unescape_single_char (c : U8) : U8 :=
  match c.val with
  | 98 => 8#u8     -- b
  | 102 => 12#u8   -- f
  | 110 => 10#u8   -- n
  | 114 => 13#u8   -- r
  | 116 => 9#u8    -- t
  | 118 => 11#u8   -- v
  | _ => c

/-- The value of a digit, in any base up to 16. -/
def digitVal (c : U8) : Nat :=
  if 48 ≤ c.val ∧ c.val ≤ 57 then c.val - 48
  else if 97 ≤ c.val ∧ c.val ≤ 102 then c.val - 87
  else if 65 ≤ c.val ∧ c.val ≤ 70 then c.val - 55
  else 0

/-- `strtoul(text, NULL, base)`, of a text that is all digits. -/
def strtoul (base : Nat) (text : List U8) : Nat :=
  text.foldl (fun v c => v * base + digitVal c) 0

def is_utf16_surrogate_first (c : Nat) : Bool := 0xD800 ≤ c ∧ c ≤ 0xDBFF
def is_utf16_surrogate_second (c : Nat) : Bool := 0xDC00 ≤ c ∧ c ≤ 0xDFFF

/-- `surrogate_pair_to_codepoint` (pg_wchar.h L552-L556) -/
def surrogate_pair_to_codepoint (first second : Nat) : Nat :=
  first % 0x400 * 0x400 + 0x10000 + second % 0x400

/-- `unicode_to_utf8` (pg_wchar.h L590-L617), of a valid code point: its UTF-8. -/
def unicode_to_utf8 (c : Nat) : List U8 :=
  let b (n : Nat) : U8 := ⟨BitVec.ofNat 8 n⟩
  if c ≤ 0x7F then [b c]
  else if c ≤ 0x7FF then [b (0xC0 + c / 0x40), b (0x80 + c % 0x40)]
  else if c ≤ 0xFFFF then [b (0xE0 + c / 0x1000), b (0x80 + c / 0x40 % 0x40), b (0x80 + c % 0x40)]
  else [b (0xF0 + c / 0x40000), b (0x80 + c / 0x1000 % 0x40), b (0x80 + c / 0x40 % 0x40),
    b (0x80 + c % 0x40)]

/-- `addunicode` (L1379-L1395) -/
def addunicode (c : Ctx) (st : St) (ch : Nat) (k : St → Step) : Step :=
  if 0 < ch ∧ ch ≤ 0x10FFFF then addlit st (unicode_to_utf8 ch) k
  else yyerror c st 1385 (toStr "invalid Unicode escape value")

/-- `pg_utf_mblen` (wchar.c): the length of a character, from its first byte. -/
def utf_mblen (lead : U8) : Nat :=
  if lead.val < 0x80 then 1
  else if 0xC0 ≤ lead.val ∧ lead.val < 0xE0 then 2
  else if 0xE0 ≤ lead.val ∧ lead.val < 0xF0 then 3
  else if 0xF0 ≤ lead.val ∧ lead.val < 0xF8 then 4
  else 1

/-- `pg_utf8_islegal` (wchar.c), of all the bytes of a character: Table 3-7 of
the Unicode standard. -/
def utf8_islegal : List U8 → Bool
  | [a] => a.val < 0x80
  | [a, b] => 0xC2 ≤ a.val ∧ a.val ≤ 0xDF ∧ 0x80 ≤ b.val ∧ b.val ≤ 0xBF
  | [a, b, c] =>
    0xE0 ≤ a.val ∧ a.val ≤ 0xEF ∧ (if a.val = 0xE0 then 0xA0 else 0x80) ≤ b.val ∧
      b.val ≤ (if a.val = 0xED then 0x9F else 0xBF) ∧ 0x80 ≤ c.val ∧ c.val ≤ 0xBF
  | [a, b, c, d] =>
    0xF0 ≤ a.val ∧ a.val ≤ 0xF4 ∧ (if a.val = 0xF0 then 0x90 else 0x80) ≤ b.val ∧
      b.val ≤ (if a.val = 0xF4 then 0x8F else 0xBF) ∧ 0x80 ≤ c.val ∧ c.val ≤ 0xBF ∧
      0x80 ≤ d.val ∧ d.val ≤ 0xBF
  | _ => false

/-- `pg_utf8_verifychar` (wchar.c): the length of the valid character that `s`
begins with. A NUL is not valid. -/
def utf8_verifychar (s : List U8) : Option Nat :=
  match s with
  | [] => none
  | lead :: _ =>
    if lead.val = 0 then none
    else
      let l := utf_mblen lead
      if l ≤ s.length ∧ utf8_islegal (s.take l) then some l else none

theorem utf_mblen_pos (b : U8) : 0 < utf_mblen b := by
  unfold utf_mblen; split_ifs <;> omega

/-- `pg_utf8_verifystr` (wchar.c): the length of the longest valid prefix. -/
def utf8_verifystr (s : List U8) : Nat :=
  match _h : utf8_verifychar s with
  | none => 0
  | some l => l + utf8_verifystr (s.drop l)
termination_by s.length
decreasing_by
  unfold utf8_verifychar at _h
  split at _h
  · cases _h
  · next lead tl =>
    have := utf_mblen_pos lead
    simp only at _h
    split_ifs at _h
    simp only [Option.some.injEq] at _h
    simp only [List.length_drop, List.length_cons]
    omega

/-- `pg_verifymbstr(literalbuf, literallen, false)` -/
def pg_verifymbstr (st : St) (k : St → Step) : Step :=
  let oklen := utf8_verifystr st.literal
  if oklen = st.literal.length then k st
  else st.raise (Diag.invalidByteSequence (st.literal.drop oklen))

/-- `NAMEDATALEN` -/
def namedatalen : Nat := 64

/-- `pg_encoding_mbcliplen(PG_UTF8, mbstr, len, limit)` (mbutils.c): the length
of the longest run of whole characters of `s` that takes at most `limit` bytes. -/
def mbcliplen (s : List U8) (limit : Nat) : Nat :=
  match s with
  | [] => 0
  | lead :: _ =>
    let l := utf_mblen lead
    if lead.val = 0 ∨ limit < l then 0
    else if limit = l then l
    else l + mbcliplen (s.drop l) (limit - l)
termination_by limit
decreasing_by
  have := utf_mblen_pos lead
  simp only [not_or, not_lt] at *; omega

/-- `truncate_identifier(ident, len, true)` (scansup.c L92-L104), then
`return IDENT` with what is left. -/
def truncate_identifier_and_return (st : St) (ident : List U8) : Step :=
  if ident.length < namedatalen then st.ret 258#u16 (.str ident)
  else
    let len := mbcliplen ident (namedatalen - 1)
    match Diag.truncationNotice ident len with
    | .Ok notice => { st with notices := st.notices ++ [notice] }.ret 258#u16 (.str (ident.take len))
    | .Err e => st.raise e

/-- `downcase_identifier`'s loop (scansup.c L73-L82), for a multibyte encoding. -/
def downcase (ident : List U8) : List U8 :=
  ident.map fun ch => if 65 ≤ ch.val ∧ ch.val ≤ 90 then ⟨BitVec.ofNat 8 (ch.val + 32)⟩ else ch

/-- `pg_strtoint32_safe` (numutils.c L388-L611) of a token of the integer
rules: no sign, no spaces, perhaps a base's prefix, digits and underscores.
`none` is "out of range". -/
def strtoint32 (token : List U8) : Option Int :=
  let (base, digits) :=
    match token with
    | z :: x :: rest =>
      if z.val = 48 ∧ (x.val = 120 ∨ x.val = 88) then (16, rest)       -- 0x 0X
      else if z.val = 48 ∧ (x.val = 111 ∨ x.val = 79) then (8, rest)   -- 0o 0O
      else if z.val = 48 ∧ (x.val = 98 ∨ x.val = 66) then (2, rest)    -- 0b 0B
      else (10, token)
    | _ => (10, token)
  let v := strtoul base (digits.filter fun c => c.val ≠ 95)
  if v < 2 ^ 31 then some v else none

/-- `process_integer_literal` (L1362-L1377) -/
def process_integer_literal (st : St) (token : List U8) : Step :=
  match strtoint32 token with
  | some val => st.ret 266#u16 (.int val)     -- ICONST
  | none => st.ret 260#u16 (.str token)       -- FCONST

/-- Where `strstr(text, pat)` finds `pat`, two bytes long. -/
def strstr2 (a b : Nat) : List U8 → Option Nat
  | x :: y :: rest =>
    if x.val = a ∧ y.val = b then some 0 else (strstr2 a b (y :: rest)).map (· + 1)
  | _ => none

/-- The bytes that let an operator end in `+` or `-` (L942-L945). -/
def isNonSqlOp (c : U8) : Bool :=
  c.val ∈ [126, 33, 64, 35, 94, 38, 124, 96, 63, 37]   -- ~ ! @ # ^ & | ` ? %

def isPlusMinus (c : U8) : Bool := c.val = 43 || c.val = 45

/-- The operator's length after "remove all trailing [+-]" (L954-L958). -/
def trimPlusMinus (text : List U8) : Nat → Nat
  | 0 => 0
  | n + 1 =>
    -- do { nchars--; } while (nchars > 1 && yytext[nchars - 1] is + or -)
    if 1 < n ∧ (text[n - 1]?.any isPlusMinus) then trimPlusMinus text n else n

/-- `nchars` of the action of `{operator}` (L896-L960): how much of the match
is the operator. -/
def operatorLen (text : List U8) : Nat :=
  let nchars :=
    match strstr2 47 42 text, strstr2 45 45 text with   -- "/*", "--"
    | some a, some b => min a b
    | some a, none => a
    | none, some b => b
    | none, none => text.length
  if 1 < nchars ∧ (text[nchars - 1]?.any isPlusMinus) ∧
      !((text.take (nchars - 1)).any isNonSqlOp) then
    trimPlusMinus text nchars
  else nchars

/-- `","()[].;:+-*/%^<>="` (L973) -/
def isSelf (c : U8) : Bool :=
  c.val ∈ [44, 40, 41, 91, 93, 46, 59, 58, 43, 45, 42, 47, 37, 94, 60, 62, 61]

/-- The action of `{operator}` (L886-L992), of the match `text`. -/
def operatorAction (c : Ctx) (st : St) (start : Nat) (yytext : List U8) : Step :=
  let nchars := operatorLen yytext
  let st := { st with yylloc := start, pos := start + nchars }
  let text := yytext.take nchars
  let op (_ : Unit) : Step :=
    if namedatalen ≤ nchars then yyerror c st 988 (toStr "operator too long")
    else st.ret 265#u16 (.str text)
  if nchars < yytext.length then
    match text.map (·.val) with
    | [a] => if isSelf (yytext.getD 0 0#u8) then st.ret ⟨BitVec.ofNat 16 a⟩ .none else op ()
    | [61, 62] => st.ret 271#u16 .none   -- => EQUALS_GREATER
    | [62, 61] => st.ret 273#u16 .none   -- >= GREATER_EQUALS
    | [60, 61] => st.ret 272#u16 .none   -- <= LESS_EQUALS
    | [60, 62] => st.ret 274#u16 .none   -- <> NOT_EQUALS
    | [33, 61] => st.ret 274#u16 .none   -- != NOT_EQUALS
    | _ => op ()
  else op ()

/-- The last action of `xqs` (L596-L632), after `yyless(0)` and
`BEGIN(INITIAL)`. The C's default case cannot happen, and is `none` here. -/
def endOfString (st : St) : Option Step :=
  match st.state_before_str_stop with
  | .xb => some (st.ret 263#u16 (.str st.literal))    -- BCONST
  | .xh => some (st.ret 264#u16 (.str st.literal))    -- XCONST
  | .xq | .xe =>
    let sconst (st : St) := st.ret 261#u16 (.str st.literal)   -- SCONST
    some (if st.saw_non_ascii then pg_verifymbstr st sconst else sconst st)
  | .xus => some (st.ret 262#u16 (.str st.literal))   -- USCONST
  | _ => none

/-! ### The actions

One function for each start condition. `start` is where the match starts and
`yytext` its text; `st` is the state in which the C's action starts, with flex
at the end of `yytext`. `none` is a rule that is not active in the start
condition, or the C's "can't happen". -/

/-- `SET_YYLLOC()` -/
def St.set_yylloc (st : St) (start : Nat) : St := { st with yylloc := start }

/-- `yyless(n)` -/
def St.yyless (st : St) (start n : Nat) : St := { st with pos := start + n }

/-- `return yytext[0]` -/
def St.returnChar (st : St) (yytext : List U8) : Step :=
  st.ret ⟨BitVec.ofNat 16 (yytext.getD 0 0#u8).val⟩ .none

def initialAction (c : Ctx) (st : St) (start : Nat) (pat : Pat) (yytext : List U8) : Option Step :=
  match pat with
  -- L443
  | .whitespace => some (.go st)
  -- L447
  | .xcstart =>
    some (.go { (st.set_yylloc start).yyless start 2 with xcdepth := 0, start := .xc })
  -- L487
  | .xbstart =>
    some (addlitchar { st.set_yylloc start with start := .xb, literal := [] } 98#u8 .go)
  -- L505
  | .xhstart =>
    some (addlitchar { st.set_yylloc start with start := .xh, literal := [] } 120#u8 .go)
  -- L519
  | .xnstart =>
    let st := (st.set_yylloc start).yyless start 1
    some (match Keywords.lookup (toStr "nchar").val with
      | some (kwnum, kw) => st.ret kw.token (.keyword kwnum)
      | none => st.ret 258#u16 (.str (toStr "n").val))   -- IDENT
  -- L545
  | .xqstart =>
    some (.go { st.set_yylloc start with
      warn_on_first_escape := true, saw_non_ascii := false, literal := []
      start := if c.cfg.standard_conforming_strings then .xq else .xe })
  -- L555
  | .xestart =>
    some (.go { st.set_yylloc start with
      warn_on_first_escape := false, saw_non_ascii := false, literal := [], start := .xe })
  -- L562
  | .xusstart =>
    let st := st.set_yylloc start
    some (if !c.cfg.standard_conforming_strings then
        ereport st 565 ERRCODE_FEATURE_NOT_SUPPORTED
          (toStr "unsafe use of string constant with Unicode escapes")
          (some (toStr "String constants with Unicode escapes cannot be used when \"standard_conforming_strings\" is off."))
          none
      else .go { st with start := .xus, literal := [] })
  -- L744
  | .dolqdelim =>
    some (.go { st.set_yylloc start with dolqstart := yytext, start := .xdolq, literal := [] })
  -- L750
  | .dolqfailed => some (((st.set_yylloc start).yyless start 1).returnChar yytext)
  -- L789
  | .xdstart => some (.go { st.set_yylloc start with start := .xd, literal := [] })
  -- L794
  | .xuistart => some (.go { st.set_yylloc start with start := .xui, literal := [] })
  -- L827
  | .xufailed =>
    some (truncate_identifier_and_return ((st.set_yylloc start).yyless start 1)
      (downcase (yytext.take 1)))
  -- L840, L845, L850, L855, L860, L865
  | .typecast => some ((st.set_yylloc start).ret 268#u16 .none)
  | .dot_dot => some ((st.set_yylloc start).ret 269#u16 .none)
  | .colon_equals => some ((st.set_yylloc start).ret 270#u16 .none)
  | .equals_greater => some ((st.set_yylloc start).ret 271#u16 .none)
  | .less_equals => some ((st.set_yylloc start).ret 272#u16 .none)
  | .greater_equals => some ((st.set_yylloc start).ret 273#u16 .none)
  -- L870, L876: NOT_EQUALS
  | .less_greater | .not_equals => some ((st.set_yylloc start).ret 274#u16 .none)
  -- L882
  | .self => some ((st.set_yylloc start).returnChar yytext)
  -- L887
  | .operator => some (operatorAction c st start yytext)
  -- L994
  | .param =>
    let st := st.set_yylloc start
    some (match strtoint32 (yytext.drop 1) with
      | none => yyerror c st 1001 (toStr "parameter number too large")
      | some val => st.ret 267#u16 (.int val))   -- PARAM
  -- L1005
  | .param_junk =>
    some (yyerror c (st.set_yylloc start) 1007 (toStr "trailing junk after parameter"))
  -- L1010, L1014, L1018, L1022
  | .decinteger | .hexinteger | .octinteger | .bininteger =>
    some (process_integer_literal (st.set_yylloc start) yytext)
  -- L1026, L1030, L1034
  | .hexfail =>
    some (yyerror c (st.set_yylloc start) 1028 (toStr "invalid hexadecimal integer"))
  | .octfail => some (yyerror c (st.set_yylloc start) 1032 (toStr "invalid octal integer"))
  | .binfail => some (yyerror c (st.set_yylloc start) 1036 (toStr "invalid binary integer"))
  -- L1038, L1049: FCONST
  | .numeric | .real => some ((st.set_yylloc start).ret 260#u16 (.str yytext))
  -- L1043
  | .numericfail =>
    let len := yytext.length - 2
    some (process_integer_literal ((st.yyless start len).set_yylloc start) (yytext.take len))
  -- L1054, L1058, L1062, L1066
  | .realfail =>
    some (yyerror c (st.set_yylloc start) 1056 (toStr "trailing junk after numeric literal"))
  | .integer_junk =>
    some (yyerror c (st.set_yylloc start) 1060 (toStr "trailing junk after numeric literal"))
  | .numeric_junk =>
    some (yyerror c (st.set_yylloc start) 1064 (toStr "trailing junk after numeric literal"))
  | .real_junk =>
    some (yyerror c (st.set_yylloc start) 1068 (toStr "trailing junk after numeric literal"))
  -- L1072
  | .identifier =>
    let st := st.set_yylloc start
    some (match Keywords.lookup yytext with
      | some (kwnum, kw) => st.ret kw.token (.keyword kwnum)
      | none => truncate_identifier_and_return st (downcase yytext))
  -- L1096
  | .other => some ((st.set_yylloc start).returnChar yytext)
  | _ => none

def xcAction (st : St) (start : Nat) : Pat → Option Step
  -- L457
  | .xcstart => some (.go { st.yyless start 2 with xcdepth := st.xcdepth + 1 })
  -- L463
  | .xcstop =>
    some (.go (if st.xcdepth ≤ 0 then { st with start := .initial }
      else { st with xcdepth := st.xcdepth - 1 }))
  -- L470, L474, L478
  | .xcinside | .op_chars | .stars => some (.go st)
  | _ => none

/-- L574, for `{quote}` in each kind of string. -/
def quoteAction (st : St) : Step :=
  .go { st with state_before_str_stop := st.start, start := .xqs }

def xbAction (st : St) (yytext : List U8) : Pat → Option Step
  -- L500
  | .xbinside => some (addlit st yytext .go)
  | .quote => some (quoteAction st)
  | _ => none

def xhAction (st : St) (yytext : List U8) : Pat → Option Step
  -- L499
  | .xhinside => some (addlit st yytext .go)
  | .quote => some (quoteAction st)
  | _ => none

def xqsAction (st : St) (start : Nat) : Pat → Option Step
  -- L586
  | .quotecontinue => some (.go { st with start := st.state_before_str_stop })
  -- L594, L595
  | .quotecontinuefail | .other => endOfString { st.yyless start 0 with start := .initial }
  | _ => none

/-- `xq` and `xus`. -/
def xqAction (st : St) (yytext : List U8) : Pat → Option Step
  | .quote => some (quoteAction st)
  -- L633
  | .xqdouble => some (addlitchar st 39#u8 .go)
  -- L636
  | .xqinside => some (addlit st yytext .go)
  | _ => none

/-- L697 -/
def xeunicodefailAction (st : St) (start : Nat) : Step :=
  ereport (st.set_yylloc start) 700 ERRCODE_INVALID_ESCAPE_SEQUENCE
    (toStr "invalid Unicode escape") none
    (some (toStr "Unicode escapes must be \\uXXXX or \\UXXXXXXXX."))

def xeAction (c : Ctx) (st : St) (start : Nat) (yytext : List U8) : Pat → Option Step
  | .quote => some (quoteAction st)
  -- L633
  | .xqdouble => some (addlitchar st 39#u8 .go)
  -- L639
  | .xeinside => some (addlit st yytext .go)
  -- L642
  | .xeunicode =>
    let ch := strtoul 16 (yytext.drop 2)
    let st := check_escape_warning c st
    let saved := st.yylloc   -- PUSH_YYLLOC
    let st := st.set_yylloc start
    some (if is_utf16_surrogate_first ch then
        .go { st with utf16_first_part := ch, start := .xeu, yylloc := saved }
      else if is_utf16_surrogate_second ch then
        yyerror c st 663 (toStr "invalid Unicode surrogate pair")
      else addunicode c st ch fun st => .go { st with yylloc := saved })
  -- L697
  | .xeunicodefail => some (xeunicodefailAction st start)
  -- L706; the client encoding is UTF-8, so BACKSLASH_QUOTE_SAFE_ENCODING allows \'.
  | .xeescape =>
    let ychar := yytext.getD 1 0#u8
    some (if ychar = 39#u8 ∧ c.cfg.backslash_quote = .Off then
        ereport st 712 ERRCODE_NONSTANDARD_USE_OF_ESCAPE_CHARACTER
          (toStr "unsafe use of \\' in a string literal") none
          (some (toStr "Use '' to write quotes in strings. \\' is insecure in client-only encodings."))
      else
        let st := check_string_escape_warning c st ychar
        let ch := unescape_single_char ychar
        addlitchar { st with saw_non_ascii := st.saw_non_ascii || nulOrHigh ch } ch .go)
  -- L722
  | .xeoctesc =>
    let ch : U8 := ⟨BitVec.ofNat 8 (strtoul 8 (yytext.drop 1))⟩
    some (addlitchar (check_escape_warning c st) ch fun st =>
      .go { st with saw_non_ascii := st.saw_non_ascii || nulOrHigh ch })
  -- L730
  | .xehexesc =>
    let ch : U8 := ⟨BitVec.ofNat 8 (strtoul 16 (yytext.drop 2))⟩
    some (addlitchar (check_escape_warning c st) ch fun st =>
      .go { st with saw_non_ascii := st.saw_non_ascii || nulOrHigh ch })
  -- L738
  | .dot => some (addlitchar st (yytext.getD 0 0#u8) .go)
  | _ => none

def xeuAction (c : Ctx) (st : St) (start : Nat) (yytext : List U8) : Pat → Option Step
  -- L670
  | .xeunicode =>
    let ch := strtoul 16 (yytext.drop 2)
    let saved := st.yylloc
    let st := st.set_yylloc start
    some (if !is_utf16_surrogate_second ch then
        yyerror c st 679 (toStr "invalid Unicode surrogate pair")
      else addunicode c st (surrogate_pair_to_codepoint st.utf16_first_part ch) fun st =>
        .go { st with yylloc := saved, start := .xe })
  -- L690, L691
  | .dot | .newlineChar =>
    some (yyerror c (st.set_yylloc start) 695 (toStr "invalid Unicode surrogate pair"))
  -- L697
  | .xeunicodefail => some (xeunicodefailAction st start)
  | _ => none

def xdolqAction (st : St) (start : Nat) (yytext : List U8) : Pat → Option Step
  -- L757
  | .dolqdelim =>
    some (if yytext = st.dolqstart then
        { st with dolqstart := [], start := .initial }.ret 261#u16 (.str st.literal)   -- SCONST
      else addlit st (yytext.take (yytext.length - 1)) fun st =>
        .go (st.yyless start (yytext.length - 1)))
  -- L777, L780
  | .dolqinside | .dolqfailed => some (addlit st yytext .go)
  -- L783
  | .dot => some (addlitchar st (yytext.getD 0 0#u8) .go)
  | _ => none

def xdAction (c : Ctx) (st : St) (yytext : List U8) : Pat → Option Step
  -- L799
  | .xdstop =>
    let st := { st with start := .initial }
    some (if st.literal.length = 0 then
        yyerror c st 804 (toStr "zero-length delimited identifier")
      else truncate_identifier_and_return st st.literal)
  -- L819
  | .xddouble => some (addlitchar st 34#u8 .go)
  -- L822
  | .xdinside => some (addlit st yytext .go)
  | _ => none

def xuiAction (c : Ctx) (st : St) (yytext : List U8) : Pat → Option Step
  -- L811
  | .dquote =>
    let st := { st with start := .initial }
    some (if st.literal.length = 0 then
        yyerror c st 814 (toStr "zero-length delimited identifier")
      else st.ret 259#u16 (.str st.literal))   -- UIDENT
  -- L819
  | .xddouble => some (addlitchar st 34#u8 .go)
  -- L822
  | .xdinside => some (addlit st yytext .go)
  | _ => none

/-- The action of a rule, for a match of `yytext` where flex is in `st`. -/
def action (c : Ctx) (st : St) (pat : Pat) (yytext : List U8) : Option Step :=
  let start := st.pos
  let st := { st with pos := start + yytext.length }
  match st.start with
  | .initial => initialAction c st start pat yytext
  | .xb => xbAction st yytext pat
  | .xc => xcAction st start pat
  | .xd => xdAction c st yytext pat
  | .xh => xhAction st yytext pat
  | .xq | .xus => xqAction st yytext pat
  | .xqs => xqsAction st start pat
  | .xe => xeAction c st start yytext pat
  | .xdolq => xdolqAction st start yytext pat
  | .xui => xuiAction c st yytext pat
  | .xeu => xeuAction c st start yytext pat

/-- The action of `<<EOF>>`. `yytext` is empty, at the end of the input. -/
def eofAction (c : Ctx) (st : St) : Option Step :=
  match st.start with
  -- L1101
  | .initial => some ({ st with yylloc := st.pos }.ret 0#u16 .none)
  -- L482
  | .xc => some (yyerror c st 483 (toStr "unterminated /* comment"))
  -- L503, L517, L742
  | .xb => some (yyerror c st 503 (toStr "unterminated bit string literal"))
  | .xh => some (yyerror c st 517 (toStr "unterminated hexadecimal string literal"))
  | .xq | .xe | .xus => some (yyerror c st 742 (toStr "unterminated quoted string"))
  -- L596
  | .xqs => endOfString { st with start := .initial }
  -- L692
  | .xeu =>
    some (yyerror c { st with yylloc := st.pos } 695 (toStr "invalid Unicode surrogate pair"))
  -- L787
  | .xdolq => some (yyerror c st 787 (toStr "unterminated dollar-quoted string"))
  -- L825
  | .xd | .xui => some (yyerror c st 825 (toStr "unterminated quoted identifier"))

/-! ### The machine -/

/-- One turn of flex's loop: choose a rule and run its action. `none` means
that no rule matches ("flex scanner jammed") or that `action` has none. -/
def step (c : Ctx) (st : St) : Option Step :=
  match c.src.drop st.pos with
  | [] => eofAction c st
  | rest =>
    match Flex.choose (st.start.pats.map Pat.re) rest with
    | none => none
    | some (k, n) => (st.start.pats[k]?).bind fun pat => action c st pat (rest.take n)

/-- Run flex from `st` until an action returns. -/
def run (c : Ctx) (st : St) : Option Outcome :=
  match step c st with
  | none => none
  | some (.stop o) => some o
  | some (.go st) => run c st
partial_fixpoint

/-- `core_yylex()`, with flex at `pos` of the input. Between two calls flex is
in INITIAL, and every other field is written before it is read. -/
def core_yylex (c : Ctx) (pos : Nat) : Option Outcome := run c { pos }

end ScanL
