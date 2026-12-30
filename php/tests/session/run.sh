#!/usr/bin/env bash
# The user of PHP's session, end to end: php/tests/fixtures/lodge-app as PHP serves it, and the programs
# generated from it (the golden `lodge-app` of both targets), which share its session through the bridge.
# cases.php asks all three the same in every state of a login, with the sessions in the database and in
# files, with and without AuthenticateSession in the `web` group, and in database-collected what a garbage
# collection leaves of an expired session. In connector they stand behind cognate-connector, with the routes
# shared out between them (docs/connector.md): fronts.php is one visitor there. Needs php, composer, cargo
# and go.
#
#   bash php/tests/session/run.sh
#   COGNATE_SESSION_MODES="database-auth" bash php/tests/session/run.sh
#   COGNATE_SESSION_LARAVEL="13.20.0" bash php/tests/session/run.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
rust_golden="${COGNATE_SESSION_RUST:-$repo/crates/cognate-gen/tests/golden/lodge-app}"
go_golden="${COGNATE_SESSION_GO:-$repo/crates/cognate-go-gen/tests/golden/lodge-app}"
modes="${COGNATE_SESSION_MODES:-database file database-auth file-auth database-collected connector}"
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

echo "== the same, as they are generated for a web group without AuthenticateSession"
# That group is all that differs, and these constants are what the generator makes of it.
plain="$work/plain"
mkdir -p "$plain/rust" "$plain/go"
tar -C "$rust_golden" --exclude ./target -cf - . | tar -C "$plain/rust" -xf -
tar -C "$go_golden" -cf - . | tar -C "$plain/go" -xf -
sed -i "s#path = \"../../../../cognate\"#path = \"$repo/crates/cognate\"#" "$plain/rust/Cargo.toml"
sed -i "s#=> ../../../../../go\$#=> $repo/go#" "$plain/go/go.mod"
# other <file> <text> <what it is instead>
other() {
  [ "$(grep -cF -- "$2" "$1")" = 1 ] || { echo "$1 doesn't have \"$2\" once" >&2; return 1; }
  sed -i "s#$2#$3#" "$1"
}
other "$plain/rust/src/php_session.rs" 'const CHECKS_PASSWORD: bool = true;' 'const CHECKS_PASSWORD: bool = false;'
other "$plain/rust/src/php_session.rs" 'const ALWAYS_ASKS: bool = true;' 'const ALWAYS_ASKS: bool = false;'
other "$plain/go/bootstrap/app.go" ', ChecksPassword: true' ''
other "$plain/go/bootstrap/app.go" 'php.AlwaysAsks = true' ''
cargo build --locked --manifest-path "$plain/rust/Cargo.toml"
(cd "$plain/go" && go build -o "$work/lodge-go-plain" .)
cp "${CARGO_TARGET_DIR:-$plain/rust/target}/debug/lodge-fixture-rust" "$work/lodge-rust-plain"

echo "== the same, generated with the routes they can't answer left to PHP"
cargo build --locked --manifest-path "$repo/Cargo.toml" -p cargo-cognate -p cargo-cognate-go
tools="${CARGO_TARGET_DIR:-$repo/target}/debug"
fixture="$repo/crates/cognate-gen/tests/fixtures/lodge-app"
mkdir -p "$work/left"
cp -R "$repo/php/tests/fixtures/lodge-app" "$work/left/app"
# Prints every name here as PHP's own page does, and stops at one with wide characters.
other "$work/left/app/resources/views/desk.blade.php" '{{ $name }}' '{{ Str::limit($name, 40) }}'
from=("$work/left/app" --php-facts "$fixture/php-facts.json" --schema "$fixture/schema.json" --session php)
"$tools/cargo-cognate" generate "${from[@]}" --name lodge-fixture-rust --cognate-path "$repo/crates/cognate" --out "$work/left/rust"
"$tools/cargo-cognate-go" cognate-go generate "${from[@]}" --name lodge-fixture-go --cognate-go-path "$repo/go" --out "$work/left/go"
# One PHP app serves both, with what either program needs.
"$tools/cargo-cognate" connector-table --php-facts "$fixture/php-facts.json" --generated "$work/left/rust" --generated "$work/left/go" \
  --out "$work/left/routes.json"
cp "$rust_golden/Cargo.lock" "$work/left/rust/Cargo.lock"
cargo build --locked --manifest-path "$work/left/rust/Cargo.toml"
(cd "$work/left/go" && go build -o "$work/lodge-go-left" .)
cp "${CARGO_TARGET_DIR:-$work/left/rust/target}/debug/lodge-fixture-rust" "$work/lodge-rust-left"

echo "== the PHP app, with the bridge's package"
cp -R "$repo/php/tests/fixtures/lodge-app" "$work/app"
# A list of packages an earlier install left there doesn't name the bridge's.
rm -f -- "$work/app/bootstrap/cache/"*.php
mkdir -p "$work/app/storage/"{app,logs,framework/{cache/data,sessions,views}}
# What the generated app may ask PHP for, as `cargo cognate generate` lists it.
mkdir -p "$work/app/config"
cp "$work/left/cognate-bridge.php" "$work/app/config/cognate-bridge.php"
# No garbage collection by chance: where it deletes an expired row between the read and the save, Laravel's
# database handler updates no row and the new session is lost. The mode database-collected is about that.
echo "<?php return ['lottery' => [0, 100]];" > "$work/app/config/session.php"
# What PHP's session still has when a program leaves the page to PHP; only such a page shows it.
cat >> "$work/app/resources/views/desk.blade.php" <<'BLADE'
@if (str_contains($name, '界'))
<p>{{ session('seen', 'nothing flashed') }} From {{ url()->previous() }}</p>
@endif
BLADE
cat >> "$work/app/routes/web.php" <<'PHP'

// What cases.php leaves in this file runs once, between the first touch of a request and the one that ends
// its session.
Illuminate\Support\Facades\Event::listen(Illuminate\Routing\Events\RouteMatched::class, function ($matched): void {
    $file = storage_path('app/between');
    if (is_file($file) && $matched->request->is('_cognate-bridge/session/touch') && (json_decode($matched->request->getContent())->end ?? false) === true) {
        $command = json_decode(file_get_contents($file));
        unlink($file);
        $process = proc_open($command, [1 => ['file', '/dev/null', 'w']], $pipes);
        if (proc_close($process) !== 0) {
            throw new RuntimeException('what runs between the touches failed');
        }
    }
});
PHP
export COMPOSER_ALLOW_SUPERUSER=1 COMPOSER_NO_INTERACTION=1
(
  cd "$work/app"
  composer config repositories.cognate "{\"type\":\"path\",\"url\":\"$repo\",\"options\":{\"symlink\":false}}"
  if [ -n "${COGNATE_SESSION_LARAVEL:-}" ]; then
    # An older version has security advisories, which Composer refuses; it is only tested here.
    composer config audit.block-insecure false
    composer require "laravel/framework:$COGNATE_SESSION_LARAVEL" --no-progress --prefer-dist --with-all-dependencies --no-scripts
  fi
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

# program <rust|go> <port> <bridge url> [NAME=value..]: the mode's own, `kind` says which
program() {
  local golden=$rust_golden dir="$work/run-$1-$2" port="$2"
  [ "$1" = rust ] || golden=$go_golden
  # The views are files the Rust program reads where it runs: its own.
  [ "$kind" != -left ] || golden="$work/left/$1"
  rm -rf -- "$dir"
  mkdir "$dir"
  tar -C "$golden" --exclude ./target -cf - . | tar -C "$dir" -xf -
  (cd "$dir" && exec env LOG_CHANNEL=stderr SERVER_HOST=127.0.0.1 SERVER_PORT="$2" CACHE_STORE=memory SESSION_DRIVER=file \
    SESSION_COOKIE=lodge-own COGNATE_BRIDGE_URL="$3" DATABASE_URL="sqlite://$DB_DATABASE" "${@:4}" "$work/lodge-$1$kind") > "$work/$1-$2.log" 2>&1 &
  pids+=("$!")
  answers "$port"
}

# php_app <mode> [NAME=value..]: that app's server
php_app() {
  local app="$work/app-$1" log="$work/php-$1.log"
  shift
  # The server's log has a line for every request: the calls are counted there.
  (cd "$app/public" && exec "${php_env[@]}" "$@" PHP_CLI_SERVER_WORKERS=4 php -S 127.0.0.1:8310 \
    ../vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php) > "$log" 2>&1 &
  pids+=("$!")
  answers 8310
}

# front <name> <the programs, the preferred one first> <the owners there must be> <the placement's routes>
front() {
  local name=$1 programs=$2 owners=$3 dir="$work/front-$1" program golden port
  local generated=() apps=(--app php=http://127.0.0.1:8310) asked=()
  mkdir "$dir"
  echo "{\"format\": \"cognate.placement/1\", \"routes\": {$4}}" > "$dir/placement.json"
  php_app "$mode" COGNATE_CONNECTOR_TABLE="$dir/signed.json"
  for program in $programs; do
    if [ "$program" = rust ]; then golden=${from_rust:-$rust_golden} port=8340; else golden=${from_go:-$go_golden} port=8350; fi
    program "$program" "$port" http://127.0.0.1:8310 TRUSTED_PROXIES=127.0.0.1 SESSION_COOKIE="lodge-own-$program" \
      COGNATE_DOWN_FILE="$app/storage/framework/down"
    generated+=(--generated "$golden")
    apps+=(--app "$program=http://127.0.0.1:$port")
    asked+=(--program="$program:$port:${pids[-1]}")
  done
  "$cargo_cognate" cognate connector-table --php-facts "$repo/crates/cognate-gen/tests/fixtures/lodge-app/php-facts.json" \
    "${generated[@]}" --placement "$dir/placement.json" --out "$dir/routes.json"
  "$work/cognate-connector" table sign --in "$dir/routes.json" --out "$dir/signed.json" "${apps[@]}"
  COGNATE_CONNECTOR_REPLAY_MAX_BODY=1536000 COGNATE_CONNECTOR_LISTEN=127.0.0.1:8360 COGNATE_CONNECTOR_TABLE="$dir/signed.json" COGNATE_CONNECTOR_LOG_LEVEL=debug \
    "$work/cognate-connector" serve > "$work/connector-$name.log" 2>&1 &
  pids+=("$!")
  answers 8360
  "${php_env[@]}" php "$here/fronts.php" --app="$app" --layout="$name" --table="$dir/routes.json" --owners="$owners" --connector=8360 --php=8310 \
    --log="$work/connector-$name.log" --php-log="$work/php-$mode.log" "${asked[@]}" || failed=1
  stop
}

# The layouts: Rust, Go, and both in front of PHP. The board's page and its forms never have one owner.
fronts() {
  local forms='"POST board": "php", "POST board/full": "php", "POST board/turn": "php"'
  echo "== the connector, and the command that writes its table"
  cargo build --locked --manifest-path "$repo/Cargo.toml" -p cargo-cognate
  cargo_cognate="${CARGO_TARGET_DIR:-$repo/target}/debug/cargo-cognate"
  (cd "$repo/go" && go build -o "$work/cognate-connector" ./cmd/cognate-connector)
  front rust-forms rust php,rust '"GET|HEAD board": "php"'
  front rust-pages rust php,rust "$forms"
  front go-forms go go,php '"GET|HEAD board": "php"'
  front go-pages go go,php "$forms"
  front rust-go "rust go" go,php,rust '"GET|HEAD board": "go", "GET|HEAD me": "go", "GET|HEAD keys": "go", "POST board/full": "php"'
  front go-rust "go rust" go,php,rust '"GET|HEAD board": "rust", "GET|HEAD me": "rust", "GET|HEAD verify": "rust", "POST board/full": "php"'
  # The programs that look at the input first and leave to PHP what only it can judge.
  local from_rust="$work/left/rust" from_go="$work/left/go" kind=-left
  front rust-left rust php,rust ''
  front go-left go go,php ''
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
  [ "$mode" != connector ] || driver=database
  if [ "$mode" = "$driver-auth" ] || [ "$mode" = connector ]; then
    auth=yes
    kind=
  else
    kind=-plain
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
  if [ "$mode" = connector ]; then
    fronts
    continue
  fi
  php_app "$mode"
  program rust 8320 http://127.0.0.1:8310
  program go 8330 http://127.0.0.1:8310
  program rust 8321 http://127.0.0.1:9
  program go 8331 http://127.0.0.1:9
  left=()
  if [ "$mode" = database-auth ]; then
    kind=-left
    program rust 8322 http://127.0.0.1:8310
    program go 8332 http://127.0.0.1:8310
    left=(--left=rust:8322 --left=go:8332)
  fi
  "${php_env[@]}" php "$here/cases.php" --mode="$mode" --auth-session="$auth" --collect="$collect" --app="$app" --database="$DB_DATABASE" \
    --php=8310 --log="$work/php-$mode.log" --secrets="$work/secrets" \
    --program=rust:8320:8321 --program=go:8330:8331 "${left[@]}" || failed=1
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
