#!/usr/bin/env python3
"""The mutants that survive a run of scripts/mutants.sh, against a record.

scripts/mutants.sh runs cargo-mutants on our lexer, filter, driver,
dispatch of actions and runtime (TODO.md item 13, decision D131), then
this script. It reads:

  --outcomes DIR   cargo-mutants' mutants.out/: outcomes.json, and the log
                   of each mutant, where scripts/mutants-cargo.sh writes
                   "mutants-cargo: step N ran past its limit" for a step
                   that a mutant made hang;
  --listing FILE   `cargo-mutants --list --json` for the same files, every
                   mutant with its place, which a partial run needs to
                   place the record's other mutants;
  --record FILE    crates/pg-difftest/baselines/pg<major>-mutants.tsv.

A mutant survives when it is missed (the tests pass) or times out at
cargo-mutants' own limit. The record lists each one that survives, with a
reason, written by hand, that no input catches it. A mutant has no line
number in the record, since its line moves with every change above it: it
is named by its file, its function, cargo-mutants' description of the
change, and the occurrence of that change in that function, in the order
of the source (1 unless the function has the same change in two places).

The check fails on a mutant that survives and that the record does not
list, on a listed one that the run caught or could not build, or that no
longer exists, on one whose outcome changed between missed and timeout,
on an entry whose reason is `-`, and on a pin or a cargo-mutants other
than the record's. A partial run (--partial: mutants.sh given further
arguments for cargo-mutants, such as a --file or -F filter) checks only
the mutants that it ran, and the record's entries that no longer exist.
--write rewrites the record with the mutants that survive, keeping each
one's reason; a partial run keeps the entries of the mutants that it did
not run.

--report FILE writes the counts by area and outcome, and each survivor by
file and function, with its place in this tree and its reason.
--self-test runs the script's own tests.
"""

import argparse
import json
import os
import sys

OUTCOMES = {
    "CaughtMutant": "caught",
    "MissedMutant": "missed",
    "Timeout": "timeout",
    "Unviable": "unviable",
}
SURVIVES = ("missed", "timeout")
AREAS = ("the lexer", "the filter", "the driver", "the dispatch", "the runtime")
HANG = "ran past its limit"

HEADER = """\
# The mutants of our lexer, filter, driver, dispatch of actions and runtime
# that survive cargo-mutants' run of our tests, and why no input catches
# them (TODO.md item 13, decision D131). Written by `scripts/mutants.sh
# --write`, which keeps the reason of each mutant that stays; the reasons
# are written by hand. `pin` names the pin, and `cargo-mutants` the version
# whose mutants these are: another version makes other mutants, and the
# script refuses it. Then a line per mutant, by file and in the order of
# the source: the file; the function, as cargo-mutants names it, or `-`
# outside one; cargo-mutants' description of the change; the occurrence of
# that change in that function, in the order of the source; the outcome,
# `missed` (every test passes) or `timeout` (cargo-mutants' limit of 300 s
# ended the tests); and the reason, `-` for none yet. A reason cites
# PostgreSQL's files at the pin, as scan.l L620, and names our code by
# function, not by line: our lines move, and the record does not hold them.
"""


def plural(n, one, many=None):
    return f"{n} {one if n == 1 else (many or one + 's')}"


def area_of(path):
    if path == "crates/pg-lexer/src/filter.rs":
        return "the filter"
    if path.startswith("crates/pg-lexer/src/"):
        return "the lexer"
    if path == "crates/pg-parser/src/driver.rs":
        return "the driver"
    if path.startswith("crates/pg-parser/src/runtime/"):
        return "the runtime"
    if path.startswith("crates/pg-parser/src/actions/"):
        return "the dispatch"
    return "other"


class Mutant:
    """One mutant: its file, function, change and place."""

    def __init__(self, m):
        self.file = m["file"]
        function = m.get("function")
        self.function = function["function_name"] if function else "-"
        start = m["span"]["start"]
        self.line, self.col = start["line"], start["column"]
        self.name = m["name"]
        change = self.name
        prefix = f"{self.file}:{self.line}:{self.col}: "
        if change.startswith(prefix):
            change = change[len(prefix):]
        suffix = f" in {self.function}"
        if function and change.endswith(suffix):
            change = change[: -len(suffix)]
        self.change = change

    def place(self):
        return (self.file, self.line, self.col)

    def base(self):
        return (self.file, self.function, self.change)


def keyed(mutants):
    """{key: mutant}, where a key is (file, function, change, occurrence),
    the occurrence counted in the order of the source from 1."""
    seen = {}
    out = {}
    for m in sorted(mutants, key=lambda m: (m.place(), m.name)):
        n = seen.get(m.base(), 0) + 1
        seen[m.base()] = n
        out[m.base() + (n,)] = m
    return out


def read_outcomes(outcomes_dir):
    """The run's outcomes: {name: (outcome, hung)} and cargo-mutants'
    version; fails unless the baseline passed."""
    with open(os.path.join(outcomes_dir, "outcomes.json")) as f:
        data = json.load(f)
    result = {}
    baseline = None
    for o in data["outcomes"]:
        scenario = o["scenario"]
        if scenario == "Baseline":
            baseline = o["summary"]
            continue
        m = scenario["Mutant"]
        outcome = OUTCOMES.get(o["summary"])
        if outcome is None:
            raise SystemExit(f"mutants.py: {m['name']}: outcome {o['summary']!r} unknown")
        hung = False
        if outcome == "caught" and o.get("log_path"):
            try:
                with open(os.path.join(outcomes_dir, o["log_path"]), errors="replace") as f:
                    hung = HANG in f.read()
            except OSError:
                pass
        test = [p["duration"] for p in o.get("phase_results", []) if p["phase"] == "Test"]
        build = [p["duration"] for p in o.get("phase_results", []) if p["phase"] == "Build"]
        result[m["name"]] = (outcome, hung, sum(build) + sum(test))
    if baseline not in (None, "Success"):
        raise SystemExit(f"mutants.py: the baseline's tests did not pass: {baseline}")
    return result, data.get("cargo_mutants_version")


def read_record(text):
    """The record: (pin, version, entries), an entry being
    {"key", "outcome", "reason"}."""
    pin = version = None
    entries = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line or line.startswith("#"):
            continue
        cols = line.split("\t")
        if cols[0] == "pin" and len(cols) == 3:
            pin = f"{cols[1]}\t{cols[2]}"
        elif cols[0] == "cargo-mutants" and len(cols) == 2:
            version = cols[1]
        elif len(cols) == 6:
            file, function, change, occurrence, outcome, reason = cols
            if outcome not in SURVIVES or not occurrence.isdigit():
                raise SystemExit(f"mutants.py: record line {n}: {line!r}")
            key = (file, function, change, int(occurrence))
            entries.append({"key": key, "outcome": outcome, "reason": reason})
        else:
            raise SystemExit(f"mutants.py: record line {n}: {line!r}")
    return pin, version, entries


def compare(listing, ran, entries, partial):
    """What differs between the run and the record.

    listing: {key: Mutant}, every mutant of the files; ran: {key: outcome};
    entries: the record's. Returns (new, lost, changed, unexplained), lists
    of keys: survivors the record lacks; entries caught, unviable, gone or
    not run in a full run; entries whose outcome changed; entries without a
    reason."""
    listed = {e["key"]: e for e in entries}
    new = [k for k, o in ran.items() if o in SURVIVES and k not in listed]
    lost, changed, unexplained = [], [], []
    for e in entries:
        k = e["key"]
        if e["reason"] == "-":
            unexplained.append(k)
        if k not in listing:
            lost.append(k)
        elif k in ran:
            if ran[k] not in SURVIVES:
                lost.append(k)
            elif ran[k] != e["outcome"]:
                changed.append(k)
        elif not partial:
            lost.append(k)
    order = lambda k: (listing[k].place() if k in listing else (k[0], 0, 0), k)
    return (sorted(new, key=order), sorted(lost, key=order),
            sorted(changed, key=order), sorted(unexplained, key=order))


def write_record(listing, ran, entries, partial, pin, version):
    """The record's new text: the survivors, with the reasons kept."""
    reasons = {e["key"]: e["reason"] for e in entries}
    rows = {}
    if partial:
        for e in entries:
            if e["key"] in listing and e["key"] not in ran:
                rows[e["key"]] = e["outcome"]
    for k, o in ran.items():
        if o in SURVIVES:
            rows[k] = o
    lines = [HEADER.rstrip("\n"), f"pin\t{pin}", f"cargo-mutants\t{version}"]
    for k in sorted(rows, key=lambda k: (listing[k].place(), k)):
        file, function, change, occurrence = k
        reason = reasons.get(k, "-")
        lines.append(f"{file}\t{function}\t{change}\t{occurrence}\t{rows[k]}\t{reason}")
    return "\n".join(lines) + "\n"


def report(ran_mutants, outcomes, reasons, key_of):
    """The report, as Markdown."""
    counts = {a: {"caught": 0, "hung": 0, "missed": 0, "timeout": 0, "unviable": 0}
              for a in AREAS + ("other",)}
    seconds = 0.0
    for name, (outcome, hung, time) in outcomes.items():
        m = ran_mutants.get(name)
        if m is None:
            continue
        c = counts[area_of(m.file)]
        c[outcome] += 1
        if hung:
            c["hung"] += 1
        seconds += time
    out = ["# Mutants that survive", ""]
    out.append("| Area | Mutants | Caught | of which a step hung | Missed | Timeout | Unviable |")
    out.append("|---|---|---|---|---|---|---|")
    total = {k: 0 for k in ("caught", "hung", "missed", "timeout", "unviable")}
    for area in AREAS + ("other",):
        c = counts[area]
        n = c["caught"] + c["missed"] + c["timeout"] + c["unviable"]
        if area == "other" and n == 0:
            continue
        for k in total:
            total[k] += c[k]
        out.append(f"| {area} | {n} | {c['caught']} | {c['hung']} | {c['missed']} | "
                   f"{c['timeout']} | {c['unviable']} |")
    n = total["caught"] + total["missed"] + total["timeout"] + total["unviable"]
    out.append(f"| **all** | **{n}** | **{total['caught']}** | **{total['hung']}** | "
               f"**{total['missed']}** | **{total['timeout']}** | **{total['unviable']}** |")
    out.append("")
    out.append(f"The mutants' builds and tests took {seconds / 3600:.1f} h in all, "
               "summed over the jobs.")
    out.append("")
    survivors = sorted(((m, outcomes[m.name][0]) for m in ran_mutants.values()
                        if outcomes[m.name][0] in SURVIVES), key=lambda x: x[0].place())
    current = None
    for m, outcome in survivors:
        if (m.file, m.function) != current:
            current = (m.file, m.function)
            out.append("")
            out.append(f"## `{m.file}`, `{m.function}`")
            out.append("")
        reason = reasons.get(key_of[m.name], "-")
        out.append(f"- {m.line}:{m.col}, {outcome}: {m.change}. {reason}")
    return "\n".join(out) + "\n"


def check(args):
    with open(args.listing) as f:
        all_mutants = [Mutant(m) for m in json.load(f)]
    listing = keyed(all_mutants)
    by_name = {m.name: k for k, m in listing.items()}
    outcomes, version = read_outcomes(args.outcomes)
    ran = {}
    ran_mutants = {}
    for name, (outcome, _, _) in outcomes.items():
        k = by_name.get(name)
        if k is None:
            raise SystemExit(f"mutants.py: {name}: not in the listing")
        ran[k] = outcome
        ran_mutants[name] = listing[k]
    if version != args.version:
        raise SystemExit(f"mutants.py: the run's cargo-mutants is {version}, not {args.version}")

    text = ""
    if os.path.exists(args.record):
        with open(args.record) as f:
            text = f.read()
    elif not args.write:
        raise SystemExit(f"mutants.py: {args.record} does not exist; --write makes it")
    pin, rec_version, entries = read_record(text)
    if not args.write:
        if pin != args.pin:
            raise SystemExit(f"mutants.py: the record's pin is {pin!r}, not {args.pin!r}")
        if rec_version != args.version:
            raise SystemExit(f"mutants.py: the record's cargo-mutants is {rec_version}, "
                             f"not {args.version}")

    if args.report:
        reasons = {e["key"]: e["reason"] for e in entries}
        with open(args.report, "w") as f:
            f.write(report(ran_mutants, outcomes, reasons, by_name))

    if args.write:
        new_text = write_record(listing, ran, entries, args.partial, args.pin, args.version)
        with open(args.record, "w") as f:
            f.write(new_text)
        _, _, written = read_record(new_text)
        blank = sum(1 for e in written if e["reason"] == "-")
        print(f"mutants.py: wrote {args.record}: {plural(len(written), 'mutant')}, "
              f"{blank} without a reason")
        return 0

    new, lost, changed, unexplained = compare(listing, ran, entries, args.partial)

    def show(k):
        m = listing.get(k)
        where = f"{m.file}:{m.line}:{m.col}" if m else k[0]
        occurrence = f" (occurrence {k[3]})" if k[3] != 1 else ""
        return f"  {where}: {k[2]}{occurrence} in {k[1]}"

    for title, keys in (("survive and are not in the record", new),
                        ("are in the record and no longer survive, or are gone", lost),
                        ("changed between missed and timeout", changed),
                        ("have no reason", unexplained)):
        if keys:
            print(f"mutants.py: {plural(len(keys), 'mutant')} {title}:")
            for k in keys:
                print(show(k))
    print(f"mutants.py: against {args.record}: {len(new)} new survivor(s), "
          f"{len(lost)} listed caught or gone, {len(changed)} changed, "
          f"{len(unexplained)} without a reason"
          + (" (partial run)" if args.partial else ""))
    return 1 if new or lost or changed or unexplained else 0


def self_test():
    def mutant(file, fn, line, col, change):
        name = f"{file}:{line}:{col}: {change}" + (f" in {fn}" if fn else "")
        m = {"file": file, "name": name,
             "span": {"start": {"line": line, "column": col}}}
        if fn:
            m["function"] = {"function_name": fn}
        return Mutant(m)

    lx = "crates/pg-lexer/src/lexer.rs"
    rt = "crates/pg-parser/src/runtime/epilogue.rs"
    a = mutant(lx, "Lexer<'src>::next_token", 114, 33, "replace == with !=")
    b = mutant(lx, "Lexer<'src>::next_token", 120, 9, "replace == with !=")
    c = mutant(rt, "make_xml_expr", 630, 13, "delete field arg_names from struct XmlExpr expression")
    d = mutant("crates/pg-lexer/src/lib.rs", None, 168, 49, "replace - with +")
    e = mutant(lx, "Lexer<'src>::next_token", 90, 1,
               "replace Lexer<'src>::next_token -> PgResult<Token> with Default::default()")
    assert a.change == "replace == with !=" and a.function == "Lexer<'src>::next_token"
    assert d.function == "-" and d.change == "replace - with +"
    assert e.change.endswith("Default::default()")
    assert area_of(lx) == "the lexer" and area_of("crates/pg-lexer/src/filter.rs") == "the filter"
    assert area_of("crates/pg-parser/src/actions/hand/expr.rs") == "the dispatch"
    assert area_of(rt) == "the runtime" and area_of("crates/pg-parser/src/driver.rs") == "the driver"

    listing = keyed([b, a, c, d, e])
    ka = (lx, "Lexer<'src>::next_token", "replace == with !=", 1)
    kb = ka[:3] + (2,)
    kc = c.base() + (1,)
    kd = d.base() + (1,)
    assert listing[ka] is a and listing[kb] is b, "occurrences follow the source"

    # Only the second of two identical changes survives: its line says 2.
    ran = {ka: "caught", kb: "missed", kc: "missed", kd: "unviable"}
    text = write_record(listing, ran, [], False, "REL_18_7\tabc", "27.1.0")
    pin, version, entries = read_record(text)
    assert pin == "REL_18_7\tabc" and version == "27.1.0"
    assert [x["key"] for x in entries] == [kb, kc], entries
    assert "\t2\tmissed\t-" in text
    assert compare(listing, ran, entries, False) == ([], [], [], [kb, kc])

    # Reasons are kept; a caught entry, a new survivor and a changed one.
    for x in entries:
        x["reason"] = "why"
    ran2 = {ka: "missed", kb: "caught", kc: "timeout", kd: "unviable"}
    assert compare(listing, ran2, entries, False) == ([ka], [kb], [kc], [])
    text2 = write_record(listing, ran2, entries, False, "REL_18_7\tabc", "27.1.0")
    _, _, entries2 = read_record(text2)
    assert [(x["key"], x["outcome"], x["reason"]) for x in entries2] == \
        [(ka, "missed", "-"), (kc, "timeout", "why")]

    # A partial run checks what it ran, keeps the rest, and drops what is gone.
    partial = {ka: "caught"}
    assert compare(listing, partial, entries, True) == ([], [], [], [])
    assert compare(listing, partial, entries, False) == ([], [kb, kc], [], [])
    gone = [{"key": (lx, "f", "replace a with b", 1), "outcome": "missed", "reason": "x"}]
    assert compare(listing, partial, entries + gone, True)[1] == [gone[0]["key"]]
    text3 = write_record(listing, partial, entries + gone, True, "REL_18_7\tabc", "27.1.0")
    assert [x["key"] for x in read_record(text3)[2]] == [kb, kc]

    # A malformed line fails.
    for bad in ("a\tb\tc\t1\tcaught\twhy", "a\tb\tc\tx\tmissed\twhy", "a\tb"):
        try:
            read_record(bad)
        except SystemExit:
            continue
        raise AssertionError(bad)
    print("mutants.py: self-test passed")
    return 0


def main(argv):
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("--outcomes")
    p.add_argument("--listing")
    p.add_argument("--record")
    p.add_argument("--pin")
    p.add_argument("--version")
    p.add_argument("--report")
    p.add_argument("--partial", action="store_true")
    p.add_argument("--write", action="store_true")
    p.add_argument("--self-test", action="store_true")
    args = p.parse_args(argv)
    if args.self_test:
        return self_test()
    for need in ("outcomes", "listing", "record", "pin", "version"):
        if getattr(args, need) is None:
            p.error(f"--{need} is needed")
    return check(args)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
