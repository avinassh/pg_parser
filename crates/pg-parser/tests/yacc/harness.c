/*
 * Runs token streams through Bison's C parser for gram.y (no actions) and
 * prints, per stream, one line:
 *
 *   <verdict> <error token> <fetched> <reductions> <hash>
 *
 * verdict: 0 accept, 1 syntax error, 2 memory exhausted;
 * error token: index of the last token fetched when yyerror ran (Bison's
 *   yylloc), -1 on accept;
 * fetched: how many times yyparse called the lexer;
 * reductions, hash: count and FNV-1a 64 of (rule, @$) over all reductions.
 *
 * Input (argv[1]): u32 stream count, then per stream a u32 length and that
 * many u16 token codes, little-endian. After the last code the lexer returns
 * end of input (code 0). A token's location is its index.
 *
 * Build: cc -O1 -w -include stubs.h -I<dir with parser.c> harness.c
 */
#include <stdio.h>

static const uint16_t *cur_codes;
static int cur_len, pos, err_kind, err_tok;
static long nred;
static uint64_t hash;

static void
mix(uint32_t x)
{
	hash = (hash ^ x) * 0x100000001b3ULL;
}

static void
harness_reduce(int rule, int loc)
{
	mix((uint32_t) rule);
	mix((uint32_t) loc);
	nred++;
}

#include "parser.c"

int
base_yylex(YYSTYPE *lvalp, YYLTYPE *llocp, core_yyscan_t s)
{
	(void) lvalp;
	(void) s;
	*llocp = pos;
	return pos < cur_len ? cur_codes[pos++] : (pos++, 0);
}

static void
base_yyerror(YYLTYPE *llocp, core_yyscan_t s, const char *msg)
{
	(void) llocp;
	(void) s;
	err_kind = strcmp(msg, "syntax error") == 0 ? 1 : 2;
	err_tok = pos - 1;
}

static uint32_t
read_u32(FILE *f)
{
	unsigned char b[4] = {0};

	if (fread(b, 1, 4, f) != 4)
		exit(3);
	return b[0] | (b[1] << 8) | (b[2] << 16) | ((uint32_t) b[3] << 24);
}

int
main(int argc, char **argv)
{
	FILE	   *f;
	uint32_t	n;

	if (argc != 2 || (f = fopen(argv[1], "rb")) == NULL)
		return 2;
	n = read_u32(f);
	for (uint32_t i = 0; i < n; i++)
	{
		uint32_t	len = read_u32(f);
		uint16_t   *codes = malloc(2 * (size_t) len + 2);
		int			r;

		for (uint32_t j = 0; j < len; j++)
		{
			unsigned char b[2];

			if (fread(b, 1, 2, f) != 2)
				return 3;
			codes[j] = (uint16_t) (b[0] | (b[1] << 8));
		}
		cur_codes = codes;
		cur_len = (int) len;
		pos = 0;
		err_kind = 0;
		err_tok = -1;
		nred = 0;
		hash = 0xcbf29ce484222325ULL;
		r = base_yyparse(NULL);
		printf("%d %d %d %ld %llu\n", r == 0 ? 0 : err_kind, r == 0 ? -1 : err_tok,
			   pos, nred, (unsigned long long) hash);
		free(codes);
	}
	return 0;
}
