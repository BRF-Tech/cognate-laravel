#!/usr/bin/env bash
# Livewire computes its paths from APP_KEY, and cognate-facts reads the app with throwaway keys. The app
# (php/tests/fixtures/lodge-app with Livewire) is read twice, and both readings must generate the same files.
# Then it runs with a key of its own, behind the Rust program, the Go program and the connector in front of
# both: Livewire's update and upload must reach PHP through each. Needs php, composer, cargo and go.
#
#   bash php/tests/app-key/run.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
work="$(mktemp -d /tmp/cognate-app-key.XXXXXX)"
pids=()
cleanup() {
  local code=$? pid
  for pid in "${pids[@]}"; do
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  if [ "$code" -ne 0 ]; then
    for log in "$work"/*.log "$work"/app/storage/logs/laravel.log; do
      [ -s "$log" ] && { echo "== the end of $log"; tail -n 25 "$log" | cut -c1-400; }
    done
  fi
  case "$work" in
    /tmp/cognate-app-key.*) rm -rf -- "$work" ;;
  esac
  exit "$code"
}
trap cleanup EXIT

echo "== the PHP app, with Livewire and the bridge's package"
cp -R "$repo/php/tests/fixtures/lodge-app" "$work/app"
rm -f -- "$work/app/bootstrap/cache/"*.php
mkdir -p "$work/app/config" "$work/app/storage/"{app,logs,framework/{cache/data,sessions,views}}
export COMPOSER_ALLOW_SUPERUSER=1 COMPOSER_NO_INTERACTION=1
(
  cd "$work/app"
  composer config repositories.cognate "{\"type\":\"path\",\"url\":\"$repo\",\"options\":{\"symlink\":false}}"
  composer require 'brf-tech/cognate-laravel:@dev' 'livewire/livewire:^4.0' --no-progress --prefer-dist --with-all-dependencies --no-scripts
)

echo "== its facts, read twice"
for n in 1 2; do
  php "$repo/php/bin/cognate-facts" "$work/app" --out "$work/facts-$n.json" > "$work/facts-$n.log" 2>&1
done
grep -q 'livewire-@livewire_key@/update' "$work/facts-1.json" || { echo "the facts don't have Livewire's path" >&2; exit 1; }
if grep -oE 'livewire-[0-9a-f]{8}/' "$work/facts-1.json" "$work/facts-2.json"; then
  echo "the facts have a path of the throwaway key" >&2
  exit 1
fi

# The report repeats when the facts were read, all that may differ.
sed -i -E 's/("generated_at": *)"[^"]*"/\1"2026-01-01T00:00:00Z"/' "$work/facts-1.json" "$work/facts-2.json"
grep -q '"generated_at": *"2026-01-01T00:00:00Z"' "$work/facts-2.json" || { echo "the facts don't say when they were read" >&2; exit 1; }

echo "== the generated programs"
cargo build --locked --manifest-path "$repo/Cargo.toml" -p cargo-cognate -p cargo-cognate-go
tools="${CARGO_TARGET_DIR:-$repo/target}/debug"
for n in 1 2; do
  from=("$work/app" --php-facts "$work/facts-$n.json" --schema "$repo/crates/cognate-gen/tests/fixtures/lodge-app/schema.json" --session php)
  "$tools/cargo-cognate" generate "${from[@]}" --name lodge-fixture-rust --cognate-path "$repo/crates/cognate" --out "$work/$n/rust" > "$work/generate-rust-$n.log" 2>&1
  "$tools/cargo-cognate-go" cognate-go generate "${from[@]}" --name lodge-fixture-go --cognate-go-path "$repo/go" --out "$work/$n/go" > "$work/generate-go-$n.log" 2>&1
  "$tools/cargo-cognate" connector-table --php-facts "$work/facts-$n.json" --generated "$work/$n/rust" --generated "$work/$n/go" --out "$work/$n/routes.json"
done
diff -r "$work/1" "$work/2"
cp "$work/1/cognate-bridge.php" "$work/app/config/cognate-bridge.php"
cp "$repo/crates/cognate-gen/tests/golden/lodge-app/Cargo.lock" "$work/1/rust/Cargo.lock"
cargo build --locked --manifest-path "$work/1/rust/Cargo.toml"
cp "${CARGO_TARGET_DIR:-$work/1/rust/target}/debug/lodge-fixture-rust" "$work/lodge-rust"
(cd "$work/1/go" && go build -o "$work/lodge-go" .)
(cd "$repo/go" && go build -o "$work/cognate-connector" ./cmd/cognate-connector)

echo "== running, with a key of its own"
APP_KEY="base64:$(php -r 'echo base64_encode(random_bytes(32));')"
export APP_KEY APP_ENV=production APP_DEBUG=false APP_NAME=Lodge APP_URL=http://localhost
export QUEUE_CONNECTION=sync DB_CONNECTION=sqlite DB_DATABASE="$work/app.sqlite"
: > "$DB_DATABASE"
"$work/cognate-connector" table sign --in "$work/1/routes.json" --out "$work/signed.json" \
  --app php=http://127.0.0.1:8410 --app rust=http://127.0.0.1:8420 --app go=http://127.0.0.1:8430
php_env=(env SESSION_DRIVER=database SESSION_COOKIE=lodge-session CACHE_STORE=file LOG_CHANNEL=single
  COGNATE_BRIDGE_ENABLED=true COGNATE_BRIDGE_CACHE_STORE=file COGNATE_CONNECTOR_TABLE="$work/signed.json")

answers() {
  local i
  for i in $(seq 1 100); do
    curl -q -s --noproxy '*' -o /dev/null --max-time 10 "http://127.0.0.1:$1/login" && return 0
    sleep 0.2
  done
  echo "nothing answers on port $1" >&2
  return 1
}
(cd "$work/app" && "${php_env[@]}" php artisan migrate --force --quiet)
(cd "$work/app/public" && exec "${php_env[@]}" PHP_CLI_SERVER_WORKERS=4 php -d upload_max_filesize=64M -d post_max_size=64M -S 127.0.0.1:8410 \
  ../vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php) > "$work/php.log" 2>&1 &
pids+=("$!")
answers 8410
# program <rust|go> <port> [NAME=value..]
program() {
  (cd "$work/1/$1" && exec env LOG_CHANNEL=stderr SERVER_HOST=127.0.0.1 SERVER_PORT="$2" CACHE_STORE=memory SESSION_DRIVER=file \
    SESSION_COOKIE="lodge-own-$1" COGNATE_BRIDGE_URL=http://127.0.0.1:8410 DATABASE_URL="sqlite://$DB_DATABASE" "${@:3}" \
    "$work/lodge-$1") > "$work/$1-$2.log" 2>&1 &
  pids+=("$!")
  answers "$2"
}
program rust 8421
program go 8431
program rust 8420 TRUSTED_PROXIES=127.0.0.1
program go 8430 TRUSTED_PROXIES=127.0.0.1
COGNATE_CONNECTOR_LISTEN=127.0.0.1:8440 COGNATE_CONNECTOR_TABLE="$work/signed.json" \
  "$work/cognate-connector" serve > "$work/connector.log" 2>&1 &
pids+=("$!")
answers 8440

livewire="$(php -r 'echo substr(hash("sha256", getenv("APP_KEY")."livewire-endpoint"), 0, 8);')"
printf 'a file' > "$work/file.txt"
# On both sides of the 2 MiB a form without files may have and of the 64 MiB the bridge takes, in KiB.
sizes=(1945 2150 3072 64512 66560)
for size in "${sizes[@]}"; do head -c "$((size * 1024))" /dev/zero > "$work/$size.bin"; done
failed=0
# ask <port> <path> <curl options..>: the status, and what PHP was asked for it
ask() {
  curl -q -s --noproxy '*' -o /dev/null --max-time 60 -w '%{http_code}' -X POST "http://127.0.0.1:$1$2" "${@:3}"
}
update=(-H 'Content-Type: application/json' -H 'X-Livewire: 1' --data '{"components":[]}')
upload=(-F "files[]=@$work/file.txt")
direct_update="$(ask 8410 "/livewire-$livewire/update" "${update[@]}")"
direct_upload="$(ask 8410 "/livewire-$livewire/upload-file" "${upload[@]}")"
echo "PHP itself: update $direct_update, upload $direct_upload"
for status in "$direct_update" "$direct_upload"; do
  case "$status" in
    404 | 405 | 415 | 5??) echo "PHP doesn't have the route" >&2; failed=1 ;;
  esac
done
for front in rust:8421 go:8431 connector:8440; do
  name="${front%:*}" port="${front#*:}"
  for what in update upload; do
    path="/livewire-$livewire/update"
    options=("${update[@]}")
    want="$direct_update"
    if [ "$what" != update ]; then
      path="/livewire-$livewire/upload-file"
      want="$direct_upload"
      options=("${upload[@]}")
    fi
    before="$(grep -cF "/forward$path" "$work/php.log" || true)"
    got="$(ask "$port" "$path" "${options[@]}")"
    after="$(grep -cF "/forward$path" "$work/php.log" || true)"
    echo "$name: $what $got"
    [ "$got" = "$want" ] && [ "$after" -gt "$before" ] || { echo "  want $want, from PHP" >&2; failed=1; }
  done
  for size in "${sizes[@]}"; do
    for what in multipart raw; do
      options=(-F "files[]=@$work/$size.bin")
      [ "$what" = raw ] && options=(-H 'Content-Type: application/octet-stream' --data-binary "@$work/$size.bin")
      path="/livewire-$livewire/upload-file"
      # The most of any body is the bridge's own limit; PHP isn't asked over it.
      want=413 asked=0
      if [ "$size" -le 65536 ]; then
        # The route takes files and doesn't read a raw body, so the check before PHP refuses one of any size.
        if [ "$what" = raw ]; then want=415; else want="$(ask 8410 "$path" "${options[@]}")" asked=1; fi
      fi
      before="$(grep -cF "/forward$path" "$work/php.log" || true)"
      got="$(ask "$port" "$path" "${options[@]}")"
      after="$(grep -cF "/forward$path" "$work/php.log" || true)"
      echo "$name: $what of $size KiB $got"
      [ "$got" = "$want" ] && [ "$((after - before))" = "$asked" ] ||
        { echo "  want $want and PHP asked $asked times, not $((after - before))" >&2; failed=1; }
    done
  done
  # A path of another key: no route of this app, and no permission to upload.
  got="$(ask "$port" /livewire-00000000/upload-file "${upload[@]}")"
  echo "$name: another key's upload $got"
  case "$got" in
    404 | 415) ;;
    *) echo "  want 404 or 415" >&2; failed=1 ;;
  esac
done
exit "$failed"
