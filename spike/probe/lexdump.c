/* Probe: print the base_yylex (or core_yylex with -c) token stream of each
 * argument in the canonical dump format used by turso-pg-parser:
 *   NAME@start..end [i=N | s="..." | k="..."]   ...   EOF@n..n
 *   ERROR <sqlstate> "<message>" cursor=<n>
 * end = lloc + strlen(scanbuf + lloc), read right after the call returns
 * (the position of flex's temporary NUL, as parser.c itself uses it). */
#include <stdio.h>
#include <string.h>
#include "pg_query.h"
#include "pg_query_internal.h"
#include "parser/parser.h"
#include "parser/scanner.h"
#include "gramparse.h"
#include "toknames.h"
#undef printf
#undef fprintf
extern const uint16 ScanKeywordTokens[];
static const char *sqlstate(int code){ static char b[6]; for(int i=0;i<5;i++){ b[i]=(char)((code&0x3F)+'0'); code>>=6; } b[5]=0; return b; }
static int is_kw_token(int t){
  if (t==NOT_LA||t==NULLS_LA||t==WITH_LA||t==WITHOUT_LA||t==FORMAT_LA) return 1;
  for (int i=0;i<ScanKeywords.num_keywords;i++) if (ScanKeywordTokens[i]==t) return 1;
  return 0;
}
static void pstr(const char *s){
  putchar('"');
  for (const unsigned char *p=(const unsigned char*)s; *p; p++){
    if (*p=='"'||*p=='\\') printf("\\%c",*p);
    else if (*p=='\n') printf("\\n");
    else if (*p=='\t') printf("\\t");
    else if (*p<0x20||*p==0x7f) printf("\\x%02x",*p);
    else putchar(*p);
  }
  putchar('"');
}
static void run(const char *s, int core){
  base_yy_extra_type yyextra; YYSTYPE lval; YYLTYPE lloc;
  printf("INPUT "); pstr(s); printf("\n ");
  MemoryContext c2 = AllocSetContextCreate(CurrentMemoryContext,"t",ALLOCSET_DEFAULT_SIZES);
  MemoryContext old = MemoryContextSwitchTo(c2);
  PG_TRY(); {
    core_yyscan_t sc = scanner_init(s,&yyextra.core_yy_extra,&ScanKeywords,ScanKeywordTokens);
    yyextra.have_lookahead=false;
    for(;;){
      int t = core ? core_yylex(&lval.core_yystype,&lloc,sc) : base_yylex(&lval,&lloc,sc);
      int end = lloc + (int)strlen(yyextra.core_yy_extra.scanbuf + lloc);
      if (t==0){ printf(" EOF@%d..%d\n",lloc,end); break; }
      if (t<256 && t>0x20 && t<0x7f) printf(" '%c'@%d..%d",t,lloc,end);
      else if (t<256) printf(" '\\x%02x'@%d..%d",t,lloc,end);
      else printf(" %s@%d..%d", t<=TOKNAME_MAX&&TOKNAME[t]?TOKNAME[t]:"?", lloc, end);
      if (t==IDENT||t==UIDENT||t==SCONST||t==USCONST||t==FCONST||t==BCONST||t==XCONST||t==Op){ printf(" s="); pstr(lval.core_yystype.str); }
      else if (t==ICONST||t==PARAM) printf(" i=%d",lval.core_yystype.ival);
      else if (t>=256 && is_kw_token(t)) { printf(" k="); pstr(lval.core_yystype.keyword); }
    }
  } PG_CATCH(); {
    ErrorData *e = CopyErrorData(); FlushErrorState();
    printf(" ERROR %s ", sqlstate(e->sqlerrcode)); pstr(e->message); printf(" cursor=%d", e->cursorpos);
    if (e->detail){ printf(" detail="); pstr(e->detail);} if (e->hint){ printf(" hint="); pstr(e->hint);} printf("\n");
  } PG_END_TRY();
  MemoryContextSwitchTo(old); MemoryContextDelete(c2);
}
static void runparse(const char *s){
  printf("INPUT "); pstr(s); printf("\n ");
  MemoryContext c2 = AllocSetContextCreate(CurrentMemoryContext,"t",ALLOCSET_DEFAULT_SIZES);
  MemoryContext old = MemoryContextSwitchTo(c2);
  PG_TRY(); {
    List *tree = raw_parser(s, RAW_PARSE_DEFAULT);
    ListCell *lc; printf(" OK stmts=[");
    int first=1; foreach(lc, tree){ RawStmt *r = lfirst_node(RawStmt, lc); printf("%s%d:%d", first?"":" ", r->stmt_location, r->stmt_len); first=0; }
    printf("]\n");
  } PG_CATCH(); {
    ErrorData *e = CopyErrorData(); FlushErrorState();
    printf(" ERROR %s ", sqlstate(e->sqlerrcode)); pstr(e->message); printf(" cursor=%d", e->cursorpos);
    if (e->detail){ printf(" detail="); pstr(e->detail);} if (e->hint){ printf(" hint="); pstr(e->hint);} printf("\n");
  } PG_END_TRY();
  MemoryContextSwitchTo(old); MemoryContextDelete(c2);
}
int main(int argc,char**argv){
  MemoryContext ctx=pg_query_enter_memory_context(); int core=0;
  for(int i=1;i<argc;i++){ if(!strcmp(argv[i],"-c")){core=1;continue;} if(!strcmp(argv[i],"-b")){core=0;continue;} if(!strcmp(argv[i],"-p")){core=2;continue;} if(core==2){runparse(argv[i]);continue;} run(argv[i],core);} return 0;}
