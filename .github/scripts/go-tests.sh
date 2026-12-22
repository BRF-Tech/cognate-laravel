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
    )
    if [[ -n ${COGNATE_TEST_PG_URL:-} ]]; then required+=(apptests:TestValuesOnPostgreSQL); fi
    ;;
esac

if ! CGO_ENABLED=1 go test -json -count=1 "${race[@]}" ./... > "$log"; then
  jq -rj 'select(.Output) | .Output' "$log"
  exit 1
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
