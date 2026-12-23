# GORM, Go's ORM: its tests on PostgreSQL, through pgx, but
# TestInvalidCachedPlanSimpleProtocol, which connects to the server of
# GORM's own CI (port 9920, tests_test.go) rather than to GORM_DSN's. The
# tests' module has no go.sum, so `go mod tidy` writes one for the
# versions that tests/go.mod requires, checked against Go's checksum
# database.
# needs: go
export GOTOOLCHAIN="${GOTOOLCHAIN:-auto}"
createdb gorm
cd tests || exit
go mod tidy
GORM_DIALECT=postgres GORM_DSN="dbname=gorm sslmode=disable TimeZone=UTC" go test -count=1 \
	-skip '^TestInvalidCachedPlanSimpleProtocol$' ./...
