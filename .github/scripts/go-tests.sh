#!/usr/bin/env bash
# Go exits successfully even when a package has no tests. Check the completed
# top-level tests by package, including tests in the app's root package.
set -euo pipefail
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
  source "$(dirname "${BASH_SOURCE[0]}")/test-postgres.sh"
fi
cd "$1"
name=${PWD##*/}
# PostgreSQL is left out only when asked, and never in CI.
if [[ -z ${COGNATE_TEST_PG_URL:-} && ${GITHUB_ACTIONS:-} != true && ${COGNATE_SKIP_PG_TESTS:-} == 1 ]]; then
  without_pg=yes
else
  without_pg=no
  unset COGNATE_SKIP_PG_TESTS
fi
pg_tests=(
  apptests:TestValuesOnPostgreSQL
  apptests:TestALostConnectionRetriesOutsideATransaction
  apptests:TestRowRulesOnPostgreSQL
  apptests:TestACountOnPostgreSQLAnswersAsPHP
  apptests:TestTextOnAnIntegerColumnOfPostgreSQLAnswersAsPHP
  apptests:TestAFormsTextIsWrittenToPostgreSQLAsPHP
  apptests:TestACouponIsNotUsedTwiceOnPostgreSQL
  apptests:TestCouponsPrintedAtOnceAreDistinctOnPostgreSQL
)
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
    if [[ $without_pg == no ]]; then required+=("${pg_tests[@]}"); fi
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

# Every test of an overlay's directory is among the required ones. An overlay's test is asked for by
# name, and one the list leaves out would never run.
all_named() {
  local test
  while read -r test; do
    if [[ " ${required[*]} " != *":$test "* ]]; then
      echo "::error::$name: $test of $1 isn't in the list of the tests to run"
      exit 1
    fi
  done < <(grep -rhoE --include='*_test.go' '^func Test[A-Za-z0-9_]+' "../../$1" | sed 's/^func //')
}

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
  if [[ $without_pg == no ]]; then
    : "${COGNATE_TEST_PG_URL:?The tenant test needs PostgreSQL. COGNATE_SKIP_PG_TESTS=1 leaves it out.}"
    tenant_tests=(php:TestTenantReplayReconnect php:TestOnlyRecentTenantsKeepConnections
      bootstrap:TestQueuedJobsRunInTheirTenant
      bootstrap:TestJobsSentBeforeTheCommit bootstrap:TestASyncJobWaitsForTheCommit bootstrap:TestAJobThatCantBeSentStopsBeforeTheMiddlewareWrites
      bootstrap:TestAQueryInsideACentralOneIsNotMovedThere
      bootstrap:TestCentralModelsAreRelatedOnTheCentralConnection
      bootstrap:TestAnotherZoneOfTheServerStopsTheApp)
    for test in "${tenant_tests[@]}"; do
      required+=("app/$test")
      if ! CGO_ENABLED=1 go test -race -count=1 -timeout=120s -json \
        -overlay=../../tenant-tests/overlay.json -run "^${test#*:}\$" "./${test%%:*}" >> "$log"; then
        if [[ ${GITHUB_ACTIONS:-} == true ]]; then
          echo "::error::${test#*:} failed"
        else
          jq -rj --arg test "${test#*:}" 'select((.Test // "" | startswith($test)) and .Output) | .Output' "$log"
        fi
        exit 1
      fi
    done
    all_named tenant-tests
  else
    echo "PostgreSQL tenant pools not exercised (no test database configured)"
  fi
fi

# The queued jobs against PHP's recorded answers, laid over the app's bootstrap package.
if [[ $name == courier-app ]]; then
  required+=(app/phprt:TestPHPNumbers)
  if ! go test -count=1 -json -overlay=../../numbers-overlay.json -run '^TestPHPNumbers$' ./phprt >> "$log"; then
    jq -rj 'select(.Test == "TestPHPNumbers" and .Output) | .Output' "$log"
    exit 1
  fi
  unformatted=$(gofmt -l ../../courier-tests ../../numbers_test.go ../../../templates/laravel-go/php/numbers.go)
  if [[ -n $unformatted ]]; then
    echo "::error::$name: gofmt -l lists $unformatted"
    exit 1
  fi
  required+=(
    app/bootstrap:TestQueuedJobsRunAsPHP
    app/bootstrap:TestQueuedJobsThatCannotBeSentWriteNothing
    app/bootstrap:TestQueuedJobsOnAnUnknownConnectionFailAsPHP
    app/bootstrap:TestQueuedJobsWithoutAQueueNameTakeTheConnections
    app/php:TestQueuedJobsNameTheirWorker
    app/php:TestQueuedJobsHaveTablesOfAnyPrefix
    app/php:TestQueuedJobsDecodePartnerResponses
    app/php:TestQueuedJobsDecodePartnerResponsesTruncatedZstd
    app/php:TestQueuedJobsDecompressionLimit
    app/php:TestQueuedJobsKeepTheirRedisNamesApart
    app/php:TestQueuedJobsHaveRedisNamesOfTheirOwn
  )
  jobs='^TestQueuedJobs'
  if [[ -n ${COGNATE_TEST_REDIS_PORT:-} ]]; then
    required+=(app/bootstrap:TestRedisQueuedJobsRunAsPHP)
    jobs='^Test(Redis)?QueuedJobs'
    all_named courier-tests
  else
    echo "The redis queue not exercised (no COGNATE_TEST_REDIS_PORT)"
  fi
  if ! CGO_ENABLED=1 go test -race -count=1 -timeout=120s -json \
    -overlay=../../courier-tests/overlay.json -run "$jobs" ./bootstrap ./php >> "$log"; then
    jq -rj 'select((.Package == "app/bootstrap" or .Package == "app/php") and .Output) | .Output' "$log"
    exit 1
  fi
  # The same with the client of an app that has Guzzle 8.
  sed 's/^const guzzleMajor = "7"$/const guzzleMajor = "8"/' php/http_client.go > "$RUNNER_TEMP/http_client.go"
  grep -q '^const guzzleMajor = "8"$' "$RUNNER_TEMP/http_client.go"
  jq --arg client "$RUNNER_TEMP/http_client.go" '.Replace["php/http_client.go"] = $client' \
    ../../courier-tests/overlay.json > "$RUNNER_TEMP/guzzle-8.json"
  if ! COURIER_GUZZLE=8 CGO_ENABLED=1 go test -race -count=1 -timeout=120s \
    -overlay="$RUNNER_TEMP/guzzle-8.json" -run '^TestQueuedJobsRunAsPHP$' ./bootstrap; then
    exit 1
  fi
fi

# No subtest or similarly named test can stand in for the expected test.
passed=$(jq -r 'select(.Test != null and .Action == "pass" and (.Test | contains("/") | not)) | "\(.Package):\(.Test)"' "$log")
# A skipped test fails the run, except those of PostgreSQL where it is left out.
skipped=$(jq -r 'select(.Test != null and .Action == "skip") | "\(.Package):\(.Test)"' "$log")
allowed=()
if [[ $name == app-tests && $without_pg == yes ]]; then
  allowed=("${pg_tests[@]}")
  echo "PostgreSQL not exercised (COGNATE_SKIP_PG_TESTS)"
fi
while read -r test; do
  if [[ -n $test && " ${allowed[*]} " != *" $test "* ]]; then
    echo "::error::$name: skipped $test"
    exit 1
  fi
done <<< "$skipped"
for test in "${allowed[@]}"; do
  if ! grep -Fxq "$test" <<< "$skipped"; then
    echo "::error::$name: missing PostgreSQL test $test"
    exit 1
  fi
done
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
