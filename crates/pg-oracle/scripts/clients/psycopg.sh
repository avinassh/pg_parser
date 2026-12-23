# psycopg 3, the PostgreSQL driver for Python: its own tests, the slow
# ones too, as its CI runs them, in pure Python on the pin's libpq, from
# the checkout, without the typing tests, which run mypy and not the
# server.
# needs: python3
venv="$CLIENTS_WORK/venv"
python3 -m venv "$venv"
"$venv/bin/pip" install -q --no-deps --only-binary :all: \
	anyio==4.16.0 idna==3.22 iniconfig==2.3.1 packaging==26.4 pluggy==1.7.0 pproxy==2.7.9 \
	Pygments==2.21.1 pytest==9.2.0 typing_extensions==4.16.0
createdb psycopg_test
# The server goes in the test DSN rather than in libpq's variables, which
# the tests of connection strings would read. test_version reads an
# installed package's version.
PYTHONPATH="$PWD/psycopg:$PWD/psycopg_pool" \
	PSYCOPG_TEST_DSN="host=$PGHOST port=$PGPORT user=$PGUSER dbname=psycopg_test" \
	env -u PGHOST -u PGPORT -u PGUSER -u PGDATABASE "$venv/bin/python" -m pytest -q \
	--ignore=tests/test_typing.py --deselect tests/test_module.py::test_version tests
