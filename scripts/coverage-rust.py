#!/usr/bin/env python3
"""The report of scripts/coverage-rust.sh, from llvm-cov's exports.

    python3 scripts/coverage-rust.py REPORT.json SHOW.txt ROOT MAJOR > MAJOR.md
    python3 scripts/coverage-rust.py --self-test

REPORT.json is `cargo llvm-cov report --json` for one run of `pg-difftest
check`, SHOW.txt `cargo llvm-cov report --text` for the same run (llvm-cov's
annotated source), ROOT the repository it was built from, and MAJOR the
PostgreSQL major, 18 or 19. It prints Markdown, in three parts:

1. the totals per crate: lines, regions, branches and functions, each
   as covered of count, summed from llvm-cov's summary of each file;
2. the totals per file for the lexer (every file of pg-lexer), pg-parser's
   driver.rs, the actions (actions/, with the generated actions as one
   line) and the runtime (runtime/), from the same summaries;
3. the branches of those files that did not go both ways, by file and by
   function, with the condition's text and the way it never went. The
   generated actions are one line, a count.

A branch is a condition of an `if`, a `while`, a `let ... else` or a lazy
`&&` or `||`, which rustc's branch coverage counts both ways: true and
false. llvm-cov counts each way as one branch, so a condition that always
went the same way is one branch of two not covered, and one that never
ran is two. It does not count a way whose counter rustc made the constant
zero, which llvm-cov calls folded: both ways of each condition of a
function that was never compiled into the binary (a `const fn` that runs
only at compile time, or a generic function that nothing instantiates)
or of code that the compiler removed (a `debug_assert!` in a release
build), and one way of a condition whose value it knew. The JSON export
does not say which ways are folded, and the annotated source does, so the
report reads both. Part 3 lists folded conditions apart, as not counted;
its count of missed branches for each file is the summary's, and the
report says so where it is not.

A condition of a generic function has a record for each instantiation:
part 3 merges them, so a way that one instantiation took counts as
taken. A function is the innermost one whose code holds the condition:
llvm-cov counts each closure as a function of its own. Function names
are demangled with binutils' c++filt, without the crates' hashes and
without the generic arguments of an instantiation; without c++filt they
stay mangled.

Only the standard library: the script runs where the coverage ran.
"""

import json
import os
import re
import subprocess
import sys

# The files of parts 2 and 3, by the prefix of their path from ROOT, in
# the order the report gives them.
AREAS = [
    ("pg-lexer", "crates/pg-lexer/src/"),
    ("pg-parser's driver", "crates/pg-parser/src/driver.rs"),
    ("the actions", "crates/pg-parser/src/actions/"),
    ("the runtime", "crates/pg-parser/src/runtime/"),
]

# The generated actions, one line in parts 2 and 3.
GENERATED_ACTIONS = "crates/pg-parser/src/actions/generated/"

# A branch of llvm-cov's annotated source: `  |  Branch (35:11): [True: 9.35k,
# False: 0]`, with one `|` more for each macro expansion it sits in.
BRANCH_LINE = re.compile(r"^\s*\|(?:\s*\|)*\s*Branch \((\d+):(\d+)\): \[(.*)\]\s*$")


def plural(n, one, many):
    """`n` and the word for that many."""
    return f"{n:,} {one if n == 1 else many}"


def relative(path, root):
    """`path` from `root`, with `..` resolved, or the path as it is."""
    path = os.path.normpath(path)
    root = os.path.normpath(root) + os.sep
    return path[len(root):] if path.startswith(root) else path


def crate_of(rel):
    """The crate that a file belongs to: `crates/<name>/...` gives <name>."""
    parts = rel.split("/")
    if len(parts) > 2 and parts[0] == "crates":
        return parts[1]
    return parts[0]


def area_of(rel):
    """The area of part 2 that holds `rel`, or None."""
    for name, prefix in AREAS:
        if rel == prefix or (prefix.endswith("/") and rel.startswith(prefix)):
            return name
    return None


def unit_of(rel, major):
    """The line of parts 2 and 3 that `rel` counts in: the file itself, or
    the generated actions as one."""
    if rel.startswith(GENERATED_ACTIONS):
        return f"{GENERATED_ACTIONS}pg{major}/ (every file)"
    return rel


class Totals:
    """Covered of count, for each of the four kinds that llvm-cov sums."""

    KINDS = ("lines", "regions", "branches", "functions")

    def __init__(self):
        self.count = {k: 0 for k in self.KINDS}
        self.covered = {k: 0 for k in self.KINDS}

    def add(self, summary):
        for k in self.KINDS:
            self.count[k] += summary[k]["count"]
            self.covered[k] += summary[k]["covered"]

    def cell(self, kind):
        count, covered = self.count[kind], self.covered[kind]
        if count == 0:
            return "-"
        return f"{covered:,} / {count:,} ({100.0 * covered / count:.1f}%)"

    def missed(self, kind):
        return self.count[kind] - self.covered[kind]


def demangle(names):
    """Each name demangled by c++filt, without crate hashes or the generic
    arguments of the instantiation; the names as they are without c++filt."""
    names = list(names)
    try:
        run = subprocess.run(
            ["c++filt"],
            input="\n".join(names) + "\n",
            capture_output=True,
            text=True,
            check=True,
        )
        out = run.stdout.split("\n")[: len(names)]
    except (OSError, subprocess.CalledProcessError):
        return {n: n for n in names}
    if len(out) != len(names):
        return {n: n for n in names}
    return {n: tidy(d) for n, d in zip(names, out)}


def tidy(name):
    """A demangled name without `[hash]` after each crate's name, and
    without the generic arguments at its end (`::<T>`)."""
    name = re.sub(r"\[[0-9a-f]+\]", "", name)
    if name.endswith(">"):
        depth = 0
        for i in range(len(name) - 1, -1, -1):
            c = name[i]
            if c == ">":
                depth += 1
            elif c == "<":
                depth -= 1
                if depth == 0:
                    if name[:i].endswith("::"):
                        name = name[: i - 2]
                    break
    return name


def folded_marks(show_lines, root):
    """From llvm-cov's annotated source, for each branch by (file, line,
    column): whether its true way and its false way are folded. A way is
    folded only if it is in every record of the place."""
    marks = {}
    current = None
    for line in show_lines:
        if line.startswith("/") and line.rstrip().endswith(":"):
            current = relative(line.rstrip()[:-1], root)
            continue
        m = BRANCH_LINE.match(line)
        if m is None or current is None:
            continue
        text = m.group(3)
        if text == "Folded - Ignored":
            ways = (True, True)
        else:
            true_text, _, false_text = text.partition(", ")
            ways = (true_text == "Folded", false_text == "Folded")
        key = (current, int(m.group(1)), int(m.group(2)))
        old = marks.get(key)
        marks[key] = ways if old is None else (old[0] and ways[0], old[1] and ways[1])
    return marks


def spans(functions, root):
    """For each file, the functions whose code it holds: (start, end, name)
    with start and end as (line, column), one per span, however many
    instantiations share it. A function's span covers its code regions
    in its own file (file_id 0), not those that macros expanded."""
    by_file = {}
    for f in functions:
        regions = [r for r in f["regions"] if r[5] == 0 and r[7] == 0]
        if not regions or not f["filenames"]:
            continue
        rel = relative(f["filenames"][0], root)
        start = min((r[0], r[1]) for r in regions)
        end = max((r[2], r[3]) for r in regions)
        by_file.setdefault(rel, {}).setdefault((start, end), f["name"])
    return {
        rel: [(s, e, n) for (s, e), n in sorted(found.items())]
        for rel, found in by_file.items()
    }


def innermost(spans_of_file, line, col):
    """The smallest span that holds (line, col), or None."""
    best = None
    for start, end, name in spans_of_file:
        if start <= (line, col) <= end:
            if best is None or (start >= best[0] and end <= best[1]):
                best = (start, end, name)
    return best


def missed_ways(true_count, false_count, true_folded, false_folded):
    """How a branch did not go both ways, and how many of the branches that
    llvm-cov counts it missed: (None, 0) when it went every way that
    counts, ("folded", 0) when neither way counts."""
    if true_folded and false_folded:
        return "folded", 0
    never_true = true_count == 0 and not true_folded
    never_false = false_count == 0 and not false_folded
    if never_true and never_false:
        return "never ran", 2
    if never_true:
        return "never true" + (" (false is folded)" if false_folded else ""), 1
    if never_false:
        return "never false" + (" (true is folded)" if true_folded else ""), 1
    return None, 0


def condition_text(lines, ls, cs, le, ce, width=70):
    """The condition's source text, on one line, cut to `width`. `lines` are
    the file's lines as bytes, since llvm-cov's columns count bytes; the
    end column is the first byte after the condition."""
    if not lines or ls < 1 or le > len(lines):
        return "?"
    if ls == le:
        raw = lines[ls - 1][cs - 1 : ce - 1]
    else:
        parts = [lines[ls - 1][cs - 1 :]]
        parts += lines[ls : le - 1]
        parts.append(lines[le - 1][: ce - 1])
        raw = b" ".join(p.strip() for p in parts)
    text = " ".join(raw.decode("utf-8", "replace").split())
    return text if len(text) <= width else text[: width - 3] + "..."


def branches_of(file_entry):
    """A file's branch records, its own and those inside macros that it
    expands, each place once: [line_start, col_start, line_end, col_end,
    true, false, ...]. The records of one place, one per instantiation,
    are summed."""
    found = {}
    records = list(file_entry.get("branches", []))
    for expansion in file_entry.get("expansions", []):
        records += expansion.get("branches", [])
    for b in records:
        key = (b[0], b[1], b[2], b[3])
        if key in found:
            found[key][4] += b[4]
            found[key][5] += b[5]
        else:
            found[key] = list(b)
    return [found[k] for k in sorted(found)]


def report(export, show_lines, root, major, read_source=None):
    """The Markdown report, as a list of lines."""
    if read_source is None:

        def read_source(rel):
            try:
                with open(os.path.join(root, rel), "rb") as f:
                    return f.read().split(b"\n")
            except OSError:
                return []

    data = export["data"][0]
    files = [(relative(f["filename"], root), f) for f in data["files"]]
    marks = folded_marks(show_lines, root)
    out = [f"# Coverage of our crates under `pg-difftest check`, PostgreSQL {major}", ""]

    # 1. Totals per crate.
    crates = {}
    total = Totals()
    for rel, f in files:
        crates.setdefault(crate_of(rel), Totals()).add(f["summary"])
        total.add(f["summary"])
    out += [
        "## Totals per crate",
        "",
        "| Crate | Lines | Regions | Branches | Functions |",
        "|---|---|---|---|---|",
    ]
    for name in sorted(crates):
        t = crates[name]
        out.append(f"| {name} | " + " | ".join(t.cell(k) for k in Totals.KINDS) + " |")
    out.append("| all | " + " | ".join(total.cell(k) for k in Totals.KINDS) + " |")
    out.append("")

    # 2. Totals per file of the areas.
    units = {}
    for rel, f in sorted(files, key=lambda x: x[0]):
        area = area_of(rel)
        if area is None:
            continue
        unit = unit_of(rel, major)
        if unit not in units:
            units[unit] = (area, Totals(), [])
        units[unit][1].add(f["summary"])
        units[unit][2].append((rel, f))
    area_names = [a for a, _ in AREAS]
    order = sorted(units, key=lambda u: (area_names.index(units[u][0]), u))
    out += [
        "## Totals per file: the lexer, the driver, the actions and the runtime",
        "",
        "| File | Lines | Regions | Branches | Branches missed |",
        "|---|---|---|---|---|",
    ]
    for unit in order:
        _, t, _ = units[unit]
        cells = " | ".join(t.cell(k) for k in ("lines", "regions", "branches"))
        out.append(f"| `{unit}` | {cells} | {t.missed('branches'):,} |")
    out.append("")

    # 3. The branches that did not go both ways, by file and function.
    by_file = spans(data.get("functions", []), root)
    rows = {}
    for unit in order:
        for rel, f in units[unit][2]:
            source = None
            for b in branches_of(f):
                tf, ff = marks.get((rel, b[0], b[1]), (False, False))
                how, missed = missed_ways(b[4], b[5], tf, ff)
                if how is None:
                    continue
                if unit.startswith(GENERATED_ACTIONS):
                    rows.setdefault(unit, []).append((None, None, missed))
                    continue
                if source is None:
                    source = read_source(rel)
                fn = innermost(by_file.get(rel, []), b[0], b[1])
                text = condition_text(source, b[0], b[1], b[2], b[3])
                rows.setdefault(unit, []).append((fn, (b[0], text, how), missed))
    names = demangle(sorted({r[0][2] for rs in rows.values() for r in rs if r[0]}))
    out += [
        "## Branches that did not go both ways",
        "",
        "By file, then by function, in the order of the source. Each line is a",
        "condition, its line, and the way it never went. llvm-cov does not",
        "count a folded condition, whose counters rustc made the constant zero:",
        "its function was never compiled into the binary, or the compiler",
        "removed its code, as it removes a `debug_assert!` from a release build.",
        "",
    ]
    for unit in order:
        if unit not in rows:
            continue
        missed = sum(r[2] for r in rows[unit])
        folded = sum(1 for r in rows[unit] if r[2] == 0)
        summary_missed = units[unit][1].missed("branches")
        tail = ", and " + plural(folded, "folded condition", "folded conditions") if folded else ""
        if missed != summary_missed:
            tail += f" (llvm-cov's summary counts {summary_missed:,} missed)"
        if unit.startswith(GENERATED_ACTIONS):
            count = len(rows[unit])
            nfiles = len(units[unit][2])
            what = plural(missed, "branch", "branches")
            where = plural(count, "condition", "conditions")
            out += [
                f"- `{unit}`, {plural(nfiles, 'file', 'files')}: {what} missed{tail}, in {where} (not listed)",
                "",
            ]
            continue
        out += [f"### `{unit}`: {plural(missed, 'branch', 'branches')} missed{tail}", ""]
        groups = {}
        for fn, item, _ in rows[unit]:
            key = (fn[0], fn[2]) if fn else ((0, 0), "?")
            groups.setdefault(key, []).append(item)
        for (start, name), items in sorted(groups.items()):
            shown = names.get(name, name)
            out.append(f"- `{shown}` (L{start[0]}):")
            for line, text, how in items:
                out.append(f"  - L{line} `{text}`: {how}")
        out.append("")
    return out


def self_test():
    """The report of a small export, against what it must say."""
    root = "/r"

    def branch(ls, cs, le, ce, t, f):
        return [ls, cs, le, ce, t, f, 0, 0, 4]

    def summary(n, c):
        return {k: {"count": n, "covered": c} for k in Totals.KINDS}

    export = {
        "data": [
            {
                "files": [
                    {
                        "filename": "/r/crates/pg-lexer/src/../src/lexer.rs",
                        "summary": summary(10, 7),
                        "branches": [
                            branch(2, 8, 2, 14, 5, 0),
                            branch(4, 12, 4, 17, 3, 3),
                            branch(6, 5, 6, 6, 0, 0),
                            branch(9, 8, 9, 14, 0, 0),
                            branch(10, 8, 10, 9, 4, 0),
                        ],
                        "expansions": [{"branches": [branch(2, 8, 2, 14, 1, 0)]}],
                    },
                    {
                        "filename": "/r/crates/pg-parser/src/actions/generated/pg18/g01.rs",
                        "summary": summary(4, 2),
                        "branches": [branch(1, 1, 1, 5, 0, 0)],
                    },
                    {
                        "filename": "/r/crates/pg-ast/src/list.rs",
                        "summary": summary(6, 6),
                        "branches": [],
                    },
                ],
                "functions": [
                    {
                        "name": "outer",
                        "filenames": ["/r/crates/pg-lexer/src/lexer.rs"],
                        "regions": [[1, 1, 11, 2, 1, 0, 0, 0]],
                    },
                    {
                        "name": "inner",
                        "filenames": ["/r/crates/pg-lexer/src/lexer.rs"],
                        "regions": [[5, 5, 7, 6, 1, 0, 0, 0]],
                    },
                ],
            }
        ]
    }
    show = [
        "/r/crates/pg-lexer/src/lexer.rs:",
        "    2|      5|    if a == b {",
        "  ------------------",
        "  |  Branch (2:8): [True: 5, False: 0]",
        "  ------------------",
        "  |  Branch (9:8): [Folded - Ignored]",
        "  |  Branch (10:8): [True: 4, Folded]",
    ]
    source = {
        "crates/pg-lexer/src/lexer.rs": [
            b"fn outer() {",
            b"    if a == b {",
            b"        let c = || {",
            b"        while d < e {}",
            b"        if",
            b"    f {",
            b"        };",
            b"}",
            b"    if g == 1 {}",
            b"    if h {}",
            b"}",
        ]
    }
    lines = report(export, show, root, 18, read_source=lambda rel: source.get(rel, []))
    text = "\n".join(lines)
    expect = [
        "| pg-ast | 6 / 6 (100.0%) |",
        "| pg-lexer | 7 / 10 (70.0%) |",
        "| all | 15 / 20 (75.0%) |",
        "| `crates/pg-lexer/src/lexer.rs` | 7 / 10 (70.0%)",
        "| `crates/pg-parser/src/actions/generated/pg18/ (every file)` | 2 / 4 (50.0%)",
        "### `crates/pg-lexer/src/lexer.rs`: 3 branches missed, and 1 folded condition",
        "- `outer` (L1):\n  - L2 `a == b`: never false\n  - L9 `g == 1`: folded",
        "- `inner` (L5):\n  - L6 `f`: never ran",
        "- `crates/pg-parser/src/actions/generated/pg18/ (every file)`, 1 file: 2 branches "
        "missed, in 1 condition (not listed)",
    ]
    failed = [e for e in expect if e not in text]
    assert "pg-ast/src/list.rs" not in text.split("## Totals per file")[1], text
    assert "L4 " not in text and "L10 " not in text, text
    assert "summary counts" not in text, text
    assert missed_ways(0, 0, False, True) == ("never true (false is folded)", 1)
    assert missed_ways(3, 0, False, True) == (None, 0)
    assert tidy("<pg_ast[37a9c497b879907e]::ast::Ast>::try_get::<pg_ast[3a]::Node<u8>>") == (
        "<pg_ast::ast::Ast>::try_get"
    )
    assert tidy("pg_lexer[1f]::lexer::lex::{closure#0}") == "pg_lexer::lexer::lex::{closure#0}"
    assert condition_text([b"  if x", b"    && y {"], 1, 6, 2, 9) == "x && y"
    assert condition_text(["  if 'é' == c {".encode()], 1, 6, 1, 15) == "'é' == c"
    if failed:
        print(text)
        for e in failed:
            print("missing:", repr(e))
        sys.exit(1)
    print("coverage-rust.py: self-test passed")


def main(argv):
    if argv[1:] == ["--self-test"]:
        self_test()
        return
    if len(argv) != 5 or argv[4] not in ("18", "19"):
        sys.exit("usage: coverage-rust.py REPORT.json SHOW.txt ROOT 18|19, or --self-test")
    with open(argv[1], encoding="utf-8") as f:
        export = json.load(f)
    with open(argv[2], encoding="utf-8", errors="replace") as f:
        show = f.read().split("\n")
    print("\n".join(report(export, show, argv[3], argv[4])))


if __name__ == "__main__":
    main(sys.argv)
