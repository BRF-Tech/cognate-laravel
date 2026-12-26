#!/usr/bin/env bash
# What an update leaves alone, beside Laravel PHP on SQLite and PostgreSQL: the application of
# .github/kept-columns answers the same requests over the same rows as PHP and as each target.
# A row may hold a value Eloquent finds equal to the one sent, written in another way: 2 for true,
# JSON text with other spaces, a time with a fraction. Triggers record the columns each update
# names: a column that didn't change isn't one, whatever another request wrote to it. An answer is PHP's (status, body, rows), or
# a 501 that changed no row. KEPT_TEST_TARGETS are the targets ("rust go").
source "$(dirname "${BASH_SOURCE[0]}")/test-postgres.sh"
here=$ci_root/.github/kept-columns
read -ra targets <<< "${KEPT_TEST_TARGETS:-rust go}"
for target in "${targets[@]}"; do [[ $target == rust || $target == go ]]; done
start_test_postgres driver
work=$(mktemp -d "$RUNNER_TEMP/kept.XXXXXXXX")
APP_KEY="base64:$(openssl rand -base64 32)"
COGNATE_BRIDGE_SECRET=$(openssl rand -hex 32)
export APP_KEY COGNATE_BRIDGE_SECRET COGNATE_BRIDGE_URL=http://127.0.0.1:9 COGNATE_BRIDGE_BOOT_CHECK=false
export APP_DEBUG=false APP_NAME=Laravel APP_URL=http://localhost QUEUE_CONNECTION=sync LOG_CHANNEL=null SESSION_DRIVER=file
# The connection a setting names (kept-columns/app/config/tenancy.php), without a name.
export KEPT_BLANK=
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
laravel=$work/laravel
composer create-project --no-interaction --no-progress --no-scripts --prefer-dist laravel/laravel "$laravel" '^13.0'
rm -f "$laravel/.env"
cp -a "$here/app/." "$laravel/"
cp "$here/bootstrap.php" "$laravel/bootstrap/app.php"
mkdir -p "$laravel"/storage/framework/{sessions,views,cache/data} "$laravel/storage/logs" "$laravel/bootstrap/cache"
(cd "$laravel" && composer dump-autoload --quiet --no-scripts)
DB_CONNECTION=sqlite DB_DATABASE=:memory: php "$here/connections.php" "$laravel"
(cd "$ci_root" && cargo build --locked -p cargo-cognate -p cargo-cognate-go)
# use <who>: the database of PHP or of a target in this round.
use() {
    if [[ $round == sqlite* ]]; then
        export DB_CONNECTION=sqlite DB_DATABASE=$out/$1.sqlite DATABASE_URL=sqlite:$out/$1.sqlite DSN=sqlite:$out/$1.sqlite
        unset DB_HOST DB_PORT DB_USERNAME ASK_USER
        return
    fi
    export DB_CONNECTION=pgsql DB_DATABASE=kept_$1 DB_HOST=$PGHOST DB_PORT=$PGPORT DB_USERNAME=$PGUSER ASK_USER=$PGUSER
    export DATABASE_URL="postgresql:///kept_$1?host=$PGHOST&user=$PGUSER&port=$PGPORT&sslmode=disable"
    export DSN="pgsql:host=$PGHOST;port=$PGPORT;dbname=kept_$1"
}
# serve <who> <port> <directory> <command..>: the requests, and the answers into $out.
serve() {
    local who=$1 port=$2 dir=$3 pid status=0
    shift 3
    use "$who"
    (cd "$dir" && exec env APP_ENV=production CACHE_STORE="$([[ $who == php ]] && echo array || echo memory)" \
        SERVER_HOST=127.0.0.1 SERVER_PORT="$port" "$@") > "$out/$who.log" 2>&1 &
    pid=$!
    for _ in {1..80}; do
        curl -qs --noproxy '*' --max-time 3 -o /dev/null "http://127.0.0.1:$port/api/none" && break
        kill -0 "$pid" 2>/dev/null || { tail -20 "$out/$who.log"; return 1; }
        sleep .25
    done
    timeout 600 php "$here/ask.php" "$port" "$DSN" "$out/$who.json" || status=$?
    kill -TERM "$pid"
    wait "$pid" 2>/dev/null || :
    return "$status"
}
failed=0
for round in sqlite pgsql sqlite-berlin pgsql-berlin; do
    if [[ $round == *berlin ]]; then
        sed -i "s#'timezone' => 'UTC'#'timezone' => 'Europe/Berlin'#" "$laravel/config/app.php"
        grep -q "'Europe/Berlin'" "$laravel/config/app.php"
    fi
    out=$work/answers/$round
    mkdir -p "$out"
    for who in php "${targets[@]}"; do
        if [[ $round == sqlite* ]]; then
            : > "$out/$who.sqlite"
        else
            "$pgbin/dropdb" --if-exists "kept_$who"
            "$pgbin/createdb" "kept_$who"
        fi
        (use "$who" && cd "$laravel" && php artisan migrate --force --quiet)
    done
    : > "$out/facts.sqlite"
    (
        export DB_CONNECTION=sqlite DB_DATABASE=$out/facts.sqlite CACHE_STORE=array
        unset DATABASE_URL DB_HOST DB_PORT
        cd "$laravel"
        php artisan migrate --force --quiet
        php "$ci_root/php/bin/cognate-facts" "$laravel" --work-dir "$out/facts" --out "$out/facts.json" --skip phpstan,lazy_loading
    )
    serve php 18501 "$laravel" php -S 127.0.0.1:18501 -t public public/index.php
    for target in "${targets[@]}"; do
        use php
        made=$work/made/$target
        rm -rf "$made" "$made-review"
        mkdir -p "$work/made"
        if [[ $target == rust ]]; then
            command=("$CARGO_TARGET_DIR/debug/cargo-cognate" generate)
            more=(--name kept-rust --cognate-path "$ci_root/crates/cognate")
        else
            command=("$CARGO_TARGET_DIR/debug/cargo-cognate-go" cognate-go generate)
            more=(--name kept-go --cognate-go-path "$ci_root/go")
        fi
        source=sqlite:$out/php.sqlite
        [[ $round == sqlite* ]] || source=pgsql:kept_php
        command+=("$laravel" --php-facts "$out/facts.json" --database "$source" "${more[@]}")
        "${command[@]}" --out "$made-review"
        # No route has a login: a person decides that anyone may send its input.
        jq '.decisions | .decisions |= map(if .unit | startswith("input:") then .answer = "anyone" | del(.middleware, .binds.middleware) else . end)' \
            "$made-review/cognate/review.json" > "$out/decisions.json"
        "${command[@]}" --out "$made" --decisions "$out/decisions.json"
        if [[ $target == rust ]]; then
            (cd "$made" && cargo build --bin kept-rust)
            serve rust 18502 "$made" "$CARGO_TARGET_DIR/debug/kept-rust"
        else
            (cd "$made" && go build -o "$work/kept-go" .)
            serve go 18503 "$made" "$work/kept-go"
        fi
        php "$here/compare.php" "$out/php.json" "$out/$target.json" "$round-$target" > "$out/$target.txt" || failed=1
        grep -A4 '^WRONG' "$out/$target.txt" | cut -c1-700 | head -200 || :
        grep '^501' "$out/$target.txt" | cut -c1-200 | head -60 || :
        grep '^BY' "$out/$target.txt"
        grep '^SCORE' "$out/$target.txt" || failed=1
    done
done
[[ $failed == 0 ]]
echo "An update leaves the same columns alone as PHP: ${targets[*]}."
