/*
 * The C API between pg-oracle's Rust side and vanilla PostgreSQL.
 *
 * Rules (docs/design.md, "The oracle"):
 *  - Every entry point runs the PostgreSQL call inside its own memory context
 *    and PG_TRY/sigsetjmp, entirely in C. siglongjmp must never cross a Rust
 *    frame.
 *  - Results are copied into malloc'd buffers before the memory context is
 *    deleted; Rust frees them with pgo_free_*.
 *  - Errors are captured with CopyErrorData: sqlstate, message, detail,
 *    hint, cursor. Notices and warnings are captured too, in order (the elog
 *    stub must not drop them; pgtk's does).
 *
 * TODO(M1): implement in oracle.c; keep this header the single source of
 * truth for src/ffi.rs.
 */
#ifndef PGO_ORACLE_H
#define PGO_ORACLE_H

#include <stddef.h>
#include <stdint.h>

typedef struct PgoGucs
{
	int			standard_conforming_strings;	/* bool */
	int			backslash_quote;	/* 0 off, 1 on, 2 safe_encoding */
	int			escape_string_warning;	/* bool */
} PgoGucs;

typedef struct PgoMessage
{
	int			elevel;			/* ERROR, WARNING, NOTICE (PostgreSQL's values) */
	char		sqlstate[6];
	char	   *message;
	char	   *detail;			/* NULL if none */
	char	   *hint;			/* NULL if none */
	int			cursor;			/* 1-based character position, 0 if none */
} PgoMessage;

typedef struct PgoParseResult
{
	int			accepted;
	PgoMessage	error;			/* valid if !accepted */
	PgoMessage *notices;
	size_t		n_notices;
	char	   *node_text;		/* nodeToStringWithLocations(parsetree), if accepted;
								 * NULL if outNode hit check_stack_depth */
	int32_t    *stmt_spans;		/* 2 * n_stmts: stmt_location, stmt_len */
	size_t		n_stmts;
} PgoParseResult;

typedef struct PgoToken
{
	int			code;			/* gram.h token number */
	int			start;			/* yylloc */
	int			end;			/* yylloc + strlen(scanbuf + yylloc), right after the call */
	int			value_kind;		/* 0 none, 1 ival, 2 str, 3 keyword */
	int			ival;
	char	   *str;			/* str or keyword text */
} PgoToken;

typedef struct PgoLexResult
{
	PgoToken   *tokens;			/* ends with the EOF token unless an error occurred */
	size_t		n_tokens;
	int			failed;
	PgoMessage	error;
	PgoMessage *notices;
	size_t		n_notices;
} PgoLexResult;

/* raw_parser(sql, mode) with nodeToStringWithLocations of the result. */
void		pgo_parse(const char *sql, int mode, const PgoGucs *gucs, PgoParseResult *out);
void		pgo_free_parse(PgoParseResult *res);

/* core_yylex (filtered = 0) or base_yylex (filtered = 1) until EOF or error. */
void		pgo_lex(const char *sql, int filtered, const PgoGucs *gucs, PgoLexResult *out);
void		pgo_free_lex(PgoLexResult *res);

/* Recognizer: base_yylex tokens through a gram.c built with yacc-noact.c
 * (no actions), for milestone M1. Returns accepted, fills error otherwise. */
int			pgo_recognize(const char *sql, const PgoGucs *gucs, PgoMessage *error);

/* "<tag> <commit>" of the PostgreSQL this library was built from. */
const char *pgo_pin(void);

#endif							/* PGO_ORACLE_H */
