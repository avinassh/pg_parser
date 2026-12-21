/*
 * What gram.y's removed prologue would have declared, reduced to what the
 * generated parser needs: the %union member types, YYLTYPE and
 * YYLLOC_DEFAULT exactly as gram.y defines them (L72-L83), and the lexer
 * and error callbacks the harness provides. Forced in before the parser
 * with `-include stubs.h`. Ported from spike/bisonrust2/coracle/stubs.h.
 * The struct names are every supported major's: PublicationAllObjSpec
 * is PostgreSQL 19's, and an unused typedef costs PostgreSQL 18 nothing.
 */
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
typedef void *core_yyscan_t;
typedef union core_YYSTYPE { int ival; char *str; const char *keyword; } core_YYSTYPE;
#define YYLTYPE int
#define YYLLOC_DEFAULT(Current, Rhs, N) \
	do { (Current) = (-1); for (int _i = 1; _i <= (N); _i++) { if ((Rhs)[_i] >= 0) { (Current) = (Rhs)[_i]; break; } } } while (0)
typedef int JoinType, DropBehavior, OnCommitAction, ObjectType, FunctionParameterMode, SetQuantifier, MergeMatchKind, ReturningOptionKind;
#define S(x) typedef struct x x;
S(List) S(Node) S(TypeName) S(FunctionParameter) S(ObjectWithArgs) S(DefElem) S(SortBy) S(WindowDef) S(JoinExpr) S(IndexElem) S(StatsElem) S(Alias) S(RangeVar) S(IntoClause) S(WithClause) S(InferClause) S(OnConflictClause) S(A_Indices) S(ResTarget) S(AccessPriv) S(InsertStmt) S(VariableSetStmt) S(PartitionElem) S(PartitionSpec) S(PartitionBoundSpec) S(RoleSpec) S(PublicationObjSpec) S(MergeWhenClause) S(ReturningClause) S(PublicationAllObjSpec)
union YYSTYPE;
int base_yylex(union YYSTYPE *lvalp, YYLTYPE *llocp, core_yyscan_t yyscanner);
static void base_yyerror(YYLTYPE *llocp, core_yyscan_t yyscanner, const char *msg);
static void harness_reduce(int rule, int loc);
