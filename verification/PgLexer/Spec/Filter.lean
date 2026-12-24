/-
`base_yylex` as parser.c defines it: the filter between the scanner and the
grammar, which looks one token ahead.

This file is the specification of the filter. It is transcribed by hand from
the C, each part under its lines. `L138` is a line of
vendor/postgres/pg18/src/backend/parser/parser.c; a line of another file comes
with that file's name. The scanner is a parameter, `core`: what a call of
`core_yylex` does when flex reads on at an offset. `ScanL.core_yylex` is scan.l's.

What the filter does that shows in the parser's output is in it, and what does
not is left out, as in `Machine.lean`. SUBTLE marks what the lines do not say by
themselves.

Where a token's text ends. An error "at or near" a token quotes `scanbuf` from
`*yylloc` to the first NUL (`scanner_yyerror`, scan.l L1222-L1243), so the NULs
that come and go in `scanbuf` show in the output:

* flex puts one at the end of the token that it returns, and takes it back when
  it is called again.
* After a peek the current token has lost flex's NUL. `base_yylex` puts one there
  itself (L190) and keeps the character that it replaces, which the next call
  puts back (L126).

`Tok.pos` of a token that `base_yylex` returns is the offset of that NUL.
-/
import PgLexer.Spec.Machine
open Aeneas Aeneas.Std pg_lexer

namespace ScanL.Filter

/-! ### The tokens that the filter knows, as Bison numbers them in gram.h -/

def IDENT : U16 := 258#u16
def UIDENT : U16 := 259#u16
def SCONST : U16 := 261#u16
def USCONST : U16 := 262#u16
def BETWEEN : U16 := 307#u16
def FIRST_P : U16 := 424#u16
def FORMAT : U16 := 430#u16
def ILIKE : U16 := 452#u16
def IN_P : U16 := 457#u16
def JSON : U16 := 484#u16
def LAST_P : U16 := 501#u16
def LIKE : U16 := 508#u16
def NOT : U16 := 548#u16
def NULLS_P : U16 := 555#u16
def ORDINALITY : U16 := 572#u16
def SIMILAR : U16 := 663#u16
def TIME : U16 := 701#u16
def UESCAPE : U16 := 715#u16
def WITH : U16 := 748#u16
def WITHOUT : U16 := 750#u16
def FORMAT_LA : U16 := 769#u16
def NOT_LA : U16 := 770#u16
def NULLS_LA : U16 := 771#u16
def WITH_LA : U16 := 772#u16
def WITHOUT_LA : U16 := 773#u16

/-! ### Characters and C strings -/

/-- `strlen`, of memory that holds the bytes `s` and then a NUL. -/
def strlen (s : List U8) : Nat := (s.takeWhile (· != 0#u8)).length

/-- `isxdigit(c)`, which no locale changes. -/
def isxdigit (c : U8) : Bool :=
  48 ≤ c.val ∧ c.val ≤ 57 ∨ 97 ≤ c.val ∧ c.val ≤ 102 ∨ 65 ≤ c.val ∧ c.val ≤ 70

/-- `hexval` (L327-L338), of a hexadecimal digit: its `elog` cannot be reached. -/
def hexval (c : U8) : Nat := digitVal c

/-- `scanner_isspace` (scansup.c L116-L128) -/
def scanner_isspace (c : U8) : Bool := c.val ∈ [32, 9, 10, 13, 11, 12]

/-- `check_uescapechar` (L351-L362): may `c` be the escape character? -/
def check_uescapechar (c : U8) : Bool :=
  !(isxdigit c || c.val = 43 || c.val = 39 || c.val = 34 || scanner_isspace c)   -- + ' "

/-! ### Errors -/

/-- 42601 -/
def ERRCODE_SYNTAX_ERROR : diag.SqlState :=
  Std.Array.make 5#usize [52#u8, 50#u8, 54#u8, 48#u8, 49#u8]

/-- How `pg_lexer::site` numbers the call of `scanner_yyerror` or `ereport` at a
line of parser.c. -/
def siteAt : Nat → site.Site
  | 273 => 128#u16 | 278 => 129#u16 | 345 => 131#u16 | 492 => 132#u16 | 521 => 133#u16
  | _ => 0#u16

/-- `scanner_yyerror(message, yyscanner)` at a line (scan.l L1222-L1243). `last`
is the token that flex returned last: `*yylloc` is its start, and flex's NUL is
at its end. -/
def scanner_yyerror (src : List U8) (last : Tok) (line : Nat) (message : Str) : diag.PgError :=
  Diag.yyerror (siteAt line) src message last.yylloc last.pos

/-- `ereport(ERROR, errcode(ERRCODE_SYNTAX_ERROR), ...)` at a line in
`str_udeescape`, with `scanner_errposition(location)` (scan.l L1137-L1148).

SUBTLE:
* `scanner_errposition` counts characters up to `location`, and raises 22021 when
  `location` is inside one. That error replaces this one. It also does where the
  callback of L409 calls `scanner_errposition`, while elog.c works on this error:
  elog.c then starts over with the new error, calls the callback for it too, and
  gives up on callbacks after a few rounds. The error that comes out is the same.
* The count stops at a NUL in `scanbuf`. The two that can be there are at the end
  of this token (L190) and of the last one (flex's), both after `location`. -/
def syntaxError (src : List U8) (line : Nat) (message : Str) (hint : Option Str)
    (location : Int) : diag.PgError :=
  match Diag.errposition src location with
  | .Ok position =>
    ⟨ERRCODE_SYNTAX_ERROR, Str.toText message, none, hint.map Str.toText, position, siteAt line⟩
  | .Err replacement => replacement

/-! ### `str_udeescape` -/

/-- The digits after an escape character at `in_ 0`: the code point that they
spell, and how far `in` moves (L418-L428 and L450, L452-L467 and L489). -/
def escapeAt (in_ : Nat → U8) : Option (Nat × Nat) :=
  if isxdigit (in_ 1) ∧ isxdigit (in_ 2) ∧ isxdigit (in_ 3) ∧ isxdigit (in_ 4) then
    some (hexval (in_ 1) * 2 ^ 12 + hexval (in_ 2) * 2 ^ 8 + hexval (in_ 3) * 2 ^ 4 +
      hexval (in_ 4), 5)
  else if (in_ 1).val = 43 ∧   -- +
      isxdigit (in_ 2) ∧ isxdigit (in_ 3) ∧ isxdigit (in_ 4) ∧ isxdigit (in_ 5) ∧
      isxdigit (in_ 6) ∧ isxdigit (in_ 7) then
    some (hexval (in_ 2) * 2 ^ 20 + hexval (in_ 3) * 2 ^ 16 + hexval (in_ 4) * 2 ^ 12 +
      hexval (in_ 5) * 2 ^ 8 + hexval (in_ 6) * 2 ^ 4 + hexval (in_ 7), 8)
  else none

theorem escapeAt_pos {in_ : Nat → U8} {unicode len : Nat}
    (h : escapeAt in_ = some (unicode, len)) : 0 < len := by
  unfold escapeAt at h
  split_ifs at h <;> simp only [Option.some.injEq, Prod.mk.injEq] at h <;> omega

/-- The code point that `unicode` stands for after `pair_first`, and `pair_first`
after it (L430-L441, L469-L480); `none` is `goto invalid_pair`. -/
def joinPair (pair_first unicode : Nat) : Option (Nat × Nat) :=
  if pair_first ≠ 0 then
    if is_utf16_surrogate_second unicode then
      some (surrogate_pair_to_codepoint pair_first unicode, 0)
    else none
  else if is_utf16_surrogate_second unicode then none
  else some (unicode, pair_first)

/-- `str_udeescape(str, escape, position, yyscanner)` (L372-L527), from a turn of
its loop: `i` is `in - str`, and `new` is what is written so far.

SUBTLE:
* `position` is where the token starts in the input, but `i` counts in the value,
  where a doubled quote is one byte and a string that goes on after a line break
  has no gap. So the cursor of an error comes before the escape that is wrong,
  and may fall inside a character.
* An escape that is not well formed, or not a code point, is reported as such even
  when it follows the first half of a surrogate pair.
* `palloc(new_len)` (L387) does not fail, and L396-L401 never run: the value is at
  most 2^29 - 1 bytes long, and what is written is no longer than what is read
  (`str_udeescape_length` in Proofs/Uescape.lean).
* `pg_unicode_to_server` (mbutils.c L872-L926) cannot fail with a UTF-8 server:
  what `joinPair` gives is a code point. It writes no NUL, as `unicode` is not 0,
  so `strlen(out)` (L448, L487) is the length of what it writes. -/
def str_udeescape (src str : List U8) (escape : U8) (position : Nat) (i : Nat := 0)
    (new : List U8 := []) (pair_first : Nat := 0) : core.result.Result (List U8) diag.PgError :=
  let in_ (k : Nat) : U8 := str.getD (i + k) 0#u8
  let location : Int := i + position + 3
  let invalid_pair : core.result.Result (List U8) diag.PgError :=
    .Err (syntaxError src 521 (toStr "invalid Unicode surrogate pair") none location)
  if h0 : in_ 0 = 0#u8 then
    -- L508-L513
    if pair_first ≠ 0 then invalid_pair else .Ok new
  else if in_ 0 = escape then
    if in_ 1 = escape then
      -- L411-L417
      if pair_first ≠ 0 then invalid_pair
      else str_udeescape src str escape position (i + 2) (new ++ [escape]) pair_first
    else
      match h : escapeAt in_ with
      -- L492
      | none =>
        .Err (syntaxError src 492 (toStr "invalid Unicode escape")
          (some (toStr "Unicode escapes must be \\XXXX or \\+XXXXXX.")) location)
      | some (unicode, len) =>
        -- L429, L468: check_unicode_value (L341-L348)
        if ¬ (0 < unicode ∧ unicode ≤ 0x10FFFF) then
          .Err (syntaxError src 345 (toStr "invalid Unicode escape value") none location)
        else
          match joinPair pair_first unicode with
          | none => invalid_pair
          | some (unicode, pair_first) =>
            -- L443-L450, L482-L489
            if is_utf16_surrogate_first unicode then
              str_udeescape src str escape position (i + len) new unicode
            else
              str_udeescape src str escape position (i + len) (new ++ unicode_to_utf8 unicode)
                pair_first
  else
    -- L501-L504
    if pair_first ≠ 0 then invalid_pair
    else str_udeescape src str escape position (i + 1) (new ++ [in_ 0]) pair_first
termination_by str.length - i
decreasing_by
  all_goals
    have hlt : i < str.length := by
      by_contra hge
      exact h0 (List.getD_eq_default _ _ (by omega))
    try have := escapeAt_pos h
    omega

/-- `truncate_identifier(ident, strlen(ident), true)` (scansup.c L92-L105): what is
left of `ident`, and the NOTICE, or the error that building its text raises. -/
def truncate_identifier (ident : List U8) :
    core.result.Result (List U8) diag.PgError × List diag.Notice :=
  if strlen ident < namedatalen then (.Ok ident, [])
  else
    let len := mbcliplen ident (namedatalen - 1)
    match Diag.truncationNotice ident len with
    | .Ok notice => (.Ok (ident.take len), [notice])
    | .Err e => (.Err e, [])

/-! ### `base_yylex` -/

/-- What one call of `base_yylex` leaves to the next. -/
structure State where
  /-- Where flex reads on. -/
  pos : Nat
  /-- `lookahead_token`, `lookahead_yylval` and `lookahead_yylloc`, if
  `have_lookahead` (gramparse.h L45-L48). -/
  lookahead : Option Tok

/-- The state in which `raw_parser` starts (L52-L71). `mode_token` is what the
parse mode gives, and `none` in RAW_PARSE_DEFAULT.

SUBTLE: a mode token is not in the input. `lookahead_end` is NULL for it, and no
NUL is in `scanbuf` yet, so an error "at or near" it would quote all the input.
Its text is empty here. Nothing shows the difference: the grammar shifts a mode
token in its first state, and reports no error there. -/
def State.init (mode_token : Option U16) : State :=
  ⟨0, mode_token.map fun code => ⟨code, .none, 0, 0⟩⟩

/-- How a call of `base_yylex` ends: a token and the state that it leaves, or an
error, after some notices. -/
structure Ret where
  result : core.result.Result (Tok × State) diag.PgError
  notices : List diag.Notice

/-- Call `core_yylex`, after the notices `before`, and go on with its token. An
error that it raises ends `base_yylex` too. -/
def lex (core : Nat → Option Outcome) (pos : Nat) (before : List diag.Notice)
    (k : Tok → List diag.Notice → Option Ret) : Option Ret :=
  match core pos with
  | none => none
  | some ⟨.Err e, notices⟩ => some ⟨.Err e, before ++ notices⟩
  | some ⟨.Ok token, notices⟩ => k token (before ++ notices)

/-- `cur_token_length` (L138-L161). `none` is the default case, which returns the
token at once.

SUBTLE: the lengths of the keywords are written into the C. They place the NUL of
L190, and with it the end of the text that an error quotes, so they have to be the
lengths in the input; `Assert` (L170) says so. The `strlen` goes from the token's
start to flex's NUL at its end: it is the length of `U&"..."` as written, not of
its value. -/
def cur_token_length (src : List U8) (cur : Tok) : Option Nat :=
  if cur.code = FORMAT then some 6
  else if cur.code = NOT then some 3
  else if cur.code = NULLS_P then some 5
  else if cur.code = WITH then some 4
  else if cur.code = UIDENT ∨ cur.code = USCONST then
    some (strlen ((src.take cur.pos).drop cur.yylloc))
  else if cur.code = WITHOUT then some 7
  else none

/-- "Replace cur_token if needed, based on lookahead" (L194-L251) -/
def replace (cur next : U16) : U16 :=
  if cur = FORMAT ∧ next = JSON then FORMAT_LA                                         -- L197
  else if cur = NOT ∧ next ∈ [BETWEEN, IN_P, LIKE, ILIKE, SIMILAR] then NOT_LA         -- L207
  else if cur = NULLS_P ∧ next ∈ [FIRST_P, LAST_P] then NULLS_LA                       -- L221
  else if cur = WITH ∧ next ∈ [TIME, ORDINALITY] then WITH_LA                          -- L232
  else if cur = WITHOUT ∧ next = TIME then WITHOUT_LA                                  -- L243
  else cur

/-- L284-L319, for a UIDENT or USCONST `cur`: `str_udeescape` with the escape
character, then what the token becomes. `st` is the state that the call leaves.

SUBTLE: the NOTICE of `truncate_identifier` comes after those of the tokens that
were lexed ahead, and has no cursor. -/
def convert (src : List U8) (cur : Tok) (escape : U8) (st : State)
    (notices : List diag.Notice) : Option Ret :=
  match cur.val with
  | .str str =>
    match str_udeescape src str escape cur.yylloc with
    | .Err e => some ⟨.Err e, notices⟩
    | .Ok new =>
      if cur.code = UIDENT then
        match truncate_identifier new with
        | (.Ok ident, more) =>
          some ⟨.Ok ({ cur with code := IDENT, val := .str ident }, st), notices ++ more⟩
        | (.Err e, more) => some ⟨.Err e, notices ++ more⟩
      else some ⟨.Ok ({ cur with code := SCONST, val := .str new }, st), notices⟩
  | _ => none

/-- `base_yylex` from L138 on, with the current token `cur` and flex at `pos`. The
C reads `yylval.str` of a UIDENT, USCONST or SCONST without a test, as the scanner
always sets it for them; `none` is where it would not be set.

SUBTLE:
* An error in the next token, or in the third, is raised by this call: the grammar
  never sees `cur`. Its cursor is at the token that is wrong, as flex has set
  `*llocp` to it. So are the cursors of L273 and L278, and the text that these
  quote is the third token's.
* `strlen(escstr) != 1` counts bytes, so one character of two bytes is refused.
* After `UESCAPE` the text of the token ends where the third one does: L265 takes
  back the NUL at the end of `cur`, and nothing puts it there again. All three
  tokens are used up, and the next call lexes a new one. -/
def with_cur_token (src : List U8) (core : Nat → Option Outcome) (cur : Tok) (pos : Nat)
    (notices : List diag.Notice) : Option Ret :=
  match cur_token_length src cur with
  -- L160
  | none => some ⟨.Ok (cur, ⟨pos, none⟩), notices⟩
  | some cur_token_length =>
    -- L168-L190
    let cur := { cur with pos := cur.yylloc + cur_token_length }
    lex core pos notices fun next notices =>
      -- L183-L192
      let st : State := ⟨next.pos, some next⟩
      if cur.code = UIDENT ∨ cur.code = USCONST then
        if next.code = UESCAPE then
          -- L268
          lex core next.pos notices fun third notices =>
            if third.code ≠ SCONST then
              some ⟨.Err (scanner_yyerror src third 273
                (toStr "UESCAPE must be followed by a simple string literal")), notices⟩
            else
              match third.val with
              | .str escstr =>
                if strlen escstr ≠ 1 ∨ check_uescapechar (escstr.getD 0 0#u8) = false then
                  some ⟨.Err (scanner_yyerror src third 278
                    (toStr "invalid Unicode escape character")), notices⟩
                else
                  -- L282-L296
                  convert src { cur with pos := third.pos } (escstr.getD 0 0#u8)
                    ⟨third.pos, none⟩ notices
              | _ => none
        else
          -- L301: the escape character is a backslash
          convert src cur 92#u8 st notices
      else some ⟨.Ok ({ cur with code := replace cur.code next.code }, st), notices⟩

/-- `base_yylex()` (L111-L324)

SUBTLE: a token that was lexed ahead is looked at again (L122, L138): in
`NOT NOT LIKE` the second NOT is peeked past in its turn. flex has not been called
since it was lexed, so its text still ends at flex's NUL. -/
def base_yylex (src : List U8) (core : Nat → Option Outcome) (st : State) : Option Ret :=
  match st.lookahead with
  -- L120-L128
  | some cur => with_cur_token src core cur st.pos []
  -- L130
  | none => lex core st.pos [] fun cur notices => with_cur_token src core cur cur.pos notices

end ScanL.Filter
