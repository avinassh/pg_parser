/*
 * Everything the linked backend files reference but the oracle does not
 * link (decision D27).
 *
 * The oracle links PostgreSQL's own elog.c, mbutils.c, stack_depth.c,
 * mcxt.c and the parser and node files (build.rs, BACKEND_OBJECTS), so the
 * code that builds errors, soft errors, notices and stack-depth errors is
 * the server's. Those files also reference the rest of the backend: the
 * client protocol, the server log, the catalog, fmgr, transactions. This
 * file stands in for those references, and only for them:
 *
 *  - Globals get the value a server backend has, except where noted.
 *  - Functions abort if called. Each is unreachable from a raw parse, for
 *    the reason given with it; a call means that reasoning is wrong, and
 *    the oracle stops instead of answering differently from PostgreSQL.
 *
 * Two functions gram.y's actions do reach, NameListToString (namespace.c)
 * and defGetInt32 (define.c), live in files that cannot be linked; build.rs
 * copies them verbatim from the pinned source instead (pgo_extracted.c).
 *
 * After a pin bump, build.rs's link check lists any reference that is new;
 * decide for each whether to link the real file or add it here, with the
 * reason it is unreachable.
 */
#include "postgres.h"

#include "access/detoast.h"
#include "access/xact.h"
#include "catalog/namespace.h"
#include "fmgr.h"
#include "libpq/libpq.h"
#include "libpq/pqformat.h"
#include "miscadmin.h"
#include "nodes/extensible.h"
#include "pgstat.h"
#include "pgtime.h"
#include "postmaster/bgworker.h"
#include "postmaster/postmaster.h"
#include "postmaster/syslogger.h"
#include "storage/ipc.h"
#include "storage/proc.h"
#include "tcop/tcopprot.h"
#include "utils/backend_status.h"
#include "utils/builtins.h"
#include "utils/elog.h"
#include "utils/fmgrprotos.h"
#include "utils/guc.h"
#include "utils/lsyscache.h"
#include "utils/ps_status.h"
#include "utils/varlena.h"

pg_noreturn static void
pgo_unreachable(const char *fn)
{
	fprintf(stderr,
			"pg-oracle: PostgreSQL called %s, which the oracle does not link; "
			"see crates/pg-oracle/csrc/backend_stubs.c\n", fn);
	fflush(stderr);
	abort();
}

#define UNREACHABLE() pgo_unreachable(__func__)


/*
 * elog.c's configuration.
 *
 * A backend sends messages to its client (whereToSendOutput = DestRemote)
 * and to the server log (log_min_messages = WARNING). The oracle has neither:
 * messages go nowhere, and oracle.c's emit_log_hook captures them instead.
 * The hook only runs for messages bound for the server log, so the oracle
 * lowers log_min_messages to INFO. errstart then builds exactly the messages
 * a backend builds with default settings (INFO, NOTICE, WARNING, LOG and
 * up), except WARNING_CLIENT_ONLY, which none of the linked files raise.
 */
CommandDest whereToSendOutput = DestNone;	/* tcop/postgres.c */
#if PG_VERSION_NUM >= 190000
/* PostgreSQL 19 keeps one level per process type (guc_tables.c). */
int			log_min_messages[] = {
#define PG_PROCTYPE(bktype, bkcategory, description, main_func, shmem_attach) \
	[bktype] = INFO,
#include "postmaster/proctypelist.h"
#undef PG_PROCTYPE
};
#else
int			log_min_messages = INFO;	/* guc_tables.c; a server's is WARNING */
#endif
int			client_min_messages = NOTICE;	/* guc_tables.c */
int			log_min_error_statement = ERROR;	/* guc_tables.c */
bool		ClientAuthInProgress = false;	/* postmaster.c */

/* Read only when writing the server log, which the hook turns off. */
const char *debug_query_string = NULL;	/* tcop/postgres.c */
char	   *application_name = NULL;	/* guc_tables.c */
pg_tz	   *log_timezone = NULL;	/* timezone/pgtz.c */
BackendType MyBackendType = B_BACKEND;	/* miscinit.c; set by backend startup */
PGPROC	   *MyProc = NULL;		/* proc.c; a backend's is set by InitProcess */
BackgroundWorker *MyBgworkerEntry = NULL;	/* postmaster.c */
bool		redirection_done = false;	/* postmaster.c */

/*
 * guc_tables.c; a server's is "", which matches no function, so errfinish
 * never collects a backtrace either way.
 */
char	   *backtrace_functions = NULL;

/* Set only while a GUC check hook runs; the oracle runs none. */
char	   *GUC_check_errdetail_string = NULL;	/* guc.c */
char	   *GUC_check_errhint_string = NULL;	/* guc.c */

/* Read when an error is FATAL, which ends the process (proc_exit below). */
SessionEndType pgStatSessionEndCause = DISCONNECT_NORMAL;	/* pgstat_database.c */
bool		proc_exit_inprogress = false;	/* ipc.c */


/* Sending to the client: only with whereToSendOutput = DestRemote. */
void
pq_beginmessage(StringInfo buf, char msgtype)
{
	UNREACHABLE();
}

void
pq_sendstring(StringInfo buf, const char *str)
{
	UNREACHABLE();
}

void
pq_send_ascii_string(StringInfo buf, const char *str)
{
	UNREACHABLE();
}

void
pq_endmessage(StringInfo buf)
{
	UNREACHABLE();
}

int
pq_putmessage_v2(char msgtype, const char *s, size_t len)
{
	UNREACHABLE();
}

static void
pgo_comm_reset(void)
{
	UNREACHABLE();
}

static int
pgo_flush(void)
{
	UNREACHABLE();
}

static int
pgo_flush_if_writable(void)
{
	UNREACHABLE();
}

static bool
pgo_is_send_pending(void)
{
	UNREACHABLE();
}

static int
pgo_putmessage(char msgtype, const char *s, size_t len)
{
	UNREACHABLE();
}

static void
pgo_putmessage_noblock(char msgtype, const char *s, size_t len)
{
	UNREACHABLE();
}

static const PQcommMethods pgo_comm_methods = {
	.comm_reset = pgo_comm_reset,
	.flush = pgo_flush,
	.flush_if_writable = pgo_flush_if_writable,
	.is_send_pending = pgo_is_send_pending,
	.putmessage = pgo_putmessage,
	.putmessage_noblock = pgo_putmessage_noblock,
};

const PQcommMethods *PqCommMethods = &pgo_comm_methods;


/* Writing the server log: oracle.c's hook clears output_to_server first. */
const char *
GetBackendTypeDesc(BackendType backendType)
{
	UNREACHABLE();
}

TransactionId
GetTopTransactionIdIfAny(void)
{
	UNREACHABLE();
}

const char *
get_ps_display(int *displen)
{
	UNREACHABLE();
}

int64
pgstat_get_my_query_id(void)
{
	UNREACHABLE();
}

struct pg_tm *
pg_localtime(const pg_time_t *timep, const pg_tz *tz)
{
	UNREACHABLE();
}

size_t
pg_strftime(char *s, size_t maxsize, const char *format, const struct pg_tm *t)
{
	UNREACHABLE();
}

void
write_csvlog(ErrorData *edata)
{
	UNREACHABLE();
}

void
write_jsonlog(ErrorData *edata)
{
	UNREACHABLE();
}

void
write_syslogger_file(const char *buffer, int count, int destination)
{
	UNREACHABLE();
}


/* elog.c's GUC check hooks (log_destination, backtrace_functions); no GUC is
 * ever set. */
bool
SplitIdentifierString(char *rawstring, char separator, List **namelist)
{
	UNREACHABLE();
}

void *
guc_malloc(int elevel, size_t size)
{
	UNREACHABLE();
}


/*
 * CHECK_FOR_INTERRUPTS (errfinish) calls this only when InterruptPending is
 * set, and only signal handlers set it; the oracle installs none.
 */
void
ProcessInterrupts(void)
{
	UNREACHABLE();
}

/*
 * errfinish calls this for FATAL, after EmitErrorReport, whose hook prints
 * the message (oracle.c). A raw parse raises nothing above ERROR, and every
 * oracle call runs under PG_TRY, so errstart never promotes an ERROR.
 */
void
proc_exit(int code)
{
	UNREACHABLE();
}


/*
 * mbutils.c: encoding conversion and its SQL-callable functions. The
 * database encoding is UTF-8 (pgo_init), so pg_unicode_to_server never needs
 * a conversion function, and nothing converts to or from a client encoding.
 */
Oid
FindDefaultConversionProc(int32 for_encoding, int32 to_encoding)
{
	UNREACHABLE();
}

bool
IsTransactionState(void)
{
	UNREACHABLE();
}

void
fmgr_info_cxt(Oid functionId, FmgrInfo *finfo, MemoryContext mcxt)
{
	UNREACHABLE();
}

Datum
FunctionCall6Coll(FmgrInfo *flinfo, Oid collation, Datum arg1, Datum arg2,
				  Datum arg3, Datum arg4, Datum arg5, Datum arg6)
{
	UNREACHABLE();
}

Datum
OidFunctionCall6Coll(Oid functionId, Oid collation, Datum arg1, Datum arg2,
					 Datum arg3, Datum arg4, Datum arg5, Datum arg6)
{
	UNREACHABLE();
}

Datum
DirectFunctionCall1Coll(PGFunction func, Oid collation, Datum arg1)
{
	UNREACHABLE();
}

Datum
DirectFunctionCall3Coll(PGFunction func, Oid collation, Datum arg1,
						Datum arg2, Datum arg3)
{
	UNREACHABLE();
}

Datum
namein(PG_FUNCTION_ARGS)
{
	UNREACHABLE();
}

/* mbutils.c's SQL-callable functions and datum.c's datum_image_* compare
 * and hash stored values; a raw parse tree holds no toasted datum. */
struct varlena *
pg_detoast_datum(struct varlena *datum)
{
	UNREACHABLE();
}

struct varlena *
pg_detoast_datum_packed(struct varlena *datum)
{
	UNREACHABLE();
}

Size
toast_raw_datum_size(Datum value)
{
	UNREACHABLE();
}


/*
 * makefuncs.c and nodeFuncs.c functions for analyzed trees: makeNullConst,
 * makeWholeRowVar, exprType, set_opfuncid, check_functions_in_node. The
 * parser calls only exprLocation from nodeFuncs.c (gram.y) and none of
 * these makefuncs.c functions.
 */
void
get_typlenbyval(Oid typid, int16 *typlen, bool *typbyval)
{
	UNREACHABLE();
}

char *
get_rel_name(Oid relid)
{
	UNREACHABLE();
}

Oid
get_rel_type_id(Oid relid)
{
	UNREACHABLE();
}

bool
type_is_rowtype(Oid typid)
{
	UNREACHABLE();
}

RegProcedure
get_opcode(Oid opno)
{
	UNREACHABLE();
}

Oid
get_promoted_array_type(Oid typid)
{
	UNREACHABLE();
}

void
getTypeInputInfo(Oid type, Oid *typInput, Oid *typIOParam)
{
	UNREACHABLE();
}

void
getTypeOutputInfo(Oid type, Oid *typOutput, bool *typIsVarlena)
{
	UNREACHABLE();
}

char *
format_type_be(Oid type_oid)
{
	UNREACHABLE();
}

/* copyfuncs.c, equalfuncs.c and outfuncs.c for T_ExtensibleNode, which
 * gram.y never creates. */
const ExtensibleNodeMethods *
GetExtensibleNodeMethods(const char *extnodename, bool missing_ok)
{
	UNREACHABLE();
}

#if PG_VERSION_NUM >= 190000

/*
 * PostgreSQL 19's elog.c. syslogger_setup_done is read only when writing the
 * server log, which the hook turns off. The rest serve log_min_messages'
 * GUC hooks (check_log_min_messages, assign_log_min_messages), which only
 * the GUC machinery calls; the oracle sets no GUC through it.
 */
bool		syslogger_setup_done = false;	/* syslogger.c */

const struct config_enum_entry server_message_level_options[] = {	/* guc_tables.c */
	{NULL, 0, false}
};

char *
guc_strdup(int elevel, const char *src)
{
	UNREACHABLE();
}

void
guc_free(void *ptr)
{
	UNREACHABLE();
}

bool
SplitGUCList(char *rawstring, char separator, List **namelist)
{
	UNREACHABLE();
}

/*
 * PostgreSQL 19's tableam.h defines table_beginscan_common as a static
 * function, not an inline one, so a build without optimization, such as
 * scripts/coverage-pg.sh's at -O0, keeps it in every file that includes
 * the header, and it reads these two. No parse starts a table scan; the
 * values are a backend's when no logical decoding runs.
 */
TransactionId CheckXidAlive = InvalidTransactionId;	/* xact.c */
bool		bsysscan = false;	/* xact.c */

#endif							/* PG_VERSION_NUM >= 190000 */
