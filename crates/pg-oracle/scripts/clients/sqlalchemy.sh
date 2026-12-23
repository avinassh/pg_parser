# SQLAlchemy, Python's SQL toolkit and ORM: its suite, the Core's, the
# ORM's and the PostgreSQL dialect's tests, from the checkout's lib/ in
# pure Python, through psycopg on the pin's libpq, in parallel.
# needs: python3
venv="$CLIENTS_WORK/venv"
python3 -m venv "$venv"
"$venv/bin/pip" install -q --no-deps --only-binary :all: \
	execnet==2.1.2 iniconfig==2.3.1 packaging==26.4 pluggy==1.7.0 psycopg==3.3.10 \
	Pygments==2.21.1 pytest==9.2.0 pytest-xdist==3.9.0 typing_extensions==4.16.0
# README.unittests.rst: a UTF8 database named test with two schemas, and
# English for full-text search.
psql -X -q -v ON_ERROR_STOP=1 <<'SQL'
CREATE DATABASE test ENCODING 'UTF8' TEMPLATE template0;
\connect test
CREATE SCHEMA test_schema;
CREATE SCHEMA test_schema_2;
ALTER DATABASE test SET default_text_search_config = 'pg_catalog.english';
SQL
# The URL, with the password that the tests of URLs with several hosts
# copy, goes in test.cfg, which the tests read beside setup.cfg: on the
# command line, any user of the machine could read it.
(umask 077 && printf '[db]\nclients = postgresql+psycopg://postgres:%s@127.0.0.1:%s/test\n' \
	"$PGPASSWORD" "$PGPORT" > test.cfg)
# The tests that SQLAlchemy's CI runs (noxfile.py), without the profiling
# tests, as in its runs for coverage: their call counts depend on its C
# extensions, which the recipe does not build, and on Python's version.
# test/typing needs mypy, which its CI runs apart.
"$venv/bin/python" -m pytest -q -n "$CLIENTS_JOBS" --maxfail=100000 \
	-m "not memory_intensive and not mypy" -k "not aaa_profiling" --ignore=test/typing \
	--db clients test
