/-
`keywords::lookup_entry` is `ScanKeywordLookup` over kwlist.h. The build fails if
the theorem rests on more than Lean's own three axioms, `sorry` included.
-/
import PgKeywords.Proofs.Lookup

/-- info: 'PgKeywords.lookup_entry_spec' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in #print axioms PgKeywords.lookup_entry_spec
