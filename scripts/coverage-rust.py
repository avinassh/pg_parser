#!/usr/bin/env python3
"""The report of scripts/coverage-rust.sh, from llvm-cov's exports.

    python3 scripts/coverage-rust.py REPORT.json SHOW.txt ROOT MAJOR > MAJOR.md
    python3 scripts/coverage-rust.py REPORT.json SHOW.txt ROOT MAJOR \
        --record RECORD --toolchain NIGHTLY --llvm-cov VERSION [--write] > MAJOR.md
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
   function, with the condition's text and the way it never went.

With --record it also compares those branches with the major's record of
them, crates/pg-difftest/baselines/<major>-rust-coverage.tsv, which gives
each a reason why no input takes it (TODO.md item 12, decision D130): it
fails, on standard error and with exit status 1, on a branch missed that
the record does not list, on a listed one that no longer is, on a reason
that is still `-`, and on a record whose pin (pins.tsv's), toolchain or
cargo-llvm-cov is not this run's. A branch is a line of the record by its
file, function, condition and way, not by its line, which moves with each
change above it. With --write it rewrites the record instead, keeping the
reason of each branch that stays. RECORD_HEADER says how to read it.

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
    return text if width is None else shorten(text, width)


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


class Row:
    """A condition of part 3 that did not go both ways, or is folded."""

    def __init__(self, rel, start, function, line, text, how, missed):
        self.rel = rel
        self.start = start
        self.function = function
        self.line = line
        self.text = text
        self.how = how
        self.missed = missed


def shorten(text, width=70):
    """`text` cut to `width` characters, for the report."""
    return text if len(text) <= width else text[: width - 3] + "..."


def missed_rows(data, marks, root, units, order, read_source):
    """For each unit of part 2, its conditions that did not go both ways,
    folded ones included, in the order of the source; and each function's
    demangled name, by its mangled one."""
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
                if source is None:
                    source = read_source(rel)
                fn = innermost(by_file.get(rel, []), b[0], b[1])
                start, name = (fn[0], fn[2]) if fn else ((0, 0), "?")
                text = condition_text(source, b[0], b[1], b[2], b[3], width=None)
                rows.setdefault(unit, []).append(Row(rel, start, name, b[0], text, how, missed))
    names = demangle(sorted({r.function for rs in rows.values() for r in rs if r.function != "?"}))
    return rows, names


def report(export, show_lines, root, major, read_source=None):
    """The Markdown report, as a list of lines, and the keys of the
    branches that the record lists (`record_rows`)."""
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
    rows, names = missed_rows(data, marks, root, units, order, read_source)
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
        missed = sum(r.missed for r in rows[unit])
        folded = sum(1 for r in rows[unit] if r.missed == 0)
        summary_missed = units[unit][1].missed("branches")
        tail = ", and " + plural(folded, "folded condition", "folded conditions") if folded else ""
        if missed != summary_missed:
            tail += f" (llvm-cov's summary counts {summary_missed:,} missed)"
        nfiles = len(units[unit][2])
        files = f", {plural(nfiles, 'file', 'files')}" if nfiles > 1 else ""
        out += [f"### `{unit}`{files}: {plural(missed, 'branch', 'branches')} missed{tail}", ""]
        groups = {}
        for r in rows[unit]:
            groups.setdefault((r.rel, r.start, r.function), []).append(r)
        for (rel, start, name), items in sorted(groups.items()):
            shown = names.get(name, name)
            where = f"`{rel.rsplit('/', 1)[-1]}` L{start[0]}" if rel != unit else f"L{start[0]}"
            out.append(f"- `{shown}` ({where}):")
            for r in items:
                out.append(f"  - L{r.line} `{shorten(r.text)}`: {r.how}")
        out.append("")
    return out, record_rows(rows, order, names)


# The record's header: what it is, and how to read and change it.
RECORD_HEADER = """\
# The branches of our lexer, driver, actions and runtime that `pg-difftest
# check` does not take both ways, and why no input takes them (TODO.md item
# 12, decision D130). Written by `scripts/coverage-rust.sh --write`, which
# keeps the reason of each branch that stays; the reasons are written by
# hand. The counts belong to the compiler and to cargo-llvm-cov: `toolchain`
# and `cargo-llvm-cov` name those that made them, and the script refuses
# others. Then a line per branch, by file and in the order of the source:
# the file; the function that holds the condition, demangled, without the
# crates' hashes and generic arguments; the condition's text; the way it
# never went: never true, never false, or never ran (both ways); and the
# reason, `-` for none yet. A condition that a function holds twice has a
# line for each, in order. A folded condition, which llvm-cov does not
# count, has none. A reason cites PostgreSQL's files at the pin, as scan.l
# L620, and names our code by function, not by line: our lines move, and
# the record does not hold them. Another pin moves PostgreSQL's, so read
# the reasons again after a `--write` that follows a pin bump.
"""


def record_rows(rows, order, names):
    """The rows that the record lists: those that missed a branch, folded
    ones left out, in the order of part 3, each as its key (file,
    function, condition, way)."""
    keys = []
    for unit in order:
        for r in sorted(rows.get(unit, []), key=lambda r: (r.rel, r.line)):
            if r.missed:
                keys.append((r.rel, names.get(r.function, r.function), r.text, r.how))
    return keys


def branch_count(keys):
    """The branches that `keys` miss: both of a condition that never ran,
    one of any other."""
    return sum(2 if way == "never ran" else 1 for *_, way in keys)


def pin_of(root, major):
    """The tag and commit that pins.tsv pins for `major`."""
    with open(os.path.join(root, "pins.tsv"), encoding="utf-8") as f:
        for line in f:
            fields = line.rstrip("\n").split("\t")
            if fields and fields[0] == f"pg{major}" and len(fields) >= 3:
                return fields[1], fields[2]
    raise ValueError(f"pins.tsv has no pg{major} line")


def read_record(text):
    """The record's settings, by name, and its entries, each as (key,
    reason, line number); or an error for a line it cannot read."""
    settings, entries = {}, []
    for n, line in enumerate(text.split("\n"), 1):
        if not line or line.startswith("#"):
            continue
        fields = line.split("\t")
        if fields[0] in ("pin", "toolchain", "cargo-llvm-cov"):
            settings[fields[0]] = fields[1:]
            continue
        if len(fields) != 5 or not all(fields):
            raise ValueError(f"line {n}: expected file, function, condition, way and reason")
        entries.append((tuple(fields[:4]), fields[4], n))
    return settings, entries


def compare_record(keys, entries):
    """What differs between the branches missed and the record's entries:
    (new, gone, unexplained), each a list of keys. Keys are matched as a
    multiset: the nth of a repeated key matches its nth entry."""
    want = {}
    for key, reason, _ in entries:
        want.setdefault(key, []).append(reason)
    have = {}
    for key in keys:
        have[key] = have.get(key, 0) + 1
    new = [k for k in dict.fromkeys(keys) for _ in range(max(0, have[k] - len(want.get(k, []))))]
    gone = [k for k in want for _ in range(max(0, len(want[k]) - have.get(k, 0)))]
    unexplained = []
    for key in dict.fromkeys(keys):
        for reason in want.get(key, [])[: have[key]]:
            if reason == "-":
                unexplained.append(key)
    return new, gone, unexplained


def write_record(keys, entries, pin, toolchain, llvm_cov):
    """The record's text for `keys`, with the reason of each entry that
    stays (the nth of a repeated key keeps its nth reason), and `-` for a
    new one."""
    reasons = {}
    for key, reason, _ in entries:
        reasons.setdefault(key, []).append(reason)
    lines = [
        RECORD_HEADER.rstrip("\n"),
        f"pin\t{pin[0]}\t{pin[1]}",
        f"toolchain\t{toolchain}",
        f"cargo-llvm-cov\t{llvm_cov}",
    ]
    used = {}
    for key in keys:
        i = used.get(key, 0)
        used[key] = i + 1
        kept = reasons.get(key, [])
        lines.append("\t".join(key + ((kept[i] if i < len(kept) else "-"),)))
    return "\n".join(lines) + "\n"


def check_record(keys, record_path, shown, root, major, toolchain, llvm_cov, write):
    """Compare the branches missed with the record, or rewrite it with
    `write`; print what differs to standard error, and return whether
    the run passes."""
    pin = pin_of(root, major)
    try:
        with open(record_path, encoding="utf-8") as f:
            text = f.read()
    except FileNotFoundError:
        text = ""
    try:
        settings, entries = read_record(text)
    except ValueError as e:
        print(f"coverage-rust.py: {shown}: {e}", file=sys.stderr)
        return False
    if write:
        written = write_record(keys, entries, pin, toolchain, llvm_cov)
        with open(record_path, "w", encoding="utf-8") as f:
            f.write(written)
        unexplained = compare_record(keys, read_record(written)[1])[2]
        tail = f", {len(unexplained)} without a reason" if unexplained else ""
        print(
            f"coverage-rust.py: wrote {shown}: {plural(len(keys), 'condition', 'conditions')}, "
            f"{plural(branch_count(keys), 'branch', 'branches')}{tail}",
            file=sys.stderr,
        )
        return True
    problems = []
    for name, value in (("pin", list(pin)), ("toolchain", [toolchain]), ("cargo-llvm-cov", [llvm_cov])):
        if settings.get(name) != value:
            got = " ".join(settings.get(name, [])) or "none"
            problems.append(f"its {name} is {got}, not {' '.join(value)}: run with --write, and read each reason again")
    new, gone, unexplained = compare_record(keys, entries)
    for label, found in (("NEW", new), ("GONE", gone), ("UNEXPLAINED", unexplained)):
        for key in found:
            print(f"{label}\t" + "\t".join(key), file=sys.stderr)
    print(
        f"coverage-rust.py: against {shown}: {len(new)} new branch(es) missed, "
        f"{len(gone)} listed branch(es) taken or gone, {len(unexplained)} without a reason",
        file=sys.stderr,
    )
    for p in problems:
        print(f"coverage-rust.py: {shown}: {p}", file=sys.stderr)
    if new or gone or unexplained:
        print(
            "coverage-rust.py: give a branch that some input takes that input in "
            "crates/pg-difftest/inputs/recognizer.txt, and any other the reason that none "
            "can; --write rewrites the record and keeps the reasons (decision D130)",
            file=sys.stderr,
        )
    return not (problems or new or gone or unexplained)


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
                        "filename": "/r/crates/pg-parser/src/actions/generated/pg18/g02.rs",
                        "summary": summary(2, 2),
                        "branches": [],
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
                    {
                        "name": "rule_1",
                        "filenames": ["/r/crates/pg-parser/src/actions/generated/pg18/g01.rs"],
                        "regions": [[1, 1, 2, 2, 1, 0, 0, 0]],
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
        ],
        "crates/pg-parser/src/actions/generated/pg18/g01.rs": [b"if x.is_some() {", b"}"],
    }
    lines, keys = report(export, show, root, 18, read_source=lambda rel: source.get(rel, []))
    text = "\n".join(lines)
    expect = [
        "| pg-ast | 6 / 6 (100.0%) |",
        "| pg-lexer | 7 / 10 (70.0%) |",
        "| all | 17 / 22 (77.3%) |",
        "| `crates/pg-lexer/src/lexer.rs` | 7 / 10 (70.0%)",
        "| `crates/pg-parser/src/actions/generated/pg18/ (every file)` | 4 / 6 (66.7%)",
        "### `crates/pg-lexer/src/lexer.rs`: 3 branches missed, and 1 folded condition",
        "- `outer` (L1):\n  - L2 `a == b`: never false\n  - L9 `g == 1`: folded",
        "- `inner` (L5):\n  - L6 `f`: never ran",
        "### `crates/pg-parser/src/actions/generated/pg18/ (every file)`, 2 files: 2 branches "
        "missed\n\n- `rule_1` (`g01.rs` L1):\n  - L1 `if x`: never ran",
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
    assert condition_text([b"  if " + b"x" * 80], 1, 6, 1, 86, width=None) == "x" * 80

    # The record: its keys, in the order of part 3, without the folded
    # condition; then what a record that differs gives.
    lexer, gen = "crates/pg-lexer/src/lexer.rs", "crates/pg-parser/src/actions/generated/pg18/g01.rs"
    assert keys == [
        (lexer, "outer", "a == b", "never false"),
        (lexer, "inner", "f", "never ran"),
        (gen, "rule_1", "if x", "never ran"),
    ], keys
    pin, tc, lc = ("REL_18_7", "f5c4"), "nightly-x", "0.9.4"
    text0 = write_record(keys, [], pin, tc, lc)
    assert text0.startswith(RECORD_HEADER), text0
    assert "\npin\tREL_18_7\tf5c4\ntoolchain\tnightly-x\ncargo-llvm-cov\t0.9.4\n" in text0, text0
    settings, entries = read_record(text0)
    assert settings == {"pin": ["REL_18_7", "f5c4"], "toolchain": ["nightly-x"], "cargo-llvm-cov": ["0.9.4"]}
    assert compare_record(keys, entries) == ([], [], keys), entries
    assert branch_count(keys) == 5
    explained = [(k, f"reason {i}", 0) for i, k in enumerate(keys)]
    assert compare_record(keys, explained) == ([], [], [])
    # A new branch, and a listed one that is gone.
    moved = keys[:2] + [(gen, "rule_1", "if y", "never ran")]
    assert compare_record(moved, explained) == ([moved[2]], [keys[2]], [])
    # A condition twice in a function: the nth matches the nth entry,
    # and a rewrite keeps each its own reason.
    twice = keys[:1] * 2
    assert compare_record(twice, explained[:1]) == ([keys[0]], [], [])
    two = [(keys[0], "first", 0), (keys[0], "second", 0)]
    assert compare_record(keys[:1], two) == ([], [keys[0]], [])
    rewritten = write_record(twice, two + explained[1:], pin, tc, lc)
    assert rewritten.endswith("\tfirst\n" + "\t".join(keys[0]) + "\tsecond\n"), rewritten
    assert read_record(rewritten)[1][1][:2] == (keys[0], "second")
    # A rewrite drops the reason of a branch that is gone.
    assert "reason 2" not in write_record(keys[:2], explained, pin, tc, lc)
    try:
        read_record("a\tb\tc\n")
        raise AssertionError("a short line reads")
    except ValueError as e:
        assert str(e).startswith("line 1:"), e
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
    usage = (
        "usage: coverage-rust.py REPORT.json SHOW.txt ROOT 18|19 "
        "[--record FILE --toolchain NAME --llvm-cov VERSION [--write]], or --self-test"
    )
    args, opts, flags = [], {}, set()
    rest = argv[1:]
    while rest:
        a = rest.pop(0)
        if a in ("--record", "--toolchain", "--llvm-cov") and rest:
            opts[a] = rest.pop(0)
        elif a == "--write":
            flags.add(a)
        elif a.startswith("--"):
            sys.exit(usage)
        else:
            args.append(a)
    if len(args) != 4 or args[3] not in ("18", "19"):
        sys.exit(usage)
    if "--record" in opts and not ("--toolchain" in opts and "--llvm-cov" in opts):
        sys.exit(usage)
    if "--write" in flags and "--record" not in opts:
        sys.exit(usage)
    report_json, show_txt, root, major = args
    with open(report_json, encoding="utf-8") as f:
        export = json.load(f)
    with open(show_txt, encoding="utf-8", errors="replace") as f:
        show = f.read().split("\n")
    lines, keys = report(export, show, root, major)
    print("\n".join(lines))
    if "--record" in opts:
        path = opts["--record"]
        ok = check_record(
            keys,
            path,
            relative(os.path.abspath(path), root),
            root,
            major,
            opts["--toolchain"],
            opts["--llvm-cov"],
            "--write" in flags,
        )
        if not ok:
            sys.exit(1)


if __name__ == "__main__":
    main(sys.argv)
