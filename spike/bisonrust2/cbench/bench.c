/* C baseline: libpg_query's PG18 raw_parser / core_yylex / base_yylex on the covered set.
 * usage: bench covered.bin rounds */
#include <stdio.h>
#include <string.h>
#include <time.h>
#include "pg_query.h"
#include "pg_query_internal.h"
#include "parser/parser.h"
#include "parser/scanner.h"
#include "gramparse.h"
#undef printf
#undef fprintf
#include <stdlib.h>
static int N; static char **S; static long BYTES;
static double now(void){ struct timespec t; clock_gettime(CLOCK_MONOTONIC,&t); return t.tv_sec*1e3+t.tv_nsec/1e6; }
static int cmp(const void*a,const void*b){ double x=*(double*)a,y=*(double*)b; return x<y?-1:x>y; }
static MemoryContext C2;
static volatile long sink;
static long do_parse(void){ long c=0; for(int i=0;i<N;i++){ MemoryContext o=MemoryContextSwitchTo(C2); List *l=raw_parser(S[i],RAW_PARSE_DEFAULT); c+=(long)list_length(l); MemoryContextSwitchTo(o); MemoryContextReset(C2);} return c; }
static long do_core(void){ long c=0; for(int i=0;i<N;i++){ MemoryContext o=MemoryContextSwitchTo(C2);
    core_yy_extra_type ex; core_YYSTYPE lv; YYLTYPE ll;
    core_yyscan_t sc=scanner_init(S[i],&ex,&ScanKeywords,ScanKeywordTokens);
    int t; while((t=core_yylex(&lv,&ll,sc))!=0) c+=t^ll; scanner_finish(sc);
    MemoryContextSwitchTo(o); MemoryContextReset(C2);} return c; }
static long do_base(void){ long c=0; for(int i=0;i<N;i++){ MemoryContext o=MemoryContextSwitchTo(C2);
    base_yy_extra_type ex; YYSTYPE lv; YYLTYPE ll;
    core_yyscan_t sc=scanner_init(S[i],&ex.core_yy_extra,&ScanKeywords,ScanKeywordTokens);
    ex.have_lookahead=false;
    int t; while((t=base_yylex(&lv,&ll,sc))!=0) c+=t^ll; scanner_finish(sc);
    MemoryContextSwitchTo(o); MemoryContextReset(C2);} return c; }
static void run(const char*name,long(*f)(void),int R){
  f(); double *ts=malloc(sizeof(double)*R);
  for(int r=0;r<R;r++){ double t=now(); sink+=f(); ts[r]=now()-t; }
  qsort(ts,R,sizeof(double),cmp); double m=ts[R/2];
  printf("%-14s median %8.3f ms  min %8.3f  max %8.3f  %8.1f MB/s  %7.1f ns/stmt\n",name,m,ts[0],ts[R-1],BYTES/1e6/(m/1e3),m*1e6/N);
}
int main(int argc,char**argv){
  FILE*f=fopen(argv[1],"rb"); if(fread(&N,4,1,f)!=1) return 1; S=malloc(sizeof(char*)*N);
  for(int i=0;i<N;i++){ unsigned char fl; int L; if(fread(&fl,1,1,f)!=1||fread(&L,4,1,f)!=1) return 1; S[i]=malloc(L+1); if(fread(S[i],1,L,f)!=(size_t)L) return 1; S[i][L]=0; BYTES+=L; }
  int R=argc>2?atoi(argv[2]):15;
  MemoryContext ctx=pg_query_enter_memory_context();
  C2=AllocSetContextCreate(CurrentMemoryContext,"bench",ALLOCSET_DEFAULT_SIZES);
  printf("stmts=%d bytes=%ld rounds=%d\n",N,BYTES,R);
  const char *which = argc>3?argv[3]:"all";
  if(!strcmp(which,"all")||!strcmp(which,"lex")){ run("core_yylex",do_core,R); run("base_yylex",do_base,R); }
  if(!strcmp(which,"all")||!strcmp(which,"parse")) run("raw_parser",do_parse,R);
  pg_query_exit_memory_context(ctx); return 0;
}
