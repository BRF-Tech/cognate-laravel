#!/usr/bin/env bash
# Go exits successfully even when a package has no tests. Check the completed
# top-level tests by package, including tests in the app's root package.
set -euo pipefail
cd "$1"
name=${PWD##*/}
log="$RUNNER_TEMP/$name.jsonl"
race=(-race)
required=(
  app:TestTheAppStarts
  app/php:TestNativeCSRFThroughTheKernel
  app/php:TestNativeCSRFInputPrecedence
  app/php:TestNativeCSRFPrecognition
  app/php:TestParserLimitsSurviveRendering
  app/php:TestSQLiteTinyIntReads
)
packages=(app/php)
if [[ -d services || -d phprt ]]; then packages+=(app/phprt); fi
case "$name" in
  routes-app) required+=(app:TestTheAppStartsAndRoutesLikePHP) ;;
  diff-app|errors-app) required+=(app:TestABodyLaravelGoRefusesAnswers501First) ;;
  bridge-app) required+=(app/bridgeapp:TestSessionWritesRejectInvalidValuesBeforeDispatch) ;;
  app-tests)
    race=()
    packages=()
    required=(
      apptests:TestAnUnknownAPIPathAnswersAsPHP
      apptests:TestOnlyPHPDecidesWhichDisksHaveRoutes
      apptests:TestNativeCSRFWithEncryptedCookies
      apptests:TestValuesOnSQLite
      apptests:TestDefaultConnectionSticky
      apptests:TestValuesInAndNotInAListAnswerAsPHP
      apptests:TestABodyThatStallsIsWaitedFor
      apptests:TestRoundAnswersAsPHP
    )
    if [[ -n ${COGNATE_TEST_PG_URL:-} ]]; then required+=(apptests:TestValuesOnPostgreSQL); fi
    ;;
esac

if ! CGO_ENABLED=1 go test -json -count=1 "${race[@]}" ./... > "$log"; then
  jq -rj 'select(.Output) | .Output' "$log"
  exit 1
fi

# CI supplies a private PostgreSQL server only for the tenant app.
# A local run may supply an existing test server instead.
if [[ $name == tenant-app ]]; then
  if [[ ${GITHUB_ACTIONS:-} == true ]]; then
    bin=$(pg_config --bindir)
    "$bin/postgres" --version
    pgdir=$(mktemp -d "$RUNNER_TEMP/tenant-pg.XXXXXXXX")
    [[ $pgdir =~ ^/[a-zA-Z0-9._/-]+$ ]]
    timeout 30s "$bin/initdb" -D "$pgdir/data" --no-locale --encoding=UTF8 --auth-local=trust >/dev/null
    stop_postgres() {
      if [[ -f $pgdir/data/postmaster.pid ]]; then
        "$bin/pg_ctl" -D "$pgdir/data" -w -t 25 -m fast stop || exit 1
      fi
    }
    trap stop_postgres EXIT
    "$bin/pg_ctl" -D "$pgdir/data" -l "$pgdir/postgres.log" -w -t 25 \
      -o "-c listen_addresses='' -k $pgdir -c unix_socket_permissions=0700" start
    export COGNATE_TEST_PG_URL="postgresql:///postgres?host=$pgdir&sslmode=disable"
  fi
  unformatted=$(gofmt -l ../../tenant-tests)
  if [[ -n $unformatted ]]; then
    echo "::error::$name: gofmt -l lists $unformatted"
    exit 1
  fi
  if [[ -n ${COGNATE_TEST_PG_URL:-} ]]; then
    required+=(app/php:TestTenantReplayReconnect)
    if ! CGO_ENABLED=1 go test -race -count=1 -timeout=90s -json \
      -overlay=../../tenant-tests/overlay.json -run '^TestTenantReplayReconnect$' ./php >> "$log"; then
      jq -rj 'select(.Test == "TestTenantReplayReconnect" and .Output) | .Output' "$log"
      exit 1
    fi
  else
    echo "PostgreSQL tenant pools not exercised (no test database configured)"
  fi
fi

# No subtest or similarly named test can stand in for the expected test.
passed=$(jq -r --arg pg "${COGNATE_TEST_PG_URL:+yes}" '
  select(.Test != null) |
  if .Action == "skip" then
    if $pg == "" and .Package == "apptests" and .Test == "TestValuesOnPostgreSQL"
    then empty else error("Skipped \(.Package):\(.Test)") end
  elif .Action == "pass" and (.Test | contains("/") | not) then "\(.Package):\(.Test)"
  else empty end
' "$log")
if [[ $name == app-tests && -z ${COGNATE_TEST_PG_URL:-} ]]; then
  echo "PostgreSQL not exercised (no test database configured)"
  if ! jq -es 'any(.[]; .Action == "skip" and .Package == "apptests" and .Test == "TestValuesOnPostgreSQL")' "$log" >/dev/null; then
    echo "::error::$name: missing PostgreSQL test"
    exit 1
  fi
fi
awk -F: -v app="$name" 'NF == 2 { n[$1]++ } END {
  for (pkg in n) print app, pkg, n[pkg], "passed"
}' <<< "$passed"
for pkg in "${packages[@]}"; do
  if ! grep -q "^$pkg:" <<< "$passed"; then
    echo "::error::$name: no passing tests in $pkg"
    exit 1
  fi
done
for test in "${required[@]}"; do
  if ! grep -Fxq "$test" <<< "$passed"; then
    echo "::error::$name: missing passing test $test"
    exit 1
  fi
  printf '%s: passed %s\n' "$name" "$test"
done
