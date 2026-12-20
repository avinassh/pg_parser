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

/* "<tag> <commit>" of the PostgreSQL this library was built from. */
const char *pgo_pin(void);

/* The max_stack_depth (kB) that pgo_init set. */
int			pgo_max_stack_depth(void);

#endif							/* PGO_ORACLE_H */
