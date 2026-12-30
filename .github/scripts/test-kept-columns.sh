#!/usr/bin/env bash
# What an update leaves alone, beside Laravel PHP on SQLite and PostgreSQL: the application of
# .github/kept-columns answers the same requests over the same rows as PHP and as each target.
# A row may hold a value Eloquent finds equal to the one sent, written in another way: 2 for true,
# JSON text with other spaces, a time with a fraction. Triggers record the columns each update
# names: a column that didn't change isn't one, whatever another request wrote to it. An answer is PHP's (status, body, rows), or
# a 501 that changed no row. The application has a second connection with a database of its own,
# which the generated one doesn't set up: nothing is written before such a 501, in either. In the
# `handler` rounds the exception handler has a call the generator doesn't translate, and only times
# past the last one of year 9999 are asked for, and a query on the central connection after a write: a
# generated application without DB_CONNECTION may not know that connection by its name.
# A mass write answers how many rows it wrote itself, without those of a trigger or a foreign key.
# KEPT_TEST_TARGETS are the targets ("rust go").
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
# The connection a setting names (kept-columns/app/config/probe.php), without a name.
export KEPT_BLANK=
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
laravel=$work/laravel
composer create-project --no-interaction --no-progress --no-scripts --prefer-dist laravel/laravel "$laravel" '^13.0'
# KEPT_LARAVEL: another release than the newest one. A generated application answers as its own Laravel.
[[ -z ${KEPT_LARAVEL:-} ]] || (cd "$laravel" && composer require --no-interaction --no-progress --no-scripts --quiet \
    --with-all-dependencies "laravel/framework:$KEPT_LARAVEL")
(cd "$laravel" && composer show --no-interaction laravel/framework | grep '^versions')
rm -f "$laravel/.env"
cp -a "$here/app/." "$laravel/"
cp "$here/bootstrap.php" "$laravel/bootstrap/app.php"
sed -i "/^    'connections' => \[\$/r $here/reporting.txt" "$laravel/config/database.php"
grep -q "REPORTING_DATABASE" "$laravel/config/database.php"
mkdir -p "$laravel"/storage/framework/{sessions,views,cache/data} "$laravel/storage/logs" "$laravel/bootstrap/cache"
(cd "$laravel" && composer dump-autoload --quiet --no-scripts)
DB_CONNECTION=sqlite DB_DATABASE=:memory: php "$here/connections.php" "$laravel"
(cd "$ci_root" && cargo build --locked -p cargo-cognate -p cargo-cognate-go)
# use <who>: the database of PHP or of a target in this round.
use() {
    if [[ $round == sqlite* ]]; then
        export DB_CONNECTION=sqlite DB_DATABASE=$out/$1.sqlite DATABASE_URL=sqlite:$out/$1.sqlite DSN=sqlite:$out/$1.sqlite
        export REPORTING_DATABASE=$out/$1-reporting.sqlite ASK_REPORTING=sqlite:$out/$1-reporting.sqlite
        unset DB_HOST DB_PORT DB_USERNAME ASK_USER
        return
    fi
    export DB_CONNECTION=pgsql DB_DATABASE=kept_$1 DB_HOST=$PGHOST DB_PORT=$PGPORT DB_USERNAME=$PGUSER ASK_USER=$PGUSER
    export DATABASE_URL="postgresql:///kept_$1?host=$PGHOST&user=$PGUSER&port=$PGPORT&sslmode=disable"
    export DSN="pgsql:host=$PGHOST;port=$PGPORT;dbname=kept_$1"
    export REPORTING_DATABASE=kept_$1_reporting ASK_REPORTING="${DSN}_reporting"
}
# serve <who> <port> <directory> <command..>: the requests, and the answers into $out.
serve() {
    local who=$1 port=$2 dir=$3 pid status=0
    shift 3
    use "$who"
    local without=()
    [[ $round != *handler || $who == php ]] || without=(-u DB_CONNECTION)
    (cd "$dir" && exec env "${without[@]}" APP_ENV=production CACHE_STORE="$([[ $who == php ]] && echo array || echo memory)" \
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
for round in ${KEPT_ROUNDS:-sqlite pgsql sqlite-handler pgsql-handler sqlite-berlin pgsql-berlin}; do
    cp "$here/bootstrap.php" "$laravel/bootstrap/app.php"
    export ASK_PART=
    if [[ $round == *handler ]]; then
        sed -i 's#^    ->withExceptions(.*#&\n        $exceptions->respond(fn ($response) => $response);#' "$laravel/bootstrap/app.php"
        grep -q 'exceptions->respond' "$laravel/bootstrap/app.php"
        ASK_PART=late
    fi
    if [[ $round == *berlin ]]; then
        sed -i "s#'timezone' => 'UTC'#'timezone' => 'Europe/Berlin'#" "$laravel/config/app.php"
        grep -q "'Europe/Berlin'" "$laravel/config/app.php"
    fi
    out=$work/answers/$round
    mkdir -p "$out"
    for who in php "${targets[@]}"; do
        if [[ $round == sqlite* ]]; then
            : > "$out/$who.sqlite"
            : > "$out/$who-reporting.sqlite"
        else
            for name in "kept_$who" "kept_${who}_reporting"; do
                "$pgbin/dropdb" --if-exists "$name"
                "$pgbin/createdb" "$name"
            done
        fi
        (use "$who" && cd "$laravel" && php artisan migrate --force --quiet \
            && DB_DATABASE=$REPORTING_DATABASE php artisan migrate --force --quiet)
    done
    : > "$out/facts.sqlite"
    (
        export DB_CONNECTION=sqlite DB_DATABASE=$out/facts.sqlite REPORTING_DATABASE=$out/facts.sqlite CACHE_STORE=array
        unset DATABASE_URL DB_HOST DB_PORT
        cd "$laravel"
        php artisan migrate --force --quiet
        php "$ci_root/php/bin/cognate-facts" "$laravel" --work-dir "$out/facts" --out "$out/facts.json" --skip phpstan,lazy_loading
    )
    serve php 18501 "$laravel" php -S 127.0.0.1:18501 -t public public/index.php
    # A connection PHP can't open either would compare nothing: SQLite's needs a host that isn't null.
    [[ $round == *handler ]] || jq -e '[.[] | select(.case | test("^(GET tides |POST tides/(change|both|together) )")) | .code]
        | length == 10 and all(. == 200)' "$out/php.json" > /dev/null || { echo "WRONG $round: PHP on the second connection"; failed=1; }
    # Laravel 13.50 opens a rule's `*` in the order the items were sent, an older one the lists last. PHP
    # answers so in this very case, or the comparison below says nothing of it.
    order='["words.0","words.1","words.2"]' kept='[["0","long"],["1",["x"]],["2","longer"]]'
    (cd "$laravel" && php -r 'require "vendor/autoload.php"; exit(version_compare(Illuminate\Foundation\Application::VERSION, "13.50.0", ">=") ? 0 : 1);') \
        || order='["words.0","words.2","words.1"]' kept='[["0","long"],["2","longer"],["1",["x"]]]'
    [[ $round == *handler ]] || jq -e --argjson order "$order" --argjson kept "$kept" '
        def sent($path): .[] | select(.case == "POST releases/\($path) {\"words\":[\"long\",[\"x\"],\"longer\"]}") | .body | split("\n")[0] | fromjson;
        (sent("words") | .errors | keys_unsorted) == $order
            and (sent("lists") | .words | to_entries | map([(.key | tostring), .value])) == $kept' "$out/php.json" > /dev/null \
        || { echo "WRONG $round: PHP's order of a list's items"; failed=1; }
    for target in "${targets[@]}"; do
        use php
        made=$work/made/$target
        rm -rf "$made" "$made-review"
        mkdir -p "$work/made"
        if [[ $target == rust ]]; then
            command=("$CARGO_TARGET_DIR/debug/cargo-cognate" generate)
            more=(--untranslated 501 --name kept-rust --cognate-path "$ci_root/crates/cognate")
        else
            command=("$CARGO_TARGET_DIR/debug/cargo-cognate-go" cognate-go generate)
            more=(--untranslated 501 --name kept-go --cognate-go-path "$ci_root/go")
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
        # Each of these is answered, whatever the release says.
        [[ $round == *handler ]] || jq -e '[.[] | select(.case | test("^(GET (releases|told)/|POST releases/(words|lists) )")) | .code]
            | length == 19 and all(. != 501)' "$out/$target.json" > /dev/null || { echo "WRONG $round-$target: a missing model or a list's rules"; failed=1; }
        # What fails in PHP too is an error, not a 501, with or without the handler.
        jq -e '[.[] | select(.case | startswith("GET lanterns/3/iso ")) | .code] == [500]' "$out/$target.json" > /dev/null \
            || { echo "WRONG $round-$target: an error of the action isn't a 500"; failed=1; }
        # The central connection has its name in every other round.
        [[ $round == *handler ]] || jq -e '[.[] | select(.case | startswith("POST coves ")) | .code] == [200, 200]' "$out/$target.json" > /dev/null \
            || { echo "WRONG $round-$target: the central connection"; failed=1; }
        # Both numbers of rows are the write's own: neither target may refuse these.
        [[ $round == *handler ]] || jq -e '[.[] | select(.case | startswith("POST moorings/")) | .code] == [200, 200, 200, 200, 200, 200, 200, 200, 200]' "$out/$target.json" > /dev/null \
            || { echo "WRONG $round-$target: the number of rows of a mass write"; failed=1; }
        # Only what stays on the default connection is answered: three writes, and its own name.
        [[ $round == *handler ]] || jq -e --arg default "GET tides/${round%%-*} " \
            '[.[] | select((.case | contains("tides")) and .code != 501)]
             | length == 4 and all(.code == 200 and (.case == $default or (.case | startswith("POST tides/here "))))' \
            "$out/$target.json" > /dev/null || { echo "WRONG $round-$target: the second connection"; failed=1; }
    done
done
[[ $failed == 0 ]]
echo "An update leaves the same columns alone as PHP: ${targets[*]}."
