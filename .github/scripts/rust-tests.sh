#!/usr/bin/env bash
# End a module prefix with :: to accept any passing test from that module.
# Every other entry must match a full libtest name.
set -euo pipefail
required=$1
shift
log="$RUNNER_TEMP/rust-tests.log"
driver_ci=no
if [[ ${GITHUB_ACTIONS:-} == true ]]; then
  source "$(dirname "${BASH_SOURCE[0]}")/test-postgres.sh"
  # The app suite must still require the exact test when its list changes.
  manifest=Cargo.toml
  next=no
  for arg in "$@"; do
    if [[ $next == yes ]]; then manifest=$arg; break; fi
    case "$arg" in
      --manifest-path) next=yes ;;
      --manifest-path=*) manifest=${arg#*=}; break ;;
      --) break ;;
    esac
  done
  pg_test=driver_values::values_on_postgres
  if [[ $manifest -ef "$ci_root/crates/cognate-gen/tests/app-tests/Cargo.toml" ]]; then
    if [[ " $required " != *" $pg_test "* ]]; then
      echo "::error::Missing required test $pg_test"
      exit 1
    fi
    driver_ci=yes
  elif [[ ${COGNATE_DRIVER_SUITE:-} == true || " $required " == *" $pg_test "* ]]; then
    echo "::error::Expected the Rust app-tests manifest"
    exit 1
  fi
fi
if [[ $driver_ci == yes ]]; then
  start_test_postgres driver
  : "${COGNATE_TEST_PG_URL:?PostgreSQL is mandatory for the app tests}"
  unset COGNATE_SKIP_PG_TESTS
  if ! "$@" > "$log" 2>"$RUNNER_TEMP/rust-tests.stderr"; then
    echo "::error::Rust app tests failed"
    awk '$1 == "test" && $3 == "..." && $4 == "FAILED" { print "::error::Failed test " $2 }' "$log"
    exit 1
  fi
else
  "$@" | tee "$log"
fi
awk -v required="$required" -v pg="${COGNATE_TEST_PG_URL:+yes}" '
  BEGIN { n = split(required, names, " ") }
  NF == 4 && $1 == "test" && $3 == "..." && $4 == "ok" {
    # Left out by COGNATE_SKIP_PG_TESTS, else they fail without a database.
    if ($2 ~ /_(on|of|to)_postgres(_|$)/ && pg == "") {
      print "PostgreSQL not exercised: " $2
      optional[$2] = 1
      next
    }
    passed++
    for (i = 1; i <= n; ++i) {
      if (names[i] ~ /::$/ ? index($2, names[i]) == 1 : $2 == names[i]) hits[i]++
    }
  }
  END {
    print passed + 0, "tests passed"
    for (i = 1; i <= n; ++i) {
      if (optional[names[i]]) continue
      if (!hits[i]) {
        print "::error::No passing test for " names[i]
        missing = 1
      } else {
        print names[i], hits[i], "passed"
      }
    }
    exit missing
  }
' "$log"
if [[ $driver_ci == yes ]]; then
  require_driver_insert
fi
