/*
 * The C API between pg-oracle's Rust side (src/ffi.rs) and vanilla
 * PostgreSQL. src/ffi.rs mirrors every declaration here; change both
 * together.
 *
 * Rules (docs/design.md, "The oracle"; decisions D22 and D27):
 *  - pgo_init runs first, once, on the thread that makes every later call.
 *    The other entry points abort if called from another thread, because
 *    PostgreSQL keeps its error state, memory contexts and stack base in
 *    process globals.
 *  - Every entry point runs PostgreSQL inside its own memory context and
 *    PG_TRY, entirely in C: siglongjmp never crosses a Rust frame.
 *  - Results are copied into malloc'd memory before that context is
 *    deleted; the caller releases them with pgo_free_*.
 *  - Errors are what PostgreSQL's own elog.c recorded (CopyErrorData).
 *    NOTICE, WARNING and INFO messages are captured in the order they were
 *    emitted, which is what a client with client_min_messages = notice
 *    receives.
 */
#ifndef PGO_ORACLE_H
#define PGO_ORACLE_H

#include <stddef.h>
#include <stdint.h>

/* The scanner's GUCs (parser.h), set before every call. */
typedef struct PgoGucs
{
	int			standard_conforming_strings;	/* bool */
	int			backslash_quote;	/* BACKSLASH_QUOTE_OFF 0, ON 1,
									 * SAFE_ENCODING 2 */
	int			escape_string_warning;	/* bool */
} PgoGucs;

typedef struct PgoMessage
{
	const char *severity;		/* "ERROR", "WARNING", "NOTICE", "INFO", ...,
								 * as elog.c's error_severity names it; a
								 * string constant, not freed */
	char		sqlstate[6];	/* five characters and a NUL */
	char	   *message;		/* never NULL */
	char	   *detail;			/* NULL if none */
	char	   *hint;			/* NULL if none */
	int			cursor;			/* 1-based character position, 0 if none */
	char	   *filename;		/* ErrorData.filename: the base name of the
								 * file of the ereport or elog call; NULL if
								 * none */
	int			lineno;			/* ErrorData.lineno: its line */
} PgoMessage;

typedef struct PgoParseResult
{
	int			accepted;
	PgoMessage	error;			/* if !accepted */
	PgoMessage *notices;
	size_t		n_notices;
	/* nodeToStringWithLocations of the result list, if accepted ... */
	char	   *node_text;
	/* ... unless the writer itself raised an error (check_stack_depth on a
	 * very deep tree): then node_text is NULL and this is set. */
	int			node_text_failed;
	PgoMessage	node_text_error;
	/* stmt_location, stmt_len of each RawStmt in the result, in order */
	int32_t    *stmt_spans;		/* 2 * n_stmts values */
	size_t		n_stmts;
} PgoParseResult;

typedef struct PgoToken
{
	int			code;			/* gram.h token number; 0 is end of input */
	int			start;			/* yylloc */
	int			end;			/* yylloc + strlen(scanbuf + yylloc), read right
								 * after the call (parser.c reads token ends
								 * this way) */
	int			value_kind;		/* PGO_VALUE_* */
	int			ival;
	char	   *str;			/* string or keyword text; NULL otherwise */
} PgoToken;

#define PGO_VALUE_NONE		0
#define PGO_VALUE_INT		1	/* ICONST, PARAM */
#define PGO_VALUE_STR		2	/* IDENT, UIDENT, FCONST, SCONST, USCONST,
								 * BCONST, XCONST, Op */
#define PGO_VALUE_KEYWORD	3	/* keywords and their _LA rewrites */

typedef struct PgoLexResult
{
	PgoToken   *tokens;			/* ends with the end-of-input token unless
								 * the scanner raised an error */
	size_t		n_tokens;
	int			failed;
	PgoMessage	error;			/* if failed */
	PgoMessage *notices;
	size_t		n_notices;
} PgoLexResult;

/*
 * Set up PostgreSQL's globals as a backend's startup would, on the calling
 * thread: memory contexts, UTF-8 as the database encoding, the stack base,
 * and max_stack_depth = 2048 kB through its assign hook (decision D22).
 * Must be the first call; later calls do nothing.
 */
void		pgo_init(void);

/* raw_parser(sql, mode), its RawStmt spans and nodeToStringWithLocations. */
void		pgo_parse(const char *sql, int mode, const PgoGucs *gucs,
					  PgoParseResult *out);
void		pgo_free_parse(PgoParseResult *res);

/* core_yylex (filtered = 0) or base_yylex (filtered = 1) until end of input
 * or the first error. */
void		pgo_lex(const char *sql, int filtered, const PgoGucs *gucs,
					PgoLexResult *out);
void		pgo_free_lex(PgoLexResult *res);

/*
 * The recognizer: base_yylex's tokens through gram.y's automaton with every
 * action removed (csrc/yacc-noact.c), so only the grammar decides. Returns
 * 1 for accept; otherwise 0, with the error in *error, which the caller
 * releases with pgo_free_message. Notices are discarded.
 */
int			pgo_recognize(const char *sql, const PgoGucs *gucs,
						  PgoMessage *error);
void		pgo_free_message(PgoMessage *msg);

/*
 * Timing, for `pg-difftest bench` (milestone M5). The loop runs in C
 * between two readings of CLOCK_MONOTONIC and keeps nothing it produces,
 * so the time is PostgreSQL's work alone, without the copying of tokens,
 * trees and messages that the entry points above do.
 *
 * The batch is n statements stored one after another in texts[0..len),
 * each ending in a NUL; gucs[i] holds the scanner settings of statement i.
 * The statements' addresses are found, and the settings checked, before
 * the clock starts. Each statement runs in a memory context that lives for
 * the whole call and is reset after it, as a backend resets MessageContext
 * once per query (postgres.c L4356-L4362 and L4544-L4547 at the pin); the
 * resets are timed. The targets:
 *
 *  PGO_BENCH_RAW_PARSER: raw_parser(stmt, RAW_PARSE_DEFAULT);
 *  PGO_BENCH_RAW_PARSER_NEW_CONTEXT: the same in a context created for the
 *    statement and deleted after it, instead of the reset;
 *  PGO_BENCH_CORE_YYLEX: raw_parser's scanner setup (scanner_init,
 *    parser_init), core_yylex until end of input, scanner_finish;
 *  PGO_BENCH_BASE_YYLEX: the same with base_yylex, the lookahead filter;
 *  PGO_BENCH_RECOGNIZE: raw_parser with the action-free automaton in place
 *    of base_yyparse, as pgo_recognize runs it: the LR driver and the
 *    lexer without the trees.
 *
 * checksum adds up list_length of every raw_parser result, (code << 32) +
 * location of every token before end of input, or 1 per statement the
 * recognizer accepts, so that the caller can check that the loop did the
 * work it meant to time. An ERROR
 * ends the loop: failed is set, failed_at is the statement's index, error
 * holds the ERROR (release it with pgo_free_message) and elapsed_ns is 0.
 * Notices are not captured.
 */
#define PGO_BENCH_RAW_PARSER				0
#define PGO_BENCH_RAW_PARSER_NEW_CONTEXT	1
#define PGO_BENCH_CORE_YYLEX				2
#define PGO_BENCH_BASE_YYLEX				3
#define PGO_BENCH_RECOGNIZE					4

typedef struct PgoBenchResult
{
	int64_t		elapsed_ns;
	uint64_t	checksum;
	int			failed;
	size_t		failed_at;
	PgoMessage	error;			/* if failed */
} PgoBenchResult;

void		pgo_bench(int target, const char *texts, size_t len, size_t n,
					  const PgoGucs *gucs, PgoBenchResult *out);

/*
 * Memory, for `pg-difftest bench` built with its count-allocations
 * feature: raw_parser over a batch as PGO_BENCH_RAW_PARSER runs it, in
 * the same kind of context, reset after each statement, untimed. For each
 * statement:
 *
 *  palloc_calls, palloc_bytes: the calls that reach the context's alloc
 *    method (palloc, palloc0, palloc_extended, MemoryContextAlloc and the
 *    like), and the sizes they ask for. repalloc and pfree reach AllocSet
 *    through the chunk's header, not the context, and are not counted;
 *  blocks, block_bytes: the blocks the context holds after the statement,
 *    beyond those it held empty (MemoryContextMemConsumed's nblocks and
 *    totalspace, less the empty context's), so the blocks AllocSet
 *    malloc'd for the statement and still holds. A block freed during
 *    the statement, a large chunk's, is not seen.
 *
 * stmt_out has n elements. out's checksum and error are pgo_bench's for
 * PGO_BENCH_RAW_PARSER; elapsed_ns is 0.
 */
typedef struct PgoStmtMemory
{
	uint64_t	palloc_calls;
	uint64_t	palloc_bytes;
	uint64_t	blocks;
	uint64_t	block_bytes;
} PgoStmtMemory;

void		pgo_bench_memory(const char *texts, size_t len, size_t n,
							 const PgoGucs *gucs, PgoStmtMemory *stmt_out,
							 PgoBenchResult *out);

/*
 * Timing of one input, for the cost fuzz target (TODO.md item 24):
 * raw_parser(sql, mode) once, in any parse mode, timed inside C as
 * pgo_bench times a statement. The memory context is created before the
 * clock starts and reset before it stops, as a backend resets
 * MessageContext once per query; the reset is timed. An ERROR does not
 * stop the clock early: elog.c's work up to the longjmp and
 * FlushErrorState in PG_CATCH are part of the time, and accepted is 0.
 * Notices are not captured. Nothing is kept.
 */
typedef struct PgoTimeResult
{
	int64_t		elapsed_ns;
	int			accepted;
} PgoTimeResult;

void		pgo_time_parse(const char *sql, int mode, const PgoGucs *gucs,
						   PgoTimeResult *out);

/*
 * Memory of one input, for pg-difftest scale (TODO.md item 15):
 * raw_parser(sql, mode) once, as pgo_time_parse runs it but untimed, in
 * pgo_bench_memory's counting context. memory is what the parse asked of
 * the context up to its return or its ERROR, counted as pgo_bench_memory
 * counts a statement; elog.c's own allocations are in ErrorContext and
 * are not counted. accepted is 0 after an ERROR. Notices are not
 * captured. Nothing is kept.
 */
typedef struct PgoMemoryResult
{
	PgoStmtMemory memory;
	int			accepted;
} PgoMemoryResult;

void		pgo_memory_parse(const char *sql, int mode, const PgoGucs *gucs,
							 PgoMemoryResult *out);

/* "<tag> <commit>" of the PostgreSQL this library was built from. */
const char *pgo_pin(void);

/* The max_stack_depth (kB) that pgo_init set. */
int			pgo_max_stack_depth(void);

#endif							/* PGO_ORACLE_H */
