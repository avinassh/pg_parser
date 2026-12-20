/* Split regression SQL into statements, classify with the real raw_parser,
 * dump base_yylex token streams and pg_query JSON for SELECT-family stmts. */
#include <stdio.h>
#include <string.h>
#include "pg_query.h"
#include "pg_query_internal.h"
#include "parser/parser.h"
#include "parser/scanner.h"
#include "gramparse.h"
#include "nodes/parsenodes.h"
#undef printf
#undef fprintf
#include <stdlib.h>

static int vcode(int t){ return t >= 277 ? t - 2 : t; }  /* lpq adds SQL_COMMENT,C_COMMENT at 275,276 */
static void pstr(FILE *o, const char *s){
  for(const unsigned char *p=(const unsigned char*)s; *p; p++){
    if(*p=='\\') fputs("\\\\",o); else if(*p<32||*p==127) fprintf(o,"\\x%02x",*p); else fputc(*p,o);
  }
}
static void dump_tokens(FILE *o, const char *s){
  base_yy_extra_type yyextra; YYSTYPE lval; YYLTYPE lloc;
  MemoryContext c2 = AllocSetContextCreate(CurrentMemoryContext,"t",ALLOCSET_DEFAULT_SIZES);
  MemoryContext old = MemoryContextSwitchTo(c2);
  PG_TRY(); {
    core_yyscan_t sc = scanner_init(s,&yyextra.core_yy_extra,&ScanKeywords,ScanKeywordTokens);
    yyextra.have_lookahead=false;
    int t;
    while((t=base_yylex(&lval,&lloc,sc))!=0){
      fprintf(o,"%d %d ",vcode(t),lloc);
      if(t==IDENT||t==SCONST||t==FCONST||t==BCONST||t==XCONST||t==Op||t==UIDENT||t==USCONST) pstr(o,lval.str);
      else if(t==ICONST||t==PARAM) fprintf(o,"%d",lval.ival);
      else if(t>=277) pstr(o,lval.keyword);
      fputc('\n',o);
    }
    fprintf(o,"E %d\n",lloc);
  } PG_CATCH(); {
    MemoryContextSwitchTo(c2);
    ErrorData *e = CopyErrorData(); FlushErrorState();
    fprintf(o,"X %d ",e->cursorpos); pstr(o,e->message); fputc('\n',o);
  } PG_END_TRY();
  MemoryContextSwitchTo(old); MemoryContextDelete(c2);
}
/* returns 0 = error, 1 = ok non-select, 3 = ok select-family */
static int classify(const char *s){
  volatile int r=0;
  MemoryContext c2 = AllocSetContextCreate(CurrentMemoryContext,"t",ALLOCSET_DEFAULT_SIZES);
  MemoryContext old = MemoryContextSwitchTo(c2);
  PG_TRY(); {
    List *l = raw_parser(s, RAW_PARSE_DEFAULT);
    r = 1;
    if(list_length(l)==1 && IsA(((RawStmt*)linitial(l))->stmt, SelectStmt)) r=3;
  } PG_CATCH(); { FlushErrorState(); } PG_END_TRY();
  MemoryContextSwitchTo(old); MemoryContextDelete(c2);
  return r;
}
static char *readf(const char *fn, long *len){
  FILE*f=fopen(fn,"rb"); fseek(f,0,SEEK_END); long l=ftell(f); fseek(f,0,SEEK_SET);
  char*b=malloc(l+1); if(fread(b,1,l,f)!=(size_t)l) exit(1); b[l]=0; fclose(f); *len=l; return b;
}

static void dump_file(const char *in, const char *out){
  FILE *f=fopen(in,"rb"); int n; if(fread(&n,4,1,f)!=1) exit(1);
  FILE *o=fopen(out,"w");
  for(int i=0;i<n;i++){ unsigned char fl; int L; if(fread(&fl,1,1,f)!=1||fread(&L,4,1,f)!=1) exit(1);
    char *s=malloc(L+1); if(fread(s,1,L,f)!=(size_t)L) exit(1); s[L]=0;
    fprintf(o,"S %d\n",i); dump_tokens(o,s); free(s); }
  fclose(o); fclose(f);
}
int main(int argc,char**argv){
  if(argc==4 && !strcmp(argv[1],"-dump")){ MemoryContext ctx=pg_query_enter_memory_context(); dump_file(argv[2],argv[3]); return 0; }
  /* argv[1]=stmts.bin argv[2]=ctoks.txt argv[3]=sel.json, rest = sql files */
  FILE *ob=fopen(argv[1],"wb"), *ot=fopen(argv[2],"w"), *oj=fopen(argv[3],"w");
  MemoryContext ctx = pg_query_enter_memory_context();
  int n=0, nfall=0, nok=0, nsel=0;
  long pos0 = 0; fwrite(&n,4,1,ob);
  for(int i=4;i<argc;i++){
    long len; char *buf=readf(argv[i],&len);
    PgQuerySplitResult sr = pg_query_split_with_scanner(buf);
    int ns; int *offs, *lens;
    if(sr.error){
      /* fallback: split on ";\n" textually */
      nfall++;
      offs=malloc(sizeof(int)*(len+1)); lens=malloc(sizeof(int)*(len+1)); ns=0; int st=0;
      for(long p=0;p<len;p++) if(buf[p]==';' && (p+1==len||buf[p+1]=='\n')){ offs[ns]=st; lens[ns]=p-st; ns++; st=p+1; }
      if(st<len){ offs[ns]=st; lens[ns]=len-st; ns++; }
    } else {
      ns=sr.n_stmts; offs=malloc(sizeof(int)*ns); lens=malloc(sizeof(int)*ns);
      for(int k=0;k<ns;k++){ offs[k]=sr.stmts[k]->stmt_location; lens[k]=sr.stmts[k]->stmt_len; }
    }
    pg_query_free_split_result(sr);
    for(int k=0;k<ns;k++){
      char *s=malloc(lens[k]+1); memcpy(s,buf+offs[k],lens[k]); s[lens[k]]=0;
      int L=strlen(s); /* embedded NULs: truncate like PG */
      int only_ws=1; for(int q=0;q<L;q++) if(!strchr(" \t\n\r\f\v",s[q])) {only_ws=0;break;}
      if(only_ws){ free(s); continue; }
      unsigned char fl = classify(s);
      if(fl&1) nok++; if(fl==3) nsel++;
      fwrite(&fl,1,1,ob); fwrite(&L,4,1,ob); fwrite(s,1,L,ob);
      fprintf(ot,"S %d\n",n); dump_tokens(ot,s);
      if(fl==3){
        PgQueryParseResult pr = pg_query_parse(s);
        fprintf(oj,"%d\t%s\n", n, pr.error ? "null" : pr.parse_tree);
        pg_query_free_parse_result(pr);
      }
      n++; free(s);
    }
    free(offs); free(lens); free(buf);
  }
  fseek(ob,0,SEEK_SET); fwrite(&n,4,1,ob); fclose(ob); fclose(ot); fclose(oj);
  fprintf(stderr,"files=%d fallback_split=%d stmts=%d parse_ok=%d select_family=%d\n",argc-4,nfall,n,nok,nsel);
  pg_query_exit_memory_context(ctx); return 0;
}
