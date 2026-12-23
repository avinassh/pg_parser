# Sequel, Ruby's database toolkit: its PostgreSQL adapter's specs and its
# integration specs, through the pg gem built from source on the pin's
# libpq, once as they are and once with auto_parameterize, which sends
# literal values as parameters.
# needs: ruby gem
export GEM_HOME="$CLIENTS_WORK/gems" GEM_PATH="$CLIENTS_WORK/gems"
gem install --no-document --ignore-dependencies --platform ruby \
	bigdecimal:4.1.4 concurrent-ruby:1.3.8 minitest:5.27.0 minitest-global_expectations:1.0.2 \
	minitest-hooks:1.5.4 pg:1.7.1 tzinfo:2.0.6 -- --with-pg-config="$(command -v pg_config)"
url="postgres://postgres@127.0.0.1:$PGPORT/sequel_test"
status=0
createdb sequel_test
SEQUEL_POSTGRES_URL="$url" ruby -I lib spec/adapter_spec.rb postgres || status=1
dropdb sequel_test
createdb sequel_test
SEQUEL_POSTGRES_URL="$url" SEQUEL_PG_AUTO_PARAMETERIZE=1 ruby -I lib spec/adapter_spec.rb postgres || status=1
exit "$status"
