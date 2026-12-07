#!/usr/bin/env bash
# The package matrix, end to end: the example's PHP app under `php artisan serve` (TCP), and the
# Rust app's tests calling each package through the bridge. Run from anywhere; needs php,
# composer's vendor/ in php/, and cargo.
#
#   bash examples/packages/e2e.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
php_dir="$here/php"
rust_dir="$here/rust"
work="$(mktemp -d "${TMPDIR:-/tmp}/cognate-packages.XXXXXX")"
case "$work" in
  /tmp/cognate-packages.*) ;;
  *) echo "unexpected work directory: $work" >&2; exit 1 ;;
esac

server_pid=""
cleanup() {
  if [ -n "$server_pid" ]; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
  fi
  case "$work" in
    /tmp/cognate-packages.*) rm -rf -- "$work" ;;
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
export SESSION_COOKIE=packages_php_session
export CACHE_STORE=file
export QUEUE_CONNECTION=sync
export COGNATE_BRIDGE_ENABLED=true
export COGNATE_BRIDGE_CACHE_STORE=file
export GITHUB_CLIENT_ID=example-client-id
export GITHUB_CLIENT_SECRET=example-client-secret
export GITHUB_REDIRECT_URI=http://127.0.0.1:8100/auth/github/callback
export LOG_CHANNEL=single

: > "$DB_DATABASE"
: > storage/logs/laravel.log
php artisan config:clear --quiet
php artisan migrate --seed --force --no-interaction

echo "== building the Rust app's tests"
cargo test --manifest-path "$rust_dir/Cargo.toml" --no-run --quiet

echo "== php artisan serve on TCP"
PHP_CLI_SERVER_WORKERS=4 php artisan serve --host=127.0.0.1 --port=8100 --no-reload > "$work/serve.log" 2>&1 &
server_pid=$!
for _ in $(seq 1 100); do
  if php -r 'exit(@fsockopen("127.0.0.1", 8100) ? 0 : 1);'; then
    break
  fi
  sleep 0.2
done

export COGNATE_BRIDGE_E2E_PHP_URL="http://127.0.0.1:8100"
cargo test --manifest-path "$rust_dir/Cargo.toml" --test e2e -- --test-threads=1 \
  || { tail -n 40 "$work/serve.log"; tail -n 40 storage/logs/laravel.log; exit 1; }

echo "== package matrix e2e passed"
