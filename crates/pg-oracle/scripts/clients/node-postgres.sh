# node-postgres, the PostgreSQL client for Node.js: the pg package's
# integration tests, a file at a time as its Makefile runs them, then the
# tests of pg-cursor, pg-pool and pg-query-stream. The dependencies come
# from yarn.lock, without their install scripts, so without the native
# client, whose addon one of them builds.
# needs: node npx
yarn() { npx --yes yarn@1.22.22 "$@"; }
yarn install --frozen-lockfile --non-interactive --ignore-scripts
yarn build
export PATH="$PWD/node_modules/.bin:$PATH"
# Left out: the tests that need a server that takes SSL (PGTESTNOSSL is
# the suite's own switch, and ssl-tests.js has none), appname-tests.js,
# whose first test wants no default application_name, where the run sets
# one to label what each suite sends, and pg-pool's test of the native
# client.
export PGTESTNOSSL=1
status=0
(
	cd packages/pg
	files=0
	failed=0
	for test in $(find test/integration -name '*-tests.js' | sort); do
		case "$test" in
		*/client/ssl-tests.js | */client/appname-tests.js) continue ;;
		esac
		files=$((files + 1))
		timeout 300 node "$test" || { failed=$((failed + 1)); echo "failed: $test"; }
	done
	echo "$files test files, $failed failed"
	[[ $failed -eq 0 ]]
) || status=1
(cd packages/pg-cursor && mocha) || status=1
(cd packages/pg-pool && mocha --grep 'native client' --invert) || status=1
(cd packages/pg-query-stream && mocha -r ts-node/register 'test/**/*.ts') || status=1
exit "$status"
