#!/usr/bin/env bash
# Generates every kind of app and compiles it: each database, PHP's session or the app's own, and PHP or a
# 501 where the code isn't translated. It needs no database server: the schema is the fixture's with
# another driver. The ones on SQLite are started too, without PHP behind them: an app that compiles may still
# stop while it starts. The app with a login has all of them; the others have no session, and bring services,
# queued jobs and the HTTP client. Needs php, composer and cargo, and go for that target.
# usage: build-generated.sh <rust|go> <empty directory>
set -euo pipefail
target=${1:?rust or go}
work=${2:?an empty directory}
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd -P)
cd "$repo"
case $target in rust | go) ;; *) echo "rust or go, not $target" >&2; exit 2 ;; esac

package=cargo-cognate
[ "$target" = rust ] || package=cargo-cognate-go
cargo build --locked -q -p "$package"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$repo/target}
tool=$CARGO_TARGET_DIR/debug/$package

failed=()
built=0
out=
APP_KEY="base64:$(head -c 32 /dev/urandom | base64)"
COGNATE_BRIDGE_SECRET=$(head -c 32 /dev/urandom | base64)
# starts: the app of $out makes its tables, answers a request, whatever it says, and still runs then.
starts() (
    pid=
    trap '[ -z "$pid" ] || kill "$pid" 2> /dev/null || true' EXIT
    export APP_KEY COGNATE_BRIDGE_SECRET APP_ENV=production APP_URL=http://localhost LOG_CHANNEL=stderr
    export COGNATE_BRIDGE_URL=http://127.0.0.1:9 COGNATE_BRIDGE_BOOT_CHECK=false
    export SERVER_HOST=127.0.0.1 SERVER_PORT=8620 CACHE_STORE=memory SESSION_DRIVER=file QUEUE_CONNECTION=database
    cd "$out"
    if [ "$target" = rust ]; then
        cargo build && program=$CARGO_TARGET_DIR/debug/generated-app || exit 1
    else
        program=$out/generated-app
        go build -o "$program" . || exit 1
    fi
    : > "$out.sqlite"
    export DATABASE_URL="sqlite://$out.sqlite"
    timeout 60 "$program" migrate --force || exit 1
    "$program" &
    pid=$!
    answer=000
    for _ in $(seq 1 50); do
        answer=$(curl -q -s --noproxy '*' -o /dev/null --max-time 10 -w '%{http_code}' http://127.0.0.1:8620/up || true)
        [ "$answer" = 000 ] || break
        kill -0 "$pid" 2> /dev/null || break
        sleep 0.2
    done
    echo "answered $answer"
    kill -0 "$pid" && [ "$answer" != 000 ]
    code=$?
    kill "$pid" 2> /dev/null
    wait "$pid" 2> /dev/null
    exit "$code"
)

# The fixtures' schemas are SQLite's: the types a migration gives the same columns elsewhere.
# shellcheck disable=SC2016
other_database='
  def key: .auto_increment == true or (.name | endswith("_id"));
  def pgsql: if .type == "integer" then (if key then "bigint" else "integer" end)
    else {varchar: "character varying(255)", datetime: "timestamp(0) without time zone"}[.type] // .type end;
  def mysql: if .type == "integer" then (if key then "bigint unsigned" else "int" end)
    else {varchar: "varchar(255)", datetime: "timestamp"}[.type] // .type end;
  .driver = $driver
  | if $driver == "sqlite" then . else
      .tables |= map(
        .name as $table
        | .columns |= map(.type = (if $driver == "pgsql" then pgsql else mysql end))
        | .indexes |= map(if .name | startswith("sqlite_") then .name = ([$table] + .columns + ["unique"] | join("_")) else . end))
      | if $driver == "pgsql" then . else
          .tables |= map(.mysql_collation = "utf8mb4_unicode_ci" | .indexes |= map(select(.primary != true)))
        end
    end
'

# build <app> <its directory> <its facts> <database> <php|501> [--session php]
build() {
    local app=$1 dir=$2 facts=$3 driver=$4 left=$5 name
    shift 5
    name="$app, $driver, --untranslated=$left${*:+, $*}"
    built=$((built + 1))
    out=$work/app-$built
    jq --arg driver "$driver" "$other_database" "crates/cognate-gen/tests/fixtures/$app/schema.json" > "$work/schema.json"
    local inputs=(generate "$dir" --php-facts "$facts" --schema "$work/schema.json" "--untranslated=$left" "$@" --name generated-app --out "$out")
    if case $target in
        rust)
            "$tool" "${inputs[@]}" --cognate-path "$repo/crates/cognate" > "$work/log" 2>&1 &&
                (cd "$out" && cargo check --all-targets) >> "$work/log" 2>&1
            ;;
        go)
            "$tool" cognate-go "${inputs[@]}" --cognate-go-path "$repo/go" > "$work/log" 2>&1 &&
                (cd "$out" && go vet ./...) >> "$work/log" 2>&1
            ;;
        esac && { [ "$driver" != sqlite ] || starts >> "$work/log" 2>&1; }; then
        echo "ok   $name$([ "$driver" != sqlite ] || echo ', starts') ($(grep -oE 'left to PHP: [0-9]+ routes' "$work/log" || echo 'nothing left to PHP'))"
    else
        echo "FAIL $name"
        tail -n 40 "$work/log" | cut -c1-400
        failed+=("$name")
    fi
}

mkdir "$work/login"
bash php/tests/login/app.sh "$work/login" > "$work/login.log" 2>&1 || { tail -n 40 "$work/login.log"; exit 1; }
for driver in sqlite pgsql mysql; do
    for left in php 501; do
        build lodge-app "$work/login/app" "$work/login/facts.json" "$driver" "$left"
        # The program has to answer the login itself: that code comes with no other app.
        if [ "$target" = go ]; then own=php/login.go; else own=src/http/handlers/door_controller.rs; fi
        grep -qE 'cognate_login|Remembered\[' "$out/$own" || failed+=("lodge-app, $driver, --untranslated=$left: no login of its own")
        build lodge-app "$work/login/app" "$work/login/facts.json" "$driver" "$left" --session php
        for app in courier-app handles-app services-app; do
            fixture=crates/cognate-gen/tests/fixtures/$app
            build "$app" "$fixture/app" "$fixture/php-facts.json" "$driver" "$left"
            # Its routes send jobs, so the start of the app checks their queue.
            if [ "$app $left" = "courier-app php" ]; then
                grep -rqs "the app can't send its jobs" "$out/src/app.rs" "$out/php/start_queue.go" || failed+=("$app, $driver: no queue checked at the start")
            fi
        done
    done
done
# A job without a limit of tries stays PHP's. Here no job is left for the generated app.
cp -r crates/cognate-gen/tests/fixtures/courier-app/app "$work/endless"
for job in "$work"/endless/app/Jobs/*.php; do
    sed -i -e '/ \$tries = /d' -e 's/^{$/{\n    public int $tries = 0;\n/' "$job"
    grep -q '^    public int \$tries = 0;$' "$job"
done
build courier-app "$work/endless" crates/cognate-gen/tests/fixtures/courier-app/php-facts.json sqlite php
# PHP may answer and no route is left to it: the facts don't have the router's order, or every route is the
# app's, with its own session. The code has sums past 64 bits that are PHP's errors.
flow=crates/cognate-gen/tests/fixtures/flow-app
cp -r "$flow/app" "$work/sums"
cat > "$work/sums/app/Http/Controllers/OwedController.php" << 'PHP'
<?php

namespace App\Http\Controllers;

use App\Models\Holder;
use App\Models\Permit;
use Illuminate\Http\JsonResponse;

class OwedController
{
    public function store(): JsonResponse
    {
        $n = Holder::query()->count();
        $owed = $this->same(-$n);
        $permit = Permit::query()->firstOrFail();
        $permit->uses += 1;
        $permit->save();

        return response()->json(['owed' => $owed]);
    }

    private function same(int $n): int
    {
        return $n;
    }
}
PHP
for order in null 0; do
    jq --argjson order "$order" '.laravel.routes = [{
        domain: null, method: "POST", uri: "owed", name: null, wheres: {}, defaults: [], order: $order,
        action: "App\\Http\\Controllers\\OwedController@store", path: "app/Http/Controllers/OwedController.php:11",
        middleware: ["web"], middleware_expanded: ["Cookie\\Middleware\\EncryptCookies",
            "Cookie\\Middleware\\AddQueuedCookiesToResponse", "Session\\Middleware\\StartSession",
            "View\\Middleware\\ShareErrorsFromSession", "Foundation\\Http\\Middleware\\PreventRequestForgery",
            "Routing\\Middleware\\SubstituteBindings"] | map("Illuminate\\" + .)
    }]' "$flow/php-facts.json" > "$work/owed.json"
    build flow-app "$work/sums" "$work/owed.json" pgsql php
    if [ "$target" = go ]; then own=handlers/owed_controller.go sums='php\.SavedSum\('; else own=src/http/handlers/owed_controller.rs sums='saved_sum\('; fi
    grep -qE "$sums" "$out/$own" || failed+=("flow-app, order $order: no sum past 64 bits")
done
echo "$built apps, ${#failed[@]} failed"
[ "$built" -eq 33 ] && [ ${#failed[@]} -eq 0 ]
