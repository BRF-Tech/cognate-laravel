#!/usr/bin/env bash
# The tests of the go/ module (the bridge, the connector, the route matcher and the shared fixtures),
# under the race detector. They need no server, except the end-to-end ones: those run against the
# example PHP app and skip without it. A skipped test is named, and any other skip fails the run.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../go"
module=$(go list -m)
log="${RUNNER_TEMP:-$(mktemp -d)}/go-module.jsonl"

unformatted=$(gofmt -l .)
if [[ -n $unformatted ]]; then
  echo "::error::gofmt -l lists $unformatted"
  exit 1
fi
go vet ./...
if ! CGO_ENABLED=1 go test -json -race -count=1 ./... > "$log"; then
  jq -rj 'select(.Output) | .Output' "$log"
  exit 1
fi

# The tests that ended this way, subtests too: package, a colon and the name.
ended() {
  jq -r --arg how "$1" 'select(.Test != null and .Action == $how) | "\(.Package):\(.Test)"' "$log"
}
passed=$(ended pass)
skipped=$(ended skip)
failed=0
while read -r test; do
  case "$test" in
    '') ;;
    "$module"/*/e2etest:*) echo "skipped, it needs the example PHP app: ${test#"$module"/}" ;;
    *) echo "::error::skipped ${test#"$module"/}"; failed=1 ;;
  esac
done <<< "$skipped"

# Every test in the source ran: one that a build constraint leaves out would be missed otherwise.
count=0
while IFS=: read -r file test; do
  file=${file#./}
  name="$module/$(dirname "$file"):$test"
  if grep -Fxq -- "$name" <<< "$passed"; then
    count=$((count + 1))
  elif ! grep -Fxq -- "$name" <<< "$skipped"; then
    echo "::error::${name#"$module"/} didn't run"
    failed=1
  fi
done < <(grep -rHoE --include='*_test.go' '^func Test[A-Za-z0-9_]+' . | sed 's/:func /:/')
echo "go module: $count tests passed"
[[ $count -gt 0 && $failed == 0 ]]
