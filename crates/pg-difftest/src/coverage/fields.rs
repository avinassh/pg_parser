//! The last counter of the coverage gate (TODO.md item 26, decision
//! D106): which fields of each node type ever hold a value other than
//! their default in the trees that `Parser::parse` builds, and which
//! values each enum field takes. A comparison with PostgreSQL checks only
//! what its inputs exercise: when no input sets a field, both sides print
//! its default, and L2 has never compared it.
//!
//! The node types and their fields are [`pg_ast::NODES`]', read by
//! position with [`pg_node_text::field`], as the node-text writer reads
//! them: every type whose outfuncs.c function is generated, and `A_Expr`
//! and `BoolExpr`. `List`, `A_Const` and the value nodes are written by
//! hand and have no fields there, so `A_Const.isnull` and the value nodes'
//! one field each are not counted. Locations are left out. A field's
//! default is its value in the node type's `Default`, which is
//! `makeNode`'s zero fill ([`Field::zero`]): NULL, NIL, zero, `false`,
//! and the enumerator whose value is 0, where gen-ast puts `#[default]`.
//! An enum field's values are the C enumerators of its enum
//! ([`pg_ast::ENUMS`]); the `Undefined` that gen-ast adds to an enum
//! without a zero enumerator is not one.
//!
//! The run walks every tree of a parse that succeeded, from its result
//! list, with an explicit stack, each node once however many paths lead
//! to it ([`Recorder::record`]), and sets a flag for each field that holds
//! another value and each value an enum field holds. The flags are atomic, so the pool's threads share one
//! [`Recorder`].
//!
//! [`PATH`] lists the gaps, one per line, each with a reason after a tab,
//! in [`pg_ast::NODES`]' order and then the field's:
//!
//! ```text
//! IntoClause.viewQuery<TAB>gram.y sets it to NULL (gram.y L4848, L4908 and L13133); …
//! JoinExpr.jointype = JoinType::JOIN_SEMI<TAB>no rule of gram.y gives it (join_type, …
//! ```
//!
//! `Node.field` is a field that never holds a value other than its
//! default, and `Node.field = Enum::VALUE` an enumerator that it never
//! holds, by their C names, as outfuncs.c writes them. Unlike the record
//! of rules and sites, the list is exact both ways: `coverage` fails when
//! a gap appears that the list does not have, and when an input fills a
//! listed one. `coverage --write` rewrites the list and keeps the reason
//! of each line that stays; a new line's reason is [`UNEXPLAINED`], and
//! `coverage` fails on it too (decision D129). A gap that some input can
//! fill gets that input in `inputs/recognizer.txt` instead of a reason.
//! The reasons cite the major's vendored lines: the list states its pin,
//! so `cargo xtask check-cites` reads an untagged citation as that
//! major's.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use pg_ast::meta::{EnumMeta, FieldKind};
use pg_ast::walk::{self, Child};
use pg_ast::{Ast, ENUMS, ListId, NODES, NodeId};
use pg_node_text::Field;

/// The list of the build's major, relative to the workspace root
/// (decision D69).
#[cfg(feature = "pg18")]
pub const PATH: &str = "crates/pg-difftest/baselines/pg18-field-coverage.txt";
#[cfg(all(feature = "pg19", not(feature = "pg18")))]
pub const PATH: &str = "crates/pg-difftest/baselines/pg19-field-coverage.txt";

/// The reason of a gap that has none yet.
pub const UNEXPLAINED: &str = "unexplained";

/// The flags of one run: a field that held a value other than its
/// default, or a value that an enum field held.
pub struct Recorder {
    /// By tag (`NodeTag as usize`): the slot of the type's first field;
    /// field `i` is that slot plus `i`.
    first: Vec<usize>,
    /// By field slot: an enum field's enum, and the slot of its first
    /// enumerator.
    enums: Vec<Option<(&'static EnumMeta, usize)>>,
    seen: Vec<AtomicBool>,
}

impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Recorder {
    /// A recorder that has seen nothing: a flag for each field of
    /// [`pg_ast::NODES`] and for each enumerator of each enum field.
    pub fn new() -> Recorder {
        let by_name: HashMap<&str, &'static EnumMeta> =
            ENUMS.iter().map(|e| (e.rust_name, e)).collect();
        let mut first = Vec::with_capacity(NODES.len());
        let mut slots = 0;
        for meta in &NODES {
            first.push(slots);
            slots += meta.fields.len();
        }
        let mut enums = vec![None; slots];
        for (meta, &base) in NODES.iter().zip(&first) {
            for (i, field) in meta.fields.iter().enumerate() {
                let FieldKind::Enum(name) = field.kind else {
                    continue;
                };
                let (Some(&e), Some(slot)) = (by_name.get(name), enums.get_mut(base + i)) else {
                    continue;
                };
                *slot = Some((e, slots));
                slots += e.enumerators.len();
            }
        }
        Recorder {
            first,
            enums,
            seen: (0..slots).map(|_| AtomicBool::new(false)).collect(),
        }
    }

    /// Record every node of the trees of `list`, a parse's result list,
    /// each once. gram.y gives each column of `SET (a, b) = (…)` the same
    /// source node (`set_clause`, L12520-L12547), and nested, that makes
    /// exponentially many paths to a node ([`walk`]): [`walk::preorder`]
    /// follows each, which takes minutes on an input of 1.6 KB. A flag a
    /// node, by its index in the arena, stops at a node seen before. The
    /// stack is explicit (AGENT.md rule 5).
    pub fn record(&self, ast: &Ast, list: ListId) {
        let mut seen = vec![false; ast.len()];
        let mut stack: Vec<NodeId> = ast.lists().items(list).iter().flatten().copied().collect();
        while let Some(id) = stack.pop() {
            match seen.get_mut(id.index()) {
                Some(flag) if *flag => continue,
                Some(flag) => *flag = true,
                // Not a node of this arena's: the parse built every id it
                // returns there.
                None => continue,
            }
            self.node(ast, id);
            walk::for_each_child(ast, id, &mut |c| match c {
                Child::Node(n) => stack.push(n),
                Child::List(l) => stack.extend(ast.lists().items(l).iter().flatten()),
            });
        }
    }

    fn node(&self, ast: &Ast, id: NodeId) {
        let tag = ast.tag(id);
        let Some(&base) = self.first.get(tag as usize) else {
            return;
        };
        for (i, meta) in tag.meta().fields.iter().enumerate() {
            if meta.kind == FieldKind::Loc {
                continue;
            }
            // Every type with fields has its arm in the generated `get`,
            // so this ends only past the last field.
            let Some(value) = pg_node_text::field(ast, id, i) else {
                break;
            };
            let slot = base + i;
            if value != Field::zero(meta.kind) {
                self.set(slot);
            }
            let (Some(&Some((e, values))), Field::Int(v)) = (self.enums.get(slot), value) else {
                continue;
            };
            if let Some(k) = e.enumerators.iter().position(|x| i64::from(x.value) == v) {
                self.set(values + k);
            }
        }
    }

    fn set(&self, slot: usize) {
        // A load first: once a flag is set, the threads only read its
        // cache line.
        if let Some(flag) = self.seen.get(slot) {
            if !flag.load(Ordering::Relaxed) {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }

    fn is_set(&self, slot: usize) -> bool {
        self.seen
            .get(slot)
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }

    /// What the run covered: the gaps, in the list's order, and the
    /// counts.
    pub fn report(&self) -> Report {
        let mut report = Report::default();
        for (meta, &base) in NODES.iter().zip(&self.first) {
            for (i, field) in meta.fields.iter().enumerate() {
                if field.kind == FieldKind::Loc {
                    continue;
                }
                let slot = base + i;
                let name = format!("{}.{}", meta.c_name, field.c_name);
                report.fields += 1;
                if self.is_set(slot) {
                    report.set += 1;
                } else {
                    report.gaps.push(name.clone());
                }
                let Some(&Some((e, values))) = self.enums.get(slot) else {
                    continue;
                };
                for (k, value) in e.enumerators.iter().enumerate() {
                    let Some(c_name) = value.c_name else {
                        continue;
                    };
                    report.values += 1;
                    if self.is_set(values + k) {
                        report.held += 1;
                    } else {
                        report.gaps.push(format!("{name} = {}::{c_name}", e.c_name));
                    }
                }
            }
        }
        report
    }
}

/// The gaps of a run, and what it counted.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Each gap's key, in [`PATH`]'s order.
    pub gaps: Vec<String>,
    /// The fields of every node type, locations left out.
    pub fields: usize,
    /// The fields that held a value other than their default.
    pub set: usize,
    /// The values of enum fields: one per field and C enumerator of its
    /// enum.
    pub values: usize,
    /// The values of enum fields held.
    pub held: usize,
}

/// One line of [`PATH`]: a gap's key and its reason.
#[derive(Debug, PartialEq, Eq)]
pub struct Line<'a> {
    pub key: &'a str,
    pub reason: &'a str,
}

/// The lines of [`PATH`], comments left out.
pub fn read(text: &str) -> Result<Vec<Line<'_>>, String> {
    let mut lines = Vec::new();
    let mut keys = HashSet::new();
    for (n, line) in text.lines().enumerate() {
        if line.starts_with('#') {
            continue;
        }
        let (key, reason) = line
            .split_once('\t')
            .ok_or_else(|| format!("{}: no tab in {line:?}", n + 1))?;
        if key.is_empty() || reason.trim().is_empty() || reason.contains('\t') {
            return Err(format!(
                "{}: {line:?} is not a gap, a tab and a reason",
                n + 1
            ));
        }
        if !keys.insert(key) {
            return Err(format!("{}: {key:?} is listed twice", n + 1));
        }
        lines.push(Line { key, reason });
    }
    Ok(lines)
}

/// The text of [`PATH`] for `report`, with the reasons of `old` kept.
pub fn write(tag: &str, commit: &str, report: &Report, old: &[Line<'_>]) -> String {
    let reasons: HashMap<&str, &str> = old.iter().map(|l| (l.key, l.reason)).collect();
    let flags = crate::paths::cargo_flags(&["coverage"]);
    let mut out = String::new();
    let _ = write!(
        out,
        "# The fields of node types that never hold a value other than their\n\
         # default in the trees that Parser::parse builds for the default inputs\n\
         # of `pg-difftest coverage`, and the values that enum fields never hold\n\
         # (TODO.md item 26, decision D106). The inputs are the sets\n\
         #     {}\n\
         # A node type's fields are pg_ast::NODES', locations left out. A\n\
         # field's default is its value in the type's Default, which is\n\
         # makeNode's zero fill. An enum field's values are its enum's C\n\
         # enumerators. Written by\n\
         #     cargo run --release -p pg-difftest {flags} -- coverage --write\n\
         # which keeps the reason of each line that stays; the reasons are\n\
         # written by hand, `{UNEXPLAINED}` for none yet. One line per gap, in\n\
         # NODES' order and then the field's: `Node.field` for a field that\n\
         # never holds a value other than its default, `Node.field = Enum::VALUE`\n\
         # for an enumerator that it never holds, by their C names; then a tab\n\
         # and the reason. `coverage` fails on a gap that this list does not\n\
         # have, on a listed gap that an input fills, and on a gap whose reason\n\
         # is `{UNEXPLAINED}`: a gap that an input can fill gets that input in\n\
         # inputs/recognizer.txt, and any other the reason that none can, with\n\
         # this pin's lines (decision D129).\n",
        super::DEFAULT_SETS
    );
    let _ = writeln!(out, "# pin {tag} {commit}");
    let _ = writeln!(
        out,
        "# {} of {} fields hold a value other than their default; {} of {} values \
         of enum fields held",
        report.set, report.fields, report.held, report.values
    );
    for gap in &report.gaps {
        let reason = reasons.get(gap.as_str()).copied().unwrap_or(UNEXPLAINED);
        let _ = writeln!(out, "{gap}\t{reason}");
    }
    out
}

/// What changed against [`PATH`].
pub struct Change {
    /// A `NEW GAP` or `FILLED` line for each, then the counts.
    pub text: String,
    /// Gaps that the list does not have.
    pub new: usize,
    /// Listed gaps that an input filled, or that are no longer a field
    /// or a value of one.
    pub filled: usize,
    /// Listed gaps that stay and whose reason is [`UNEXPLAINED`].
    pub unexplained: usize,
}

/// `listed` against the gaps of `report`.
pub fn compare(listed: &[Line<'_>], report: &Report) -> Change {
    let mut change = Change {
        text: String::new(),
        new: 0,
        filled: 0,
        unexplained: 0,
    };
    let listed_keys: HashSet<&str> = listed.iter().map(|l| l.key).collect();
    let gaps: HashSet<&str> = report.gaps.iter().map(String::as_str).collect();
    for gap in &report.gaps {
        if !listed_keys.contains(gap.as_str()) {
            change.new += 1;
            let _ = writeln!(change.text, "NEW GAP {gap}");
        }
    }
    for line in listed {
        if !gaps.contains(line.key) {
            change.filled += 1;
            let _ = writeln!(change.text, "FILLED {}", line.key);
        } else if line.reason == UNEXPLAINED {
            change.unexplained += 1;
            let _ = writeln!(change.text, "UNEXPLAINED {}", line.key);
        }
    }
    let _ = writeln!(
        change.text,
        "coverage: against {PATH}: {} new gap(s), {} listed gap(s) filled or gone, {} \
         without a reason",
        change.new, change.filled, change.unexplained
    );
    change
}

#[cfg(test)]
mod tests {
    use super::*;
    use pg_ast::{IntoClause, NodeKind, SelectStmt};
    use pg_parser::{ParseOptions, Parser};

    /// The report of a recorder that has seen `sql`'s tree.
    fn after(sql: &str) -> Report {
        let recorder = Recorder::new();
        let out = Parser::new()
            .parse(sql, &ParseOptions::default())
            .expect("parses");
        recorder.record(&out.ast, out.stmts);
        recorder.report()
    }

    fn has(report: &Report, gap: &str) -> bool {
        report.gaps.iter().any(|g| g == gap)
    }

    #[test]
    fn every_field_and_enumerator_has_a_slot() {
        let report = Recorder::new().report();
        let fields: usize = NODES
            .iter()
            .flat_map(|n| n.fields)
            .filter(|f| f.kind != FieldKind::Loc)
            .count();
        assert_eq!(report.fields, fields);
        assert_eq!(report.set, 0);
        assert_eq!(report.held, 0);
        // Every enum field's enum is in ENUMS.
        let names: HashSet<&str> = ENUMS.iter().map(|e| e.rust_name).collect();
        for field in NODES.iter().flat_map(|n| n.fields) {
            if let FieldKind::Enum(name) = field.kind {
                assert!(names.contains(name), "{name}");
            }
        }
        // With nothing seen, every field and every C enumerator is a gap,
        // once.
        assert_eq!(report.gaps.len(), report.fields + report.values);
        let unique: HashSet<&String> = report.gaps.iter().collect();
        assert_eq!(unique.len(), report.gaps.len());
    }

    #[test]
    fn a_select_sets_its_fields_and_holds_its_values() {
        let report = after("SELECT a FROM t WHERE b");
        assert!(!has(&report, "SelectStmt.targetList"));
        assert!(!has(&report, "SelectStmt.fromClause"));
        assert!(!has(&report, "SelectStmt.whereClause"));
        assert!(!has(&report, "RangeVar.relname"));
        assert!(has(&report, "SelectStmt.distinctClause"));
        assert!(has(&report, "SelectStmt.intoClause"));
        // `op` is SETOP_NONE, its default: a value held, and not a field
        // set.
        assert!(has(&report, "SelectStmt.op"));
        assert!(!has(&report, "SelectStmt.op = SetOperation::SETOP_NONE"));
        assert!(has(&report, "SelectStmt.op = SetOperation::SETOP_UNION"));
        // A location is not a field here, and a type never built has every
        // field as a gap.
        assert!(
            !report
                .gaps
                .iter()
                .any(|g| g.starts_with("RangeVar.location"))
        );
        assert!(has(&report, "IntoClause.rel"));
        let union = after("SELECT 1 UNION SELECT 2");
        assert!(!has(&union, "SelectStmt.op"));
        assert!(!has(&union, "SelectStmt.op = SetOperation::SETOP_UNION"));
        assert!(!has(&union, "SelectStmt.larg"));
    }

    #[test]
    fn a_deep_tree_is_recorded_on_a_small_stack() {
        // A tree is as deep as its input is long (AGENT.md rule 5): the
        // recorder walks it with a stack of its own, as spec_depth.rs's
        // 256 KiB thread checks for the other passes.
        let handle = std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(|| {
                let sql = format!("SELECT {}1", "1 + ".repeat(100_000));
                let report = after(&sql);
                assert!(!has(&report, "A_Expr.lexpr"));
                assert!(!has(&report, "A_Expr.kind = A_Expr_Kind::AEXPR_OP"));
            })
            .expect("spawn");
        handle.join().expect("a deep tree overflowed the stack");
    }

    #[test]
    fn a_node_that_many_paths_share_is_recorded_once() {
        // gram.y gives both columns of `SET (a, b) = (…)` the same source
        // node (`set_clause`, L12520-L12547). Nested 60 deep, as in
        // spec_depth.rs's nested_sets, 2^60 paths lead to the innermost
        // query: a walk along each would never end.
        let mut query = "SELECT 1, 1".to_owned();
        for _ in 1..60 {
            query = format!("WITH w AS (UPDATE t SET (a, b) = ({query}) RETURNING 1) SELECT 1, 1");
        }
        let sql = format!("UPDATE t SET (a, b) = ({query})");
        let (send, recv) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(after(&sql)));
        let report = recv
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("recorded within ten seconds");
        assert!(!has(&report, "MultiAssignRef.source"));
        assert!(!has(&report, "MultiAssignRef.colno"));
    }

    #[test]
    fn a_default_node_sets_nothing() {
        // A node type's Default holds every field's default, so its only
        // value held is the enumerator 0 of each enum field.
        let mut ast = Ast::new("");
        let select = ast.alloc(SelectStmt::default()).node();
        let into = ast.alloc(IntoClause::default()).node();
        let list = ast.lists_mut().list_make(&[Some(select), Some(into)]);
        let recorder = Recorder::new();
        recorder.record(&ast, list);
        let report = recorder.report();
        assert_eq!(report.set, 0, "{:?}", report.gaps);
        // One value per enum field of the two types: SelectStmt's
        // limitOption and op, and IntoClause's onCommit.
        let enum_fields = [SelectStmt::TAG, IntoClause::TAG]
            .iter()
            .flat_map(|t| t.meta().fields)
            .filter(|f| matches!(f.kind, FieldKind::Enum(_)))
            .count();
        assert_eq!(enum_fields, 3);
        assert_eq!(report.held, enum_fields);
        assert!(!has(&report, "SelectStmt.op = SetOperation::SETOP_NONE"));
        assert!(!has(
            &report,
            "SelectStmt.limitOption = LimitOption::LIMIT_OPTION_COUNT"
        ));
        assert!(!has(
            &report,
            "IntoClause.onCommit = OnCommitAction::ONCOMMIT_NOOP"
        ));
        assert!(has(
            &report,
            "IntoClause.onCommit = OnCommitAction::ONCOMMIT_DROP"
        ));
    }

    #[test]
    fn the_list_keeps_its_reasons_and_reads_back() {
        let report = Report {
            gaps: vec!["A.b".into(), "A.c = E::X".into()],
            fields: 3,
            set: 2,
            values: 2,
            held: 1,
        };
        let old = [
            Line {
                key: "A.c = E::X",
                reason: "no rule makes X",
            },
            Line {
                key: "A.d",
                reason: "gone",
            },
        ];
        let text = write("REL_18_7", "f5c41f66", &report, &old);
        assert!(
            text.ends_with(
                "# pin REL_18_7 f5c41f66\n\
                 # 2 of 3 fields hold a value other than their default; 1 of 2 values of \
                 enum fields held\n\
                 A.b\tunexplained\n\
                 A.c = E::X\tno rule makes X\n"
            ),
            "{text}"
        );
        assert_eq!(
            read(&text),
            Ok(vec![
                Line {
                    key: "A.b",
                    reason: "unexplained"
                },
                Line {
                    key: "A.c = E::X",
                    reason: "no rule makes X"
                },
            ])
        );
        assert!(read("A.b unexplained").is_err_and(|e| e.starts_with("1: no tab")));
        assert!(read("# x\nA.b\t ").is_err_and(|e| e.starts_with("2: ")));
        assert!(read("A.b\tx\nA.b\ty").is_err_and(|e| e.contains("twice")));
    }

    #[test]
    fn a_gap_new_or_filled_is_a_change() {
        let report = Report {
            gaps: vec!["A.b".into(), "A.c".into()],
            ..Report::default()
        };
        let line = |key| Line { key, reason: "why" };
        let same = compare(&[line("A.b"), line("A.c")], &report);
        assert_eq!((same.new, same.filled, same.unexplained), (0, 0, 0));
        let change = compare(&[line("A.b"), line("A.d")], &report);
        assert_eq!((change.new, change.filled, change.unexplained), (1, 1, 0));
        assert_eq!(
            change.text,
            format!(
                "NEW GAP A.c\nFILLED A.d\n\
                 coverage: against {PATH}: 1 new gap(s), 1 listed gap(s) filled or gone, 0 \
                 without a reason\n"
            )
        );
    }

    #[test]
    fn a_gap_without_a_reason_is_counted() {
        // What `coverage --write` gives a new gap fails the gate until a
        // reason replaces it (decision D129); a filled gap counts as filled
        // whatever its reason.
        let report = Report {
            gaps: vec!["A.b".into(), "A.c".into()],
            ..Report::default()
        };
        let lines = [
            Line {
                key: "A.b",
                reason: UNEXPLAINED,
            },
            Line {
                key: "A.c",
                reason: "no rule sets it",
            },
            Line {
                key: "A.d",
                reason: UNEXPLAINED,
            },
        ];
        let change = compare(&lines, &report);
        assert_eq!((change.new, change.filled, change.unexplained), (0, 1, 1));
        assert!(
            change.text.starts_with("UNEXPLAINED A.b\nFILLED A.d\n"),
            "{}",
            change.text
        );
        // A reason that only contains the word is a reason.
        let kept = [Line {
            key: "A.b",
            reason: "unexplained by gram.y",
        }];
        let report = Report {
            gaps: vec!["A.b".into()],
            ..Report::default()
        };
        assert_eq!(compare(&kept, &report).unexplained, 0);
    }
}
