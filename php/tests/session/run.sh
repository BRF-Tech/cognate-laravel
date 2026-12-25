#!/usr/bin/env bash
# The user of PHP's session, end to end: php/tests/fixtures/lodge-app as PHP serves it, and the programs
# generated from it (the golden `lodge-app` of both targets), which share its session through the bridge.
# cases.php asks all three the same in every state of a login, with the sessions in the database and in
# files, with and without AuthenticateSession in the `web` group, and in database-collected what a garbage
# collection leaves of an expired session. Needs php, composer, cargo and go.
#
#   bash php/tests/session/run.sh
#   COGNATE_SESSION_MODES="database-auth" bash php/tests/session/run.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
rust_golden="${COGNATE_SESSION_RUST:-$repo/crates/cognate-gen/tests/golden/lodge-app}"
go_golden="${COGNATE_SESSION_GO:-$repo/crates/cognate-go-gen/tests/golden/lodge-app}"
modes="${COGNATE_SESSION_MODES:-database file database-auth file-auth database-collected}"
work="$(mktemp -d /tmp/cognate-session.XXXXXX)"

pids=()
stop() {
  local pid
  for pid in "${pids[@]}"; do
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  pids=()
}
cleanup() {
  local code=$?
  stop
  if [ "$code" -ne 0 ]; then
    for log in "$work"/*.log "$work"/app-*/storage/logs/laravel.log; do
      [ -s "$log" ] && { echo "== the end of $log"; grep -v ' \[[0-9]*\]: \| Accepted$\| Closing$' "$log" | tail -n 40 | cut -c1-600; }
    done
  fi
  case "$work" in
    /tmp/cognate-session.*) rm -rf -- "$work" ;;
  esac
  exit "$code"
}
trap cleanup EXIT

echo "== the generated programs"
cargo build --locked --manifest-path "$rust_golden/Cargo.toml"
(cd "$go_golden" && go build -o "$work/lodge-go" .)
cp "${CARGO_TARGET_DIR:-$rust_golden/target}/debug/lodge-fixture-rust" "$work/lodge-rust"

echo "== the PHP app, with the bridge's package"
cp -R "$repo/php/tests/fixtures/lodge-app" "$work/app"
# A list of packages an earlier install left there doesn't name the bridge's.
rm -f -- "$work/app/bootstrap/cache/"*.php
mkdir -p "$work/app/storage/"{app,logs,framework/{cache/data,sessions,views}}
# What the generated app may ask PHP for, as `cargo cognate generate` lists it.
mkdir -p "$work/app/config"
cp "$rust_golden/cognate/php/cognate-bridge.php" "$work/app/config/cognate-bridge.php"
# No garbage collection by chance: where it deletes an expired row between the read and the save, Laravel's
# database handler updates no row and the new session is lost. The mode database-collected is about that.
echo "<?php return ['lottery' => [0, 100]];" > "$work/app/config/session.php"
export COMPOSER_ALLOW_SUPERUSER=1 COMPOSER_NO_INTERACTION=1
(
  cd "$work/app"
  composer config repositories.cognate "{\"type\":\"path\",\"url\":\"$repo\",\"options\":{\"symlink\":false}}"
  composer require 'brf-tech/cognate-laravel:@dev' --no-progress --prefer-dist --with-dependencies --no-scripts
  php artisan --version
)

APP_KEY="base64:$(php -r 'echo base64_encode(random_bytes(32));')"
export APP_KEY
export APP_ENV=production APP_DEBUG=false APP_NAME=Lodge APP_URL=http://localhost
export BCRYPT_ROUNDS=4 QUEUE_CONNECTION=sync DB_CONNECTION=sqlite

# answers <port>: waits until something does.
answers() {
  local i
  for i in $(seq 1 100); do
    if curl -q -s --noproxy '*' -o /dev/null --max-time 10 "http://127.0.0.1:$1/login"; then
      return 0
    fi
    sleep 0.2
  done
  echo "nothing answers on port $1" >&2
  return 1
}

# program <rust|go> <port> <bridge url>
program() {
  local golden=$rust_golden dir="$work/run-$1-$2"
  [ "$1" = rust ] || golden=$go_golden
  rm -rf -- "$dir"
  mkdir "$dir"
  tar -C "$golden" --exclude ./target -cf - . | tar -C "$dir" -xf -
  (cd "$dir" && exec env LOG_CHANNEL=stderr SERVER_HOST=127.0.0.1 SERVER_PORT="$2" CACHE_STORE=memory SESSION_DRIVER=file \
    SESSION_COOKIE=lodge-own COGNATE_BRIDGE_URL="$3" DATABASE_URL="sqlite://$DB_DATABASE" "$work/lodge-$1") > "$work/$1-$2.log" 2>&1 &
  pids+=("$!")
  answers "$2"
}

failed=0
for mode in $modes; do
  echo "== $mode"
  driver="${mode%%-*}"
  auth=no
  app="$work/app-$mode"
  cp -R "$work/app" "$app"
  collect=no
  if [ "$mode" = database-collected ]; then
    collect=yes
    echo "<?php return ['lottery' => [1, 1]];" > "$app/config/session.php"
  fi
  if [ "$mode" = "$driver-auth" ]; then
    auth=yes
  else
    sed -i '/authenticateSessions()/d' "$app/bootstrap/app.php"
  fi
  export DB_DATABASE="$work/$mode.sqlite"
  : > "$DB_DATABASE"
  php_env=(env SESSION_DRIVER="$driver" SESSION_COOKIE=lodge-session CACHE_STORE=file LOG_CHANNEL=single
    COGNATE_BRIDGE_ENABLED=true COGNATE_BRIDGE_CACHE_STORE=file)
  (
    cd "$app"
    "${php_env[@]}" php artisan migrate --force --quiet
    "${php_env[@]}" php "$here/seed.php" "$app"
  )
  # The server's log has a line for every request: the calls are counted there.
  (cd "$app/public" && exec "${php_env[@]}" PHP_CLI_SERVER_WORKERS=4 php -S 127.0.0.1:8310 \
    ../vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php) > "$work/php-$mode.log" 2>&1 &
  pids+=("$!")
  answers 8310
  program rust 8320 http://127.0.0.1:8310
  program go 8330 http://127.0.0.1:8310
  program rust 8321 http://127.0.0.1:9
  program go 8331 http://127.0.0.1:9
  "${php_env[@]}" php "$here/cases.php" --mode="$mode" --auth-session="$auth" --collect="$collect" --app="$app" --database="$DB_DATABASE" \
    --php=8310 --log="$work/php-$mode.log" --secrets="$work/secrets" \
    --program=rust:8320:8321 --program=go:8330:8331 || failed=1
  stop
done

echo "== no log shows a password's hash"
for log in "$work"/*.log "$work"/app-*/storage/logs/laravel.log; do
  if [ -s "$log" ] && grep -qFf "$work/secrets" "$log"; then
    echo "a password's hash in $log" >&2
    failed=1
  fi
done
exit "$failed"
