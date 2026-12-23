# Django: its own test suite on PostgreSQL, the ORM's and contrib's tests,
# django.contrib.postgres's among them, from the checkout, through psycopg
# on the pin's libpq, in parallel.
# needs: python3
venv="$CLIENTS_WORK/venv"
python3 -m venv "$venv"
"$venv/bin/pip" install -q --no-deps --only-binary :all: \
	asgiref==3.14.0 numpy==2.5.5 pillow==13.0.0 psycopg==3.3.10 psycopg-pool==3.3.4 \
	PyYAML==6.0.5 sqlparse==0.6.1 tblib==3.2.2 typing_extensions==4.16.0 tzdata==2026.6
# Django's own test settings, tests/test_sqlite.py, with the two
# databases that its docs ask for on another database ("Using another
# settings module", docs/internals/contributing/writing-code/
# unit-tests.txt) in place of SQLite's; the server comes from libpq's PG*
# variables.
mkdir -p "$CLIENTS_WORK/settings"
cat > "$CLIENTS_WORK/settings/test_clients.py" <<'PY'
from test_sqlite import *  # noqa: F403

DATABASES = {
    "default": {"ENGINE": "django.db.backends.postgresql", "NAME": "django"},
    "other": {"ENGINE": "django.db.backends.postgresql", "NAME": "django_other"},
}
PY
cd tests || exit
PYTHONPATH="$OLDPWD:$CLIENTS_WORK/settings" "$venv/bin/python" runtests.py \
	--settings=test_clients --parallel="$CLIENTS_JOBS" --noinput
