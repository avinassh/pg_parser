#include <stdio.h>
#include <stdint.h>
#include <time.h>
typedef struct { int n; uint16_t *codes; } Stmt;
static Stmt *cur; static int pos; static int err_kind, err_tok;
#include "noact.c"
int base_yylex(YYSTYPE *lvalp, YYLTYPE *llocp, core_yyscan_t s) {
  (void)lvalp; (void)s;
  if (pos < cur->n) { *llocp = pos; return cur->codes[pos++]; }
  *llocp = -1; pos++; return 0; }
static void base_yyerror(YYLTYPE *llocp, core_yyscan_t s, const char *msg) {
  (void)s; err_kind = strcmp(msg, "syntax error") == 0 ? 1 : 2; err_tok = pos - 1; (void)llocp; }
int main(int argc, char **argv) {
  FILE *f = fopen(argv[1], "rb"); uint32_t n; fread(&n, 4, 1, f);
  Stmt *st = malloc(sizeof(Stmt) * n); long ntok = 0;
  for (uint32_t i = 0; i < n; i++) { uint32_t k; fread(&k, 4, 1, f); st[i].n = k; st[i].codes = malloc(2 * k + 2);
    for (uint32_t j = 0; j < k; j++) { uint16_t c; int32_t l; fread(&c, 2, 1, f); fread(&l, 4, 1, f); st[i].codes[j] = c; } ntok += k; }
  int iters = argc > 2 ? atoi(argv[2]) : 1; FILE *out = argc > 3 ? fopen(argv[3], "w") : NULL;
  struct timespec t0, t1; clock_gettime(CLOCK_MONOTONIC, &t0); long acc = 0;
  for (int it = 0; it < iters; it++) for (uint32_t i = 0; i < n; i++) {
    cur = &st[i]; pos = 0; err_kind = 0; err_tok = -1;
    int r = base_yyparse(NULL);
    if (it == 0) { if (r == 0) acc++; if (out) fprintf(out, "%u %d %d %d\n", i, r == 0 ? 0 : err_kind, r == 0 || err_kind == 2 ? -1 : err_tok, pos); } }
  clock_gettime(CLOCK_MONOTONIC, &t1); double ms = ((t1.tv_sec - t0.tv_sec) * 1e3 + (t1.tv_nsec - t0.tv_nsec) / 1e6) / iters;
  fprintf(stderr, "C yacc.c: stmts=%u accepted=%ld tokens=%ld time/iter=%.3f ms (%.1f Mtok/s)\n", n, acc, ntok, ms, ntok / ms / 1e3);
  return 0; }
