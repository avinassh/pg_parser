#include <stdio.h>
#include "pg_query.h"
static void pstr(const char *s){ putchar('"'); for(const unsigned char*p=(const unsigned char*)s;*p;p++){ if(*p=='"'||*p=='\\')printf("\\%c",*p); else if(*p=='\n')printf("\\n"); else if(*p<0x20)printf("\\x%02x",*p); else putchar(*p);} putchar('"'); }
int main(int c,char**v){for(int i=1;i<c;i++){PgQueryParseResult r=pg_query_parse(v[i]); printf("INPUT "); pstr(v[i]); printf("\n  "); if(r.error){printf("ERROR "); pstr(r.error->message); printf(" cursor=%d\n", r.error->cursorpos);} else printf("OK\n"); pg_query_free_parse_result(r);} return 0;}
