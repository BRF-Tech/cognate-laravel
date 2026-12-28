#!/usr/bin/env bash
# A login the generated programs answer themselves: php/tests/fixtures/lodge-app generated without
# `--session php`, so that the programs keep the session. Both must compile, and logins.php asks PHP and both
# the same with every kind of stored password hash; where PHP raises an exception, theirs says the same.
# Needs php, composer, cargo and go.
#
#   bash php/tests/login/run.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
work="$(mktemp -d /tmp/cognate-login.XXXXXX)"
pids=()
cleanup() {
  local code=$? pid
  for pid in "${pids[@]}"; do
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  if [ "$code" -ne 0 ]; then
    for log in "$work"/*.log "$work"/app/storage/logs/laravel.log; do
      [ -s "$log" ] && { echo "== the end of $log"; grep -v '^#' "$log" | tail -n 25 | cut -c1-400; }
    done
  fi
  case "$work" in
    /tmp/cognate-login.*) rm -rf -- "$work" ;;
  esac
  exit "$code"
}
trap cleanup EXIT

echo "== the app, without the two middleware that are translated only with PHP's session"
bash "$here/app.sh" "$work"
# Who may submit the login form is a human's decision (docs/generate.md); without it both programs refuse it.
php -r '
  $file = "app/Http/Controllers/DoorController.php";
  echo json_encode(["format" => "cognate.decisions/1", "decisions" => [[
    "id" => "D-1", "unit" => "input:DoorEnterInput", "answer" => "anyone", "by" => "fixture", "at" => "2026-12-28",
    "binds" => ["input" => ["file" => $file, "sha256" => hash_file("sha256", "$argv[1]/$file")]],
    "note" => "synthetic: the login form of a test fixture",
  ]]], JSON_THROW_ON_ERROR);
' "$work/app" > "$work/decisions.json"

echo "== the generated programs"
cargo build --locked --manifest-path "$repo/Cargo.toml" -p cargo-cognate -p cargo-cognate-go
tools="${CARGO_TARGET_DIR:-$repo/target}/debug"
from=("$work/app" --php-facts "$work/facts.json" --schema "$repo/crates/cognate-gen/tests/fixtures/lodge-app/schema.json" --decisions "$work/decisions.json")
"$tools/cargo-cognate" generate "${from[@]}" --name lodge-fixture-rust --cognate-path "$repo/crates/cognate" --out "$work/rust" > "$work/generate-rust.log" 2>&1
"$tools/cargo-cognate-go" cognate-go generate "${from[@]}" --name lodge-fixture-go --cognate-go-path "$repo/go" --out "$work/go" > "$work/generate-go.log" 2>&1
for name in rust go; do
  php -r '
    $units = json_decode(file_get_contents($argv[1]), true, flags: JSON_THROW_ON_ERROR)["units"];
    $left = array_filter($units, fn ($u) => $u["kind"] === "route" && $u["status"] === "forwarded");
    foreach ($left as $u) {
        echo $u["id"], ": ", implode("; ", $u["reasons"]), "\n";
    }
    exit(array_intersect(["route:GET|HEAD login", "route:POST login", "route:GET|HEAD desk"], array_column($left, "id")) === [] ? 0 : 1);
  ' "$work/$name/cognate/report.json" || { echo "the $name program leaves the login to PHP" >&2; exit 1; }
done
# The versions the golden app is built with; an app with its own session needs a few crates less.
cp "$repo/crates/cognate-gen/tests/golden/lodge-app/Cargo.lock" "$work/rust/Cargo.lock"
cargo build --manifest-path "$work/rust/Cargo.toml"
cp "${CARGO_TARGET_DIR:-$work/rust/target}/debug/lodge-fixture-rust" "$work/lodge-rust"
(cd "$work/go" && go vet ./... && go build -o "$work/lodge-go" .)

echo "== running"
APP_KEY="base64:$(php -r 'echo base64_encode(random_bytes(32));')"
export APP_KEY APP_ENV=production APP_DEBUG=false APP_NAME=Lodge APP_URL=http://localhost
export BCRYPT_ROUNDS=4 QUEUE_CONNECTION=sync DB_CONNECTION=sqlite
: > "$work/php.sqlite"
(cd "$work/app" && DB_DATABASE="$work/php.sqlite" php artisan migrate --force --quiet)
php "$here/logins.php" seed "$work/php.sqlite"
cp "$work/php.sqlite" "$work/rust.sqlite"
cp "$work/php.sqlite" "$work/go.sqlite"

answers() {
  local i
  for i in $(seq 1 100); do
    curl -q -s --noproxy '*' -o /dev/null --max-time 10 "http://127.0.0.1:$1/login" && return 0
    sleep 0.2
  done
  echo "nothing answers on port $1" >&2
  return 1
}
(cd "$work/app/public" && exec env DB_DATABASE="$work/php.sqlite" SESSION_DRIVER=file CACHE_STORE=file LOG_CHANNEL=single php -S 127.0.0.1:8510 \
  ../vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php) > "$work/php.log" 2>&1 &
pids+=("$!")
# No PHP behind them: a login one of them left to PHP would answer 501.
port=8520
for name in rust go; do
  (cd "$work/$name" && exec env LOG_CHANNEL=stderr SERVER_HOST=127.0.0.1 SERVER_PORT="$port" CACHE_STORE=memory SESSION_DRIVER=file \
    DATABASE_URL="sqlite://$work/$name.sqlite" "$work/lodge-$name") > "$work/$name.log" 2>&1 &
  pids+=("$!")
  port=$((port + 10))
done
for port in 8510 8520 8530; do answers "$port"; done
php "$here/logins.php" ask "$work/app/storage/logs/laravel.log" "$work/rust.log" "$work/go.log"
