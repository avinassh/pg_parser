# Writes the token-code input for spike/bisonrust2/coracle/harness used for depth_bison382_noact.txt:
#   python3 -I depth_tokens.py deep.bin index.txt && harness deep.bin 1 out.txt
# Token codes are PG 18 gram.h numbers (Bison 3.8.2 output; libpg_query's differ).
import struct, sys
SELECT, ICONST, NOT, TRUE_P = 651, 266, 548, 710
LP, RP, MINUS = ord('('), ord(')'), ord('-')
depths = list(range(9985, 10003))
stmts = []
for d in depths:
    stmts.append(("parens", d, [SELECT] + [LP]*d + [ICONST] + [RP]*d))
    stmts.append(("not", d, [SELECT] + [NOT]*d + [TRUE_P]))
    stmts.append(("minus", d, [SELECT] + [MINUS]*d + [ICONST]))
with open(sys.argv[1], "wb") as f:
    f.write(struct.pack("<I", len(stmts)))
    for _, _, codes in stmts:
        f.write(struct.pack("<I", len(codes)))
        for i, c in enumerate(codes):
            f.write(struct.pack("<Hi", c, i))
with open(sys.argv[2], "w") as f:
    for i, (form, d, _) in enumerate(stmts):
        f.write(f"{i} {form} {d}\n")
