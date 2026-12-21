#!/usr/bin/env bash
# End a module prefix with :: to accept any passing test from that module.
# Every other entry must match a full libtest name.
set -euo pipefail
required=$1
shift
log="$RUNNER_TEMP/rust-tests.log"
"$@" | tee "$log"
awk -v required="$required" -v pg="${COGNATE_TEST_PG_URL:+yes}" '
  BEGIN { n = split(required, names, " ") }
  $1 == "test" && $3 == "..." && $4 == "ok" {
    if ($2 == "driver_values::values_on_postgres" && pg == "") {
      print "PostgreSQL not exercised (no test database configured)"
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
