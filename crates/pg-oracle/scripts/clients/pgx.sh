# pgx, the PostgreSQL driver for Go: its tests, after its own setup of
# extensions, types and users (testsetup/postgresql_setup.sql), one
# package at a time, since they share the database. Go fetches the
# toolchain that go.mod asks for if the installed one is older.
# needs: go
export GOTOOLCHAIN="${GOTOOLCHAIN:-auto}"
createdb pgx_test
psql -X -q -v ON_ERROR_STOP=1 -f testsetup/postgresql_setup.sql pgx_test
PGX_TEST_DATABASE="dbname=pgx_test" go test -count=1 -p 1 ./...
