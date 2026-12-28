#!/usr/bin/env bash
# End to end: the example's PHP app under `php artisan serve` (TCP), then under FrankenPHP (Unix
# socket), and the Rust app's e2e tests against each. Run from anywhere; needs php, composer's
# vendor/ in php/, cargo, and curl (FrankenPHP is downloaded and checked against its SHA-256).
# Alongside, the Rust app itself is served on 127.0.0.1:8095 (the PHP app's callbacks go there)
# and a PHP queue worker runs (queued calls, queued callbacks). The mode `go` runs the end-to-end tests of
# the go/ module (its bridge client and the connector) against the same PHP app; it needs go, too.
#
#   bash examples/medialibrary/e2e.sh            # both transports
#   COGNATE_BRIDGE_E2E_MODES=tcp bash examples/medialibrary/e2e.sh
#   COGNATE_BRIDGE_E2E_MODES="tcp uds go" bash examples/medialibrary/e2e.sh
set -euo pipefail

# 1.13.6 embeds PHP 8.5. 1.14.0 moved its static binary to PHP 8.6, which Laravel 12 doesn't run
# on (FileSessionHandler lacks create_sid(); Container::build() calls the deprecated
# spl_object_hash()). Only the latest release's binaries are rebuilt, daily and under the same
# name, so pinning an older release also keeps its checksum stable.
FRANKENPHP_VERSION="${FRANKENPHP_VERSION:-1.13.6}"
FRANKENPHP_SHA256="${FRANKENPHP_SHA256:-}"
MODES="${COGNATE_BRIDGE_E2E_MODES:-tcp uds}"

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
php_dir="$here/php"
rust_dir="$here/rust"
work="$(mktemp -d "${TMPDIR:-/tmp}/cognate-e2e.XXXXXX")"
case "$work" in
  /tmp/cognate-e2e.*) ;;
  *) echo "unexpected work directory: $work" >&2; exit 1 ;;
esac

server_pid=""
rust_pid=""
worker_pid=""
stop_server() {
  if [ -n "$server_pid" ]; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
    server_pid=""
  fi
}
cleanup() {
  stop_server
  for pid in "$worker_pid" "$rust_pid"; do
    if [ -n "$pid" ]; then
      kill "$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
  done
  case "$work" in
    /tmp/cognate-e2e.*) rm -rf -- "$work" ;;
  esac
}
trap cleanup EXIT

# The example's environment, shared by both apps. APP_KEY is the example's public test key.
cd "$php_dir"
app_key="$(grep '^APP_KEY=' .env.example | cut -d= -f2-)"
export APP_KEY="$app_key"
export APP_ENV=local
export APP_DEBUG=true
export DB_CONNECTION=sqlite
export DB_DATABASE="$work/database.sqlite"
export SESSION_DRIVER=file
export SESSION_COOKIE=example_php_session
export CACHE_STORE=file
export QUEUE_CONNECTION=database
export COGNATE_BRIDGE_CALLBACK_URL=http://127.0.0.1:8095
export MEDIA_DISK=local
export MEDIA_EXAMPLE_INBOX="$work/inbox"
export COGNATE_BRIDGE_ENABLED=true
export COGNATE_BRIDGE_CACHE_STORE=file
export LOG_CHANNEL=stderr

mkdir -p "$MEDIA_EXAMPLE_INBOX"
: > "$DB_DATABASE"
php artisan config:clear --quiet
php artisan migrate --seed --force --no-interaction

echo "== building the Rust app and its tests"
cargo test --manifest-path "$rust_dir/Cargo.toml" --no-run --quiet
cargo build --manifest-path "$rust_dir/Cargo.toml" --quiet

# The Rust app, served: the PHP app's callbacks (queued call outcomes, package events) reach it
# here, and it records them in the shared database.
rust_bin="${CARGO_TARGET_DIR:-$rust_dir/target}/debug/medialibrary-example"
APP_ENV=local CACHE_STORE=memory DB_CONNECTION=sqlite DATABASE_URL="sqlite://$DB_DATABASE" SESSION_COOKIE=example_rust_session \
  COGNATE_BRIDGE_URL=http://127.0.0.1:8000 COGNATE_BRIDGE_BOOT_CHECK=false \
  "$rust_bin" serve --host 127.0.0.1 --port 8095 > "$work/rust.log" 2>&1 &
rust_pid=$!
for _ in $(seq 1 100); do
  if php -r 'exit(@fsockopen("127.0.0.1", 8095) ? 0 : 1);'; then
    break
  fi
  sleep 0.2
done

# A PHP queue worker: BridgeJob (queued calls) and SendRustCallback (queued callbacks).
php artisan queue:work database --queue=default,bridge --sleep=0.2 > "$work/worker.log" 2>&1 &
worker_pid=$!
export COGNATE_BRIDGE_E2E_CALLBACKS=1

wait_for_tcp() {
  for _ in $(seq 1 100); do
    if php -r 'exit(@fsockopen("127.0.0.1", 8000) ? 0 : 1);'; then
      return 0
    fi
    sleep 0.2
  done
  echo "the PHP server didn't start" >&2
  return 1
}

wait_for_socket() {
  for _ in $(seq 1 100); do
    if [ -S "$1" ]; then
      return 0
    fi
    sleep 0.2
  done
  echo "FrankenPHP didn't create $1" >&2
  return 1
}

# A cold PHP worker boots Laravel on its first request, which can take seconds on a busy machine:
# warm every worker up before the tests time their calls. Wait only for these requests: a bare
# `wait` would also wait for the server, forever.
warm_up() {
  local pids=()
  for _ in $(seq 1 8); do
    curl -fsS -o /dev/null --max-time 60 "$@" &
    pids+=("$!")
  done
  for pid in "${pids[@]}"; do
    wait "$pid" || true
  done
}

run_rust_e2e() {
  cargo test --manifest-path "$rust_dir/Cargo.toml" --test e2e -- --test-threads=1
}

# php artisan serve on every address, port 8000; its log is serve.log.
serve_tcp() {
  # An earlier mode's server has let go of the port.
  for _ in $(seq 1 50); do
    php -r 'exit(@fsockopen("127.0.0.1", 8000) ? 1 : 0);' && break
    sleep 0.2
  done
  if ! php -r 'exit(@fsockopen("127.0.0.1", 8000) ? 1 : 0);'; then
    echo "something else answers on port 8000" >&2
    return 1
  fi
  # Serve with opcache's function JIT on, as setup-php configures PHP in CI (opcache.jit=1235;
  # opcache stays off in the CLI, but the built-in server uses it). PHP 8.3's JIT crashed the
  # server here (see php/src/Bridge/Schema/Canonical.php); this way a local run covers it too.
  # Without opcache these settings do nothing.
  mkdir -p "$work/php-ini"
  printf 'opcache.enable=1\nopcache.jit_buffer_size=64M\nopcache.jit=1235\n' > "$work/php-ini/99-cognate-e2e.ini"
  # The app logs to a file, so serve.log only has the server's own lines.
  : > storage/logs/laravel.log
  PHP_INI_SCAN_DIR="${PHP_INI_SCAN_DIR:-}:$work/php-ini" LOG_CHANNEL=single PHP_CLI_SERVER_WORKERS=4 \
    php artisan serve --host=0.0.0.0 --port=8000 --no-reload > "$work/serve.log" 2>&1 &
  server_pid=$!
  wait_for_tcp
  warm_up http://127.0.0.1:8000/login
}

# The end-to-end tests of go/: every one of them has to run. The connector's need a table: the example's
# login, a route a stand-in answers for a generated app, and one PHP's router doesn't have.
run_go_e2e() {
  local go_dir="$here/../../go" wanted passed
  export COGNATE_E2E_PHP_URL=http://127.0.0.1:8000 COGNATE_GO_E2E_PHP_URL=http://127.0.0.1:8000
  export COGNATE_E2E_TABLE="$COGNATE_CONNECTOR_TABLE" COGNATE_E2E_UPSTREAM=127.0.0.1:8097 COGNATE_GO_E2E_TIMINGS=20
  (cd "$go_dir" && go run ./cmd/cognate-connector table sign --in connector/e2etest/routes.json --out "$COGNATE_E2E_TABLE" \
    --app php="$COGNATE_E2E_PHP_URL" --app rust="http://$COGNATE_E2E_UPSTREAM")
  (cd "$go_dir" && go test -count=1 -p 1 -v ./bridge/e2etest ./connector/e2etest) | tee "$work/go-e2e.log"
  wanted="$(cat "$go_dir"/{bridge,connector}/e2etest/*_test.go | grep -c '^func Test')"
  passed="$(grep -c '^--- PASS: ' "$work/go-e2e.log")"
  echo "go e2e: $passed of $wanted tests passed"
  [ "$passed" = "$wanted" ]
}

for mode in $MODES; do
  case "$mode" in
    tcp)
      echo "== php artisan serve on TCP"
      serve_tcp
      external_ip="$(hostname -I 2>/dev/null | awk '{print $1}' || true)"
      export COGNATE_BRIDGE_E2E_PHP_URL="http://127.0.0.1:8000"
      if [ -n "$external_ip" ]; then
        export COGNATE_BRIDGE_E2E_EXTERNAL_URL="http://$external_ip:8000"
        echo "== the non-loopback check calls http://$external_ip:8000"
      else
        unset COGNATE_BRIDGE_E2E_EXTERNAL_URL
      fi
      run_rust_e2e || { tail -n 40 "$work/serve.log"; tail -n 20 storage/logs/laravel.log; tail -n 20 "$work/worker.log"; tail -n 20 "$work/rust.log"; exit 1; }
      stop_server
      ;;
    go)
      echo "== the go/ module, php artisan serve on TCP"
      export COGNATE_CONNECTOR_TABLE="$work/routes.signed.json"
      export MEDIA_EXAMPLE_SESSION_KEYS=cognate_go_e2e_note,password_hash_web
      serve_tcp
      external_ip="$(hostname -I 2>/dev/null | awk '{print $1}' || true)"
      [ -z "$external_ip" ] || export COGNATE_GO_E2E_EXTERNAL_URL="http://$external_ip:8000"
      run_go_e2e || { tail -n 40 "$work/serve.log"; tail -n 20 storage/logs/laravel.log; tail -n 20 "$work/worker.log"; exit 1; }
      unset COGNATE_CONNECTOR_TABLE MEDIA_EXAMPLE_SESSION_KEYS
      stop_server
      ;;
    uds)
      echo "== FrankenPHP $FRANKENPHP_VERSION on a Unix socket"
      frankenphp="${FRANKENPHP_BIN:-$work/frankenphp}"
      if [ ! -x "$frankenphp" ]; then
        curl -fsSL -o "$frankenphp" "https://github.com/php/frankenphp/releases/download/v$FRANKENPHP_VERSION/frankenphp-linux-x86_64"
        if [ -n "$FRANKENPHP_SHA256" ]; then
          echo "$FRANKENPHP_SHA256  $frankenphp" | sha256sum -c -
        else
          echo "FrankenPHP isn't pinned (FRANKENPHP_SHA256): $(sha256sum "$frankenphp" | cut -d' ' -f1)"
        fi
        chmod +x "$frankenphp"
      fi
      socket="$work/php.sock"
      cat > "$work/Caddyfile" <<CADDY
{
	admin off
	auto_https off
	frankenphp
}

http:// {
	bind unix/$socket
	root * $php_dir/public
	php_server {
		env APP_KEY $APP_KEY
		env APP_ENV local
		env APP_DEBUG true
		env DB_CONNECTION sqlite
		env DB_DATABASE $DB_DATABASE
		env SESSION_DRIVER file
		env SESSION_COOKIE example_php_session
		env CACHE_STORE file
		env QUEUE_CONNECTION database
		env COGNATE_BRIDGE_CALLBACK_URL http://127.0.0.1:8095
		env MEDIA_DISK local
		env MEDIA_EXAMPLE_INBOX $MEDIA_EXAMPLE_INBOX
		env COGNATE_BRIDGE_ENABLED true
		env COGNATE_BRIDGE_CACHE_STORE file
		env LOG_CHANNEL stderr
	}
}
CADDY
      XDG_DATA_HOME="$work/xdg-data" XDG_CONFIG_HOME="$work/xdg-config" \
        "$frankenphp" run --config "$work/Caddyfile" --adapter caddyfile > "$work/frankenphp.log" 2>&1 &
      server_pid=$!
      wait_for_socket "$socket"
      warm_up --unix-socket "$socket" http://localhost/login
      export COGNATE_BRIDGE_E2E_PHP_URL="unix://$socket"
      unset COGNATE_BRIDGE_E2E_EXTERNAL_URL
      run_rust_e2e || { tail -n 40 "$work/frankenphp.log"; tail -n 20 "$work/worker.log"; tail -n 20 "$work/rust.log"; exit 1; }
      stop_server
      ;;
    *)
      echo "unknown mode $mode (tcp, uds or go)" >&2
      exit 2
      ;;
  esac
done

echo "== e2e passed: $MODES"
