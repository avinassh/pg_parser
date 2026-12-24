/*
 * Oracle entry points over vanilla PostgreSQL. See oracle.h for the
 * contract, and decision D27 for what is linked: PostgreSQL's own scanner,
 * grammar, node functions, memory contexts, elog.c, mbutils.c and
 * stack_depth.c, with backend_stubs.c standing in only for code those files
 * reference but a parse never reaches.
 *
 * Every entry point has the same shape:
 *
 *   pgo_enter: check the thread, set the scanner GUCs, start capturing
 *   new memory context
 *   PG_TRY: call PostgreSQL, copy what it returned into malloc'd memory
 *   PG_CATCH: CopyErrorData, FlushErrorState, copy the error
 *   delete the memory context
 *   pgo_leave: hand over the captured notices
 *
 * pgo_bench, the timing loop, has the same shape without the capturing
 * and the copying: it keeps nothing PostgreSQL returns.
 *
 * Locals assigned inside a PG_TRY block and read after it are volatile, or
 * live behind a pointer, as setjmp requires.
 */
#include "postgres.h"

#include <pthread.h>
#include <time.h>

#include "common/keywords.h"
#include "gramparse.h"
#include "mb/pg_wchar.h"
#include "miscadmin.h"
#include "nodes/parsenodes.h"
#include "parser/parser.h"
#include "parser/scanner.h"
#include "utils/elog.h"
#include "utils/guc_hooks.h"
#include "utils/memutils.h"

#include "oracle.h"

#ifndef PGO_PIN
#error "build.rs defines PGO_PIN as \"<tag> <commit>\""
#endif

/* gram.y's automaton without actions: build.rs compiles it from csrc/yacc-noact.c. */
extern int	pgo_noact_yyparse(core_yyscan_t yyscanner);

/*
 * A server's InitializeGUCOptionsFromEnvironment raises max_stack_depth from
 * its boot value (100 kB) to this when the stack rlimit allows, as it does
 * under the usual 8 MB limit (guc.c). The oracle's thread has a 64 MiB stack,
 * so the limit, not the thread, decides where 54001 is raised.
 */
#define PGO_MAX_STACK_DEPTH_KB 2048

static bool pgo_initialized = false;
static pthread_t pgo_thread;

/* Token codes below this bound that are keywords or their _LA rewrites. */
#define PGO_MAX_TOKEN 1024
static bool pgo_keyword_token[PGO_MAX_TOKEN];

/* Messages below ERROR, captured by pgo_emit_log_hook during one call. */
static bool pgo_capturing = false;
static PgoMessage *pgo_notices;
static size_t pgo_n_notices;
static size_t pgo_notices_cap;

pg_noreturn static void
pgo_fatal(const char *where, const char *what)
{
	fprintf(stderr, "pg-oracle: %s: %s\n", where, what);
	fflush(stderr);
	abort();
}

static void *
pgo_malloc(size_t size)
{
	void	   *p = malloc(size == 0 ? 1 : size);

	if (p == NULL)
		pgo_fatal("malloc", "out of memory");
	return p;
}

static char *
pgo_strdup(const char *s)
{
	size_t		len;
	char	   *copy;

	if (s == NULL)
		return NULL;
	len = strlen(s) + 1;
	copy = pgo_malloc(len);
	memcpy(copy, s, len);
	return copy;
}

/* elog.c's error_severity, untranslated. */
static const char *
pgo_severity(int elevel)
{
	switch (elevel)
	{
		case DEBUG1:
		case DEBUG2:
		case DEBUG3:
		case DEBUG4:
		case DEBUG5:
			return "DEBUG";
		case LOG:
		case LOG_SERVER_ONLY:
			return "LOG";
		case INFO:
			return "INFO";
		case NOTICE:
			return "NOTICE";
		case WARNING:
		case WARNING_CLIENT_ONLY:
			return "WARNING";
		case ERROR:
			return "ERROR";
		case FATAL:
			return "FATAL";
		case PANIC:
			return "PANIC";
		default:
			return "???";
	}
}

/* What a client would receive for edata (elog.c, send_message_to_frontend). */
static void
pgo_copy_message(PgoMessage *dst, const ErrorData *edata)
{
	dst->severity = pgo_severity(edata->elevel);
	memcpy(dst->sqlstate, unpack_sql_state(edata->sqlerrcode), 5);
	dst->sqlstate[5] = '\0';
	/* send_message_to_frontend sends this when errmsg was never called */
	dst->message = pgo_strdup(edata->message ? edata->message : "missing error text");
	dst->detail = pgo_strdup(edata->detail);
	dst->hint = pgo_strdup(edata->hint);
	dst->cursor = edata->cursorpos;
	/* __FILE__ cut to its base name by errfinish. CopyErrorData pallocs a
	 * copy (elog.c), which dies with its memory context, so copy it too. */
	dst->filename = pgo_strdup(edata->filename);
	dst->lineno = edata->lineno;
}

/*
 * Called by EmitErrorReport for every message below ERROR that errstart
 * decided to build. With whereToSendOutput = DestNone and log_min_messages =
 * INFO (backend_stubs.c) that is the same set a server with default settings
 * builds; of those, a client with client_min_messages = notice receives
 * INFO, NOTICE and WARNING. Clearing output_to_server keeps them out of
 * stderr, as elog.c allows a hook to do.
 *
 * FATAL and PANIC end the process right after this (proc_exit, abort), so
 * their text goes to stderr to explain the crash.
 */
static void
pgo_emit_log_hook(ErrorData *edata)
{
	if (edata->elevel >= FATAL)
	{
		fprintf(stderr, "pg-oracle: PostgreSQL raised %s: %s\n",
				pgo_severity(edata->elevel),
				edata->message ? edata->message : "missing error text");
		fflush(stderr);
	}
	if (pgo_capturing &&
		(edata->elevel == INFO || edata->elevel == NOTICE || edata->elevel == WARNING))
	{
		if (pgo_n_notices == pgo_notices_cap)
		{
			size_t		cap = pgo_notices_cap ? 2 * pgo_notices_cap : 4;
			PgoMessage *grown = realloc(pgo_notices, cap * sizeof(PgoMessage));

			if (grown == NULL)
				pgo_fatal("pgo_emit_log_hook", "out of memory");
			pgo_notices = grown;
			pgo_notices_cap = cap;
		}
		pgo_copy_message(&pgo_notices[pgo_n_notices++], edata);
	}
	edata->output_to_server = false;
}

void
pgo_init(void)
{
	if (pgo_initialized)
	{
		if (!pthread_equal(pthread_self(), pgo_thread))
			pgo_fatal("pgo_init", "called again from another thread");
		return;
	}
	pgo_thread = pthread_self();

	MemoryContextInit();
	SetDatabaseEncoding(PG_UTF8);

	/*
	 * The client encoding stays SQL_ASCII. The parser reads it only in
	 * scan.l's backslash_quote = safe_encoding check (L709-L711), which asks
	 * whether it is a client-only encoding; that is false for SQL_ASCII, as
	 * for a UTF8 client.
	 */

	/* stack_depth.c: no stack base means check_stack_depth never fires */
	(void) set_stack_base();
	/* guc.c sets the variable after calling the assign hook */
	assign_max_stack_depth(PGO_MAX_STACK_DEPTH_KB, NULL);
	max_stack_depth = PGO_MAX_STACK_DEPTH_KB;

	emit_log_hook = pgo_emit_log_hook;

	for (int i = 0; i < ScanKeywords.num_keywords; i++)
	{
		if (ScanKeywordTokens[i] >= PGO_MAX_TOKEN)
			pgo_fatal("pgo_init", "keyword token code out of range");
		pgo_keyword_token[ScanKeywordTokens[i]] = true;
	}
	/* parser.c rewrites these from keyword tokens and keeps the keyword value */
	pgo_keyword_token[FORMAT_LA] = true;
	pgo_keyword_token[NOT_LA] = true;
	pgo_keyword_token[NULLS_LA] = true;
	pgo_keyword_token[WITH_LA] = true;
	pgo_keyword_token[WITHOUT_LA] = true;

	pgo_initialized = true;
}

static void
pgo_check_thread(const char *where)
{
	if (!pgo_initialized)
		pgo_fatal(where, "pgo_init has not run");
	if (!pthread_equal(pthread_self(), pgo_thread))
		pgo_fatal(where, "called from a thread other than pgo_init's");
}

static void
pgo_check_gucs(const char *where, const PgoGucs *gucs)
{
	if (gucs->backslash_quote != BACKSLASH_QUOTE_OFF &&
		gucs->backslash_quote != BACKSLASH_QUOTE_ON &&
		gucs->backslash_quote != BACKSLASH_QUOTE_SAFE_ENCODING)
		pgo_fatal(where, "backslash_quote must be 0, 1 or 2");
#if PG_VERSION_NUM >= 190000

	/*
	 * PostgreSQL 19's scanner reads only backslash_quote. Its server refuses
	 * standard_conforming_strings = off (variable.c,
	 * check_standard_conforming_strings) and has no escape_string_warning,
	 * so a request for either describes no PG 19 session.
	 */
	if (gucs->standard_conforming_strings == 0)
		pgo_fatal(where, "PostgreSQL 19 has no standard_conforming_strings = off");
	if (gucs->escape_string_warning == 0)
		pgo_fatal(where, "PostgreSQL 19 has no escape_string_warning");
#endif
}

/*
 * scanner_init copies these into the scanner (scan.l L1265-L1267);
 * PostgreSQL 19's copies only backslash_quote, and its
 * standard_conforming_strings is a static of guc_tables.c.
 */
static inline void
pgo_set_gucs(const PgoGucs *gucs)
{
#if PG_VERSION_NUM < 190000
	standard_conforming_strings = gucs->standard_conforming_strings != 0;
#endif
	backslash_quote = gucs->backslash_quote;
#if PG_VERSION_NUM < 190000
	escape_string_warning = gucs->escape_string_warning != 0;
#endif
}

static void
pgo_enter(const char *where, const PgoGucs *gucs)
{
	pgo_check_thread(where);
	pgo_check_gucs(where, gucs);
	pgo_set_gucs(gucs);

	pgo_capturing = true;
	pgo_notices = NULL;
	pgo_n_notices = 0;
	pgo_notices_cap = 0;
}

static void
pgo_leave(PgoMessage **notices, size_t *n_notices)
{
	pgo_capturing = false;
	*notices = pgo_notices;
	*n_notices = pgo_n_notices;
	pgo_notices = NULL;
	pgo_n_notices = 0;
	pgo_notices_cap = 0;
}

/* The PG_CATCH half of every entry point. */
static void
pgo_catch(MemoryContext cxt, PgoMessage *dst)
{
	ErrorData  *edata;

	/* elog.c leaves us in ErrorContext, which CopyErrorData must not use */
	MemoryContextSwitchTo(cxt);
	edata = CopyErrorData();
	FlushErrorState();
	pgo_copy_message(dst, edata);
}

static void
pgo_free_message_fields(PgoMessage *msg)
{
	free(msg->message);
	free(msg->detail);
	free(msg->hint);
	free(msg->filename);
	msg->message = msg->detail = msg->hint = msg->filename = NULL;
}

void
pgo_free_message(PgoMessage *msg)
{
	pgo_free_message_fields(msg);
}

static void
pgo_free_messages(PgoMessage *msgs, size_t n)
{
	for (size_t i = 0; i < n; i++)
		pgo_free_message_fields(&msgs[i]);
	free(msgs);
}

/* outfuncs.c's writer recurses and calls check_stack_depth, so it can fail
 * on a tree raw_parser built without trouble (open question 6). */
static void
pgo_write_tree(List *tree, PgoParseResult *out)
{
	MemoryContext cxt = CurrentMemoryContext;

	PG_TRY();
	{
		out->node_text = pgo_strdup(nodeToStringWithLocations(tree));
	}
	PG_CATCH();
	{
		out->node_text_failed = 1;
		pgo_catch(cxt, &out->node_text_error);
	}
	PG_END_TRY();
}

static void
pgo_record_spans(List *tree, PgoParseResult *out)
{
	ListCell   *lc;
	size_t		n = 0;

	out->stmt_spans = pgo_malloc(2 * sizeof(int32_t) * list_length(tree));
	foreach(lc, tree)
	{
		RawStmt    *stmt = (RawStmt *) lfirst(lc);

		/* RAW_PARSE_TYPE_NAME returns a TypeName, the other modes RawStmts */
		if (!IsA(stmt, RawStmt))
			continue;
		out->stmt_spans[2 * n] = stmt->stmt_location;
		out->stmt_spans[2 * n + 1] = stmt->stmt_len;
		n++;
	}
	out->n_stmts = n;
}

void
pgo_parse(const char *sql, int mode, const PgoGucs *gucs, PgoParseResult *out)
{
	MemoryContext cxt;
	MemoryContext oldcxt;

	memset(out, 0, sizeof(*out));
	pgo_enter("pgo_parse", gucs);
	if (mode < RAW_PARSE_DEFAULT || mode > RAW_PARSE_PLPGSQL_ASSIGN3)
		pgo_fatal("pgo_parse", "mode is not a RawParseMode");

	cxt = AllocSetContextCreate(TopMemoryContext, "pgo_parse", ALLOCSET_DEFAULT_SIZES);
	oldcxt = MemoryContextSwitchTo(cxt);
	PG_TRY();
	{
		List	   *tree = raw_parser(sql, (RawParseMode) mode);

		out->accepted = 1;
		pgo_record_spans(tree, out);
		pgo_write_tree(tree, out);
	}
	PG_CATCH();
	{
		pgo_catch(cxt, &out->error);
	}
	PG_END_TRY();
	MemoryContextSwitchTo(oldcxt);
	MemoryContextDelete(cxt);
	pgo_leave(&out->notices, &out->n_notices);
}

void
pgo_free_parse(PgoParseResult *res)
{
	pgo_free_message_fields(&res->error);
	pgo_free_messages(res->notices, res->n_notices);
	free(res->node_text);
	pgo_free_message_fields(&res->node_text_error);
	free(res->stmt_spans);
	memset(res, 0, sizeof(*res));
}

static void
pgo_push_token(PgoLexResult *out, size_t *cap, int code, int start, int end,
			   const core_YYSTYPE *val)
{
	PgoToken   *tok;

	if (out->n_tokens == *cap)
	{
		size_t		grown_cap = *cap ? 2 * *cap : 16;
		PgoToken   *grown = realloc(out->tokens, grown_cap * sizeof(PgoToken));

		if (grown == NULL)
			pgo_fatal("pgo_lex", "out of memory");
		out->tokens = grown;
		*cap = grown_cap;
	}
	tok = &out->tokens[out->n_tokens++];
	memset(tok, 0, sizeof(*tok));
	tok->code = code;
	tok->start = start;
	tok->end = end;
	switch (code)
	{
		case ICONST:
		case PARAM:
			tok->value_kind = PGO_VALUE_INT;
			tok->ival = val->ival;
			break;
		case IDENT:
		case UIDENT:
		case FCONST:
		case SCONST:
		case USCONST:
		case BCONST:
		case XCONST:
		case Op:
			tok->value_kind = PGO_VALUE_STR;
			tok->str = pgo_strdup(val->str);
			break;
		default:
			if (code >= 256 && code < PGO_MAX_TOKEN && pgo_keyword_token[code])
			{
				tok->value_kind = PGO_VALUE_KEYWORD;
				tok->str = pgo_strdup(val->keyword);
			}
			break;
	}
}

/* raw_parser's scanner setup for RAW_PARSE_DEFAULT (parser.c), then one
 * token at a time. */
static void
pgo_lex_all(const char *sql, int filtered, PgoLexResult *out)
{
	base_yy_extra_type *yyextra = palloc0(sizeof(base_yy_extra_type));
	core_yyscan_t yyscanner;
	size_t		cap = 0;

	yyscanner = scanner_init(sql, &yyextra->core_yy_extra,
							 &ScanKeywords, ScanKeywordTokens);
	yyextra->have_lookahead = false;
	parser_init(yyextra);
	for (;;)
	{
		YYSTYPE		lval;
		YYLTYPE		lloc;
		int			code;
		int			end;

		if (filtered)
			code = base_yylex(&lval, &lloc, yyscanner);
		else
			code = core_yylex(&lval.core_yystype, &lloc, yyscanner);
		end = lloc + (int) strlen(yyextra->core_yy_extra.scanbuf + lloc);
		pgo_push_token(out, &cap, code, lloc, end, &lval.core_yystype);
		if (code == 0)
			break;
	}
	scanner_finish(yyscanner);
}

void
pgo_lex(const char *sql, int filtered, const PgoGucs *gucs, PgoLexResult *out)
{
	MemoryContext cxt;
	MemoryContext oldcxt;

	memset(out, 0, sizeof(*out));
	pgo_enter("pgo_lex", gucs);
	cxt = AllocSetContextCreate(TopMemoryContext, "pgo_lex", ALLOCSET_DEFAULT_SIZES);
	oldcxt = MemoryContextSwitchTo(cxt);
	PG_TRY();
	{
		pgo_lex_all(sql, filtered, out);
	}
	PG_CATCH();
	{
		out->failed = 1;
		pgo_catch(cxt, &out->error);
	}
	PG_END_TRY();
	MemoryContextSwitchTo(oldcxt);
	MemoryContextDelete(cxt);
	pgo_leave(&out->notices, &out->n_notices);
}

void
pgo_free_lex(PgoLexResult *res)
{
	for (size_t i = 0; i < res->n_tokens; i++)
		free(res->tokens[i].str);
	free(res->tokens);
	pgo_free_message_fields(&res->error);
	pgo_free_messages(res->notices, res->n_notices);
	memset(res, 0, sizeof(*res));
}

/* raw_parser (parser.c) with the action-free automaton in place of
 * base_yyparse. Like raw_parser, a nonzero result without an error is
 * not a rejection; with no actions there is no YYABORT to produce one. */
static void
pgo_recognize_one(const char *sql)
{
	base_yy_extra_type *yyextra = palloc0(sizeof(base_yy_extra_type));
	core_yyscan_t yyscanner;

	yyscanner = scanner_init(sql, &yyextra->core_yy_extra,
							 &ScanKeywords, ScanKeywordTokens);
	yyextra->have_lookahead = false;
	parser_init(yyextra);
	(void) pgo_noact_yyparse(yyscanner);
	scanner_finish(yyscanner);
}

int
pgo_recognize(const char *sql, const PgoGucs *gucs, PgoMessage *error)
{
	MemoryContext cxt;
	MemoryContext oldcxt;
	volatile int accepted = 0;
	PgoMessage *notices;
	size_t		n_notices;

	memset(error, 0, sizeof(*error));
	pgo_enter("pgo_recognize", gucs);
	cxt = AllocSetContextCreate(TopMemoryContext, "pgo_recognize", ALLOCSET_DEFAULT_SIZES);
	oldcxt = MemoryContextSwitchTo(cxt);
	PG_TRY();
	{
		pgo_recognize_one(sql);
		accepted = 1;
	}
	PG_CATCH();
	{
		pgo_catch(cxt, error);
	}
	PG_END_TRY();
	MemoryContextSwitchTo(oldcxt);
	MemoryContextDelete(cxt);
	pgo_leave(&notices, &n_notices);
	pgo_free_messages(notices, n_notices);
	return accepted;
}

/* The clock Rust's std::time::Instant reads on Linux. */
static int64_t
pgo_now_ns(void)
{
	struct timespec ts;

	if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0)
		pgo_fatal("pgo_bench", "clock_gettime(CLOCK_MONOTONIC) failed");
	return (int64_t) ts.tv_sec * 1000000000 + ts.tv_nsec;
}

/* raw_parser's scanner setup and teardown (parser.c L41-L86) around a loop
 * that fetches every token, where raw_parser runs the grammar. */
static uint64_t
pgo_bench_lex(const char *sql, bool filtered)
{
	base_yy_extra_type yyextra;
	core_yyscan_t yyscanner;
	YYSTYPE		lval;
	YYLTYPE		lloc;
	int			code;
	uint64_t	sum = 0;

	yyscanner = scanner_init(sql, &yyextra.core_yy_extra,
							 &ScanKeywords, ScanKeywordTokens);
	yyextra.have_lookahead = false;
	parser_init(&yyextra);
	if (filtered)
	{
		while ((code = base_yylex(&lval, &lloc, yyscanner)) != 0)
			sum += ((uint64_t) code << 32) + (uint32_t) lloc;
	}
	else
	{
		while ((code = core_yylex(&lval.core_yystype, &lloc, yyscanner)) != 0)
			sum += ((uint64_t) code << 32) + (uint32_t) lloc;
	}
	scanner_finish(yyscanner);
	return sum;
}

/* pgo_recognize_one with yyextra on the stack, as raw_parser has it
 * (parser.c L41-L86): 1 if the automaton accepts. */
static uint64_t
pgo_bench_recognize(const char *sql)
{
	base_yy_extra_type yyextra;
	core_yyscan_t yyscanner;
	int			result;

	yyscanner = scanner_init(sql, &yyextra.core_yy_extra,
							 &ScanKeywords, ScanKeywordTokens);
	yyextra.have_lookahead = false;
	parser_init(&yyextra);
	result = pgo_noact_yyparse(yyscanner);
	scanner_finish(yyscanner);
	return result == 0;
}

/*
 * The statements of a batch (pgo_bench's texts, len and n), found before
 * anything is timed, with their settings checked. The caller frees the
 * array.
 */
static const char **
pgo_batch(const char *who, const char *texts, size_t len, size_t n,
		  const PgoGucs *gucs)
{
	const char **stmts;
	const char *p = texts;

	stmts = pgo_malloc(n * sizeof(char *));
	for (size_t k = 0; k < n; k++)
	{
		const char *nul = memchr(p, '\0', texts + len - p);

		if (nul == NULL)
			pgo_fatal(who, "texts holds fewer than n statements");
		pgo_check_gucs(who, &gucs[k]);
		stmts[k] = p;
		p = nul + 1;
	}
	if (p != texts + len)
		pgo_fatal(who, "texts holds more than n statements");
	return stmts;
}

void
pgo_bench(int target, const char *texts, size_t len, size_t n,
		  const PgoGucs *gucs, PgoBenchResult *out)
{
	const char **stmts;
	MemoryContext cxt;
	MemoryContext oldcxt;
	volatile size_t i = 0;

	memset(out, 0, sizeof(*out));
	pgo_check_thread("pgo_bench");
	if (target < PGO_BENCH_RAW_PARSER || target > PGO_BENCH_RECOGNIZE)
		pgo_fatal("pgo_bench", "unknown target");
	stmts = pgo_batch("pgo_bench", texts, len, n, gucs);

	/* MessageContext's settings (postgres.c L4359-L4361) */
	cxt = AllocSetContextCreate(TopMemoryContext, "pgo_bench", ALLOCSET_DEFAULT_SIZES);
	oldcxt = MemoryContextSwitchTo(cxt);
	PG_TRY();
	{
		uint64_t	sum = 0;
		int64_t		start = pgo_now_ns();

		for (i = 0; i < n; i++)
		{
			pgo_set_gucs(&gucs[i]);
			switch (target)
			{
				case PGO_BENCH_RAW_PARSER:
					sum += list_length(raw_parser(stmts[i], RAW_PARSE_DEFAULT));
					break;
				case PGO_BENCH_RAW_PARSER_NEW_CONTEXT:
					{
						/* a child, so that an ERROR's cleanup deletes it */
						MemoryContext stmt_cxt = AllocSetContextCreate(cxt, "pgo_bench statement",
																	   ALLOCSET_DEFAULT_SIZES);

						MemoryContextSwitchTo(stmt_cxt);
						sum += list_length(raw_parser(stmts[i], RAW_PARSE_DEFAULT));
						MemoryContextSwitchTo(cxt);
						MemoryContextDelete(stmt_cxt);
					}
					break;
				case PGO_BENCH_CORE_YYLEX:
					sum += pgo_bench_lex(stmts[i], false);
					break;
				case PGO_BENCH_BASE_YYLEX:
					sum += pgo_bench_lex(stmts[i], true);
					break;
				case PGO_BENCH_RECOGNIZE:
					sum += pgo_bench_recognize(stmts[i]);
					break;
			}
			MemoryContextReset(cxt);
		}
		out->elapsed_ns = pgo_now_ns() - start;
		out->checksum = sum;
	}
	PG_CATCH();
	{
		out->failed = 1;
		out->failed_at = i;
		pgo_catch(cxt, &out->error);
	}
	PG_END_TRY();
	MemoryContextSwitchTo(oldcxt);
	MemoryContextDelete(cxt);
	free(stmts);
}

/*
 * pgo_bench_memory's count of the calls that reach the statement
 * context's alloc method. The oracle runs on one thread
 * (pgo_check_thread), so plain statics do.
 */
static void *(*pgo_counted_alloc) (MemoryContext context, Size size, int flags);
static MemoryContextMethods pgo_counting_methods;
static uint64_t pgo_alloc_calls;
static uint64_t pgo_alloc_bytes;

static void *
pgo_counting_alloc(MemoryContext context, Size size, int flags)
{
	pgo_alloc_calls++;
	pgo_alloc_bytes += size;
	return pgo_counted_alloc(context, size, flags);
}

void
pgo_bench_memory(const char *texts, size_t len, size_t n,
				 const PgoGucs *gucs, PgoStmtMemory *stmt_out,
				 PgoBenchResult *out)
{
	const char **stmts;
	MemoryContext cxt;
	MemoryContext oldcxt;
	const MemoryContextMethods *methods;
	MemoryContextCounters empty;
	volatile size_t i = 0;

	memset(out, 0, sizeof(*out));
	memset(stmt_out, 0, n * sizeof(*stmt_out));
	pgo_check_thread("pgo_bench_memory");
	stmts = pgo_batch("pgo_bench_memory", texts, len, n, gucs);

	/*
	 * pgo_bench's context, whose alloc method counts before it allocates.
	 * palloc, palloc0, palloc_extended, MemoryContextAlloc and the like
	 * call it through the context (mcxt.c, palloc); repalloc and pfree
	 * find AllocSet through the chunk's header instead (MCXT_METHOD), so
	 * they are not counted.
	 */
	cxt = AllocSetContextCreate(TopMemoryContext, "pgo_bench_memory", ALLOCSET_DEFAULT_SIZES);
	MemoryContextMemConsumed(cxt, &empty);
	methods = cxt->methods;
	pgo_counting_methods = *methods;
	pgo_counted_alloc = methods->alloc;
	pgo_counting_methods.alloc = pgo_counting_alloc;
	cxt->methods = &pgo_counting_methods;
	oldcxt = MemoryContextSwitchTo(cxt);
	PG_TRY();
	{
		uint64_t	sum = 0;

		for (i = 0; i < n; i++)
		{
			MemoryContextCounters used;

			pgo_set_gucs(&gucs[i]);
			pgo_alloc_calls = 0;
			pgo_alloc_bytes = 0;
			sum += list_length(raw_parser(stmts[i], RAW_PARSE_DEFAULT));
			MemoryContextMemConsumed(cxt, &used);
			stmt_out[i].palloc_calls = pgo_alloc_calls;
			stmt_out[i].palloc_bytes = pgo_alloc_bytes;
			stmt_out[i].blocks = used.nblocks - empty.nblocks;
			stmt_out[i].block_bytes = used.totalspace - empty.totalspace;
			MemoryContextReset(cxt);
		}
		out->checksum = sum;
	}
	PG_CATCH();
	{
		out->failed = 1;
		out->failed_at = i;
		pgo_catch(cxt, &out->error);
	}
	PG_END_TRY();
	MemoryContextSwitchTo(oldcxt);
	cxt->methods = methods;
	MemoryContextDelete(cxt);
	free(stmts);
}

void
pgo_time_parse(const char *sql, int mode, const PgoGucs *gucs,
			   PgoTimeResult *out)
{
	MemoryContext cxt;
	MemoryContext oldcxt;
	int64_t		start;
	volatile int accepted = 0;

	memset(out, 0, sizeof(*out));
	pgo_check_thread("pgo_time_parse");
	pgo_check_gucs("pgo_time_parse", gucs);
	if (mode < RAW_PARSE_DEFAULT || mode > RAW_PARSE_PLPGSQL_ASSIGN3)
		pgo_fatal("pgo_time_parse", "mode is not a RawParseMode");
	pgo_set_gucs(gucs);

	/* pgo_bench's context: MessageContext's settings (postgres.c L4359-L4361) */
	cxt = AllocSetContextCreate(TopMemoryContext, "pgo_time_parse", ALLOCSET_DEFAULT_SIZES);
	oldcxt = MemoryContextSwitchTo(cxt);
	start = pgo_now_ns();
	PG_TRY();
	{
		(void) raw_parser(sql, (RawParseMode) mode);
		accepted = 1;
	}
	PG_CATCH();
	{
		/* elog.c leaves us in ErrorContext, which this empties */
		MemoryContextSwitchTo(cxt);
		FlushErrorState();
	}
	PG_END_TRY();
	MemoryContextReset(cxt);
	out->elapsed_ns = pgo_now_ns() - start;
	out->accepted = accepted;
	MemoryContextSwitchTo(oldcxt);
	MemoryContextDelete(cxt);
}

void
pgo_memory_parse(const char *sql, int mode, const PgoGucs *gucs,
				 PgoMemoryResult *out)
{
	MemoryContext cxt;
	MemoryContext oldcxt;
	const MemoryContextMethods *methods;
	MemoryContextCounters empty;
	MemoryContextCounters used;
	volatile int accepted = 0;

	memset(out, 0, sizeof(*out));
	pgo_check_thread("pgo_memory_parse");
	pgo_check_gucs("pgo_memory_parse", gucs);
	if (mode < RAW_PARSE_DEFAULT || mode > RAW_PARSE_PLPGSQL_ASSIGN3)
		pgo_fatal("pgo_memory_parse", "mode is not a RawParseMode");
	pgo_set_gucs(gucs);

	/* pgo_bench_memory's counting context */
	cxt = AllocSetContextCreate(TopMemoryContext, "pgo_memory_parse", ALLOCSET_DEFAULT_SIZES);
	MemoryContextMemConsumed(cxt, &empty);
	methods = cxt->methods;
	pgo_counting_methods = *methods;
	pgo_counted_alloc = methods->alloc;
	pgo_counting_methods.alloc = pgo_counting_alloc;
	cxt->methods = &pgo_counting_methods;
	oldcxt = MemoryContextSwitchTo(cxt);
	pgo_alloc_calls = 0;
	pgo_alloc_bytes = 0;
	PG_TRY();
	{
		(void) raw_parser(sql, (RawParseMode) mode);
		accepted = 1;
	}
	PG_CATCH();
	{
		/* elog.c leaves us in ErrorContext, which this empties */
		MemoryContextSwitchTo(cxt);
		FlushErrorState();
	}
	PG_END_TRY();
	MemoryContextMemConsumed(cxt, &used);
	out->memory.palloc_calls = pgo_alloc_calls;
	out->memory.palloc_bytes = pgo_alloc_bytes;
	out->memory.blocks = used.nblocks - empty.nblocks;
	out->memory.block_bytes = used.totalspace - empty.totalspace;
	out->accepted = accepted;
	MemoryContextSwitchTo(oldcxt);
	cxt->methods = methods;
	MemoryContextDelete(cxt);
}

const char *
pgo_pin(void)
{
	return PGO_PIN;
}

int
pgo_max_stack_depth(void)
{
	return max_stack_depth;
}
