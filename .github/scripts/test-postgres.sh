#!/usr/bin/env bash
# Sourced by the CI test scripts. Every invocation owns a separate cluster.
set +x
set -euo pipefail

# Clear inherited destinations even for jobs which do not start a server.
ci_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
unset COGNATE_TEST_PG_URL COGNATE_BLESS DATABASE_URL DB_READ_HOSTS DB_WRITE_URL
unset PGHOST PGHOSTADDR PGPORT PGUSER PGDATABASE PGSERVICE PGSERVICEFILE PGOPTIONS PGTARGETSESSIONATTRS

stop_test_postgres() {
  local status=$?
  trap - EXIT INT TERM
  if [[ -f $pgdir/data/postmaster.pid ]]; then
    if ! timeout 30s "$pgbin/pg_ctl" -D "$pgdir/data" -w -t 25 -m fast stop; then
      echo "::error::Failed to stop the private PostgreSQL server"
      status=1
    fi
  elif [[ $pgstarted == yes ]]; then
    echo "::error::The private PostgreSQL server exited during the tests"
    status=1
  fi
  exit "$status"
}

start_test_postgres() {
  local scope=$1 options
  [[ ${GITHUB_ACTIONS:-} == true && ( $scope == driver || $scope == tenant ) ]]
  pgbin=$(pg_config --bindir)
  "$pgbin/postgres" --version
  pgdir=$(mktemp -d "$RUNNER_TEMP/$scope-pg.XXXXXXXX")
  [[ $pgdir =~ ^/[a-zA-Z0-9._/-]+$ ]]
  timeout 30s "$pgbin/initdb" -D "$pgdir/data" -U postgres --no-locale --encoding=UTF8 \
    --auth-local=trust --auth-host=reject >/dev/null
  options="-p 5432 -c listen_addresses='' -k $pgdir -c unix_socket_permissions=0700"
  if [[ $scope == driver ]]; then
    # Only the synthetic driver cases run here. Keep the completion log private.
    options+=" -c log_line_prefix=driver: -c log_min_duration_statement=0 -c log_parameter_max_length=0 -c log_parameter_max_length_on_error=0"
  fi
  pgstarted=no
  trap stop_test_postgres EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  timeout 30s "$pgbin/pg_ctl" -D "$pgdir/data" -l "$pgdir/postgres.log" -w -t 25 \
    -o "$options" start
  pgstarted=yes
  export PGHOST="$pgdir" PGPORT=5432 PGUSER=postgres
  export COGNATE_TEST_PG_URL="postgresql:///postgres?host=$pgdir&user=postgres&port=5432&sslmode=disable"
}

require_driver_insert() {
  # Match the server's completion record, never a parse, bind or literal in another query.
  local completed='^driver:LOG:[[:space:]]+duration: [0-9]+([.][0-9]+)? ms[[:space:]]+'
  completed+='(statement|execute [^:]+):[[:space:]]*INSERT INTO driver_values[[:space:]]*\('
  if ! LC_ALL=C grep -Eiq "$completed" "$pgdir/postgres.log" 2>/dev/null; then
    echo "::error::No completed PostgreSQL insert into driver_values"
    exit 1
  fi
  echo "PostgreSQL driver_values insert confirmed"
}
