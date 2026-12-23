#!/usr/bin/env bash
# Go exits successfully even when a package has no tests. Check the completed
# top-level tests by package, including tests in the app's root package.
set -euo pipefail
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
  source "$(dirname "${BASH_SOURCE[0]}")/test-postgres.sh"
fi
cd "$1"
name=${PWD##*/}
if [[ ${GITHUB_ACTIONS:-} == true && ( $name == app-tests || ${COGNATE_DRIVER_SUITE:-} == true ) ]]; then
  if [[ $name != app-tests || ! go.mod -ef "$ci_root/crates/cognate-go-gen/tests/app-tests/go.mod" ]]; then
    echo "::error::Expected the Go app-tests module"
    exit 1
  fi
fi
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
# An app with models reads each one: a tag Laravel Go doesn't know compiles and then panics.
if [[ -d models ]] && grep -qE '^func \([A-Za-z0-9_]+\) TableName\(' models/*.go; then
  required+=(app:TestTheModelsAreRead)
fi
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
      apptests:TestPostgresRequiresAnExplicitTarget
      apptests:TestValuesOnSQLite
      apptests:TestDefaultConnectionSticky
      apptests:TestATransactionFailsWithoutAServer
      apptests:TestValuesInAndNotInAListAnswerAsPHP
      apptests:TestABodyThatStallsIsWaitedFor
      apptests:TestRoundAnswersAsPHP
      apptests:TestVersionRulesAnswerAsPHP
      apptests:TestATryBlockCatchesWhatAnExpressionRaises
    )
    if [[ ${GITHUB_ACTIONS:-} == true ]]; then
      start_test_postgres driver
      : "${COGNATE_TEST_PG_URL:?PostgreSQL is mandatory for the app tests}"
    fi
    if [[ -n ${COGNATE_TEST_PG_URL:-} ]]; then required+=(apptests:TestValuesOnPostgreSQL apptests:TestALostConnectionRetriesOutsideATransaction); fi
    ;;
esac

tests=(go test -json -count=1 "${race[@]}" ./...)
if [[ $name == app-tests && ${GITHUB_ACTIONS:-} == true ]]; then
  if ! CGO_ENABLED=1 "${tests[@]}" > "$log" 2>"$RUNNER_TEMP/app-tests.stderr"; then
    echo "::error::Go app tests failed"
    jq -r 'select(.Action == "fail") | [.Package, .Test] | join(":")' "$log"
    exit 1
  fi
elif ! CGO_ENABLED=1 "${tests[@]}" > "$log"; then
  jq -rj 'select(.Output) | .Output' "$log"
  exit 1
fi

# Run the tenant overlay on a separate server after the ordinary package tests.
if [[ $name == tenant-app ]]; then
  if [[ ${GITHUB_ACTIONS:-} == true ]]; then
    start_test_postgres tenant
    : "${COGNATE_TEST_PG_URL:?PostgreSQL is mandatory for the tenant test}"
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
      if [[ ${GITHUB_ACTIONS:-} == true ]]; then
        echo "::error::TestTenantReplayReconnect failed"
      else
        jq -rj 'select(.Test == "TestTenantReplayReconnect" and .Output) | .Output' "$log"
      fi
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
    if $pg == "" and .Package == "apptests" and (.Test | IN("TestValuesOnPostgreSQL", "TestALostConnectionRetriesOutsideATransaction"))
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
if [[ $name == app-tests && ${GITHUB_ACTIONS:-} == true ]]; then
  require_driver_insert
fi
