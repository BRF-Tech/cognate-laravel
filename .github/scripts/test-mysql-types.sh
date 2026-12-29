#!/usr/bin/env bash
# Every column type a model can have on MySQL 8.4, beside Laravel PHP: the small applications of
# .github/mysql-types answer the same requests over the same rows as PHP and as each target.
# `changes` asks about the columns an update leaves alone, on SQLite too, and `queries` what the
# server compares, orders and locks: each of its routes answers as PHP at least once. `stores`
# keeps its cache and its jobs in the database: PHP's table for the cache, and the jobs that
# each side's own worker runs after the request.
# An answer is PHP's (status, body, rows), or a 501 that changed no row.
# `queries` has a second round, `named`, where some of its models say `$connection = 'mysql'` and the
# ones they are related to don't: PHP answers the same, and no other request is a 501.
# After `secrets`, the generator reads config/database.php with one setting left out or changed: it
# writes an application where PHP's session is the one Laravel's own file opens, and stops elsewhere.
# MYSQL_BASEDIR is a MySQL 8.4 installation, MYSQL_TEST_ROOT a short and empty parent directory,
# MYSQL_TEST_TARGETS the targets ("rust go"), MYSQL_TYPE_APPS the applications (all of them) and
# LARAVEL_SKELETON an installed laravel/laravel to use instead of a new one.
set +x
set -euo pipefail
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd -P)
: "${MYSQL_TEST_ROOT:?set an empty test parent on the build volume}" "${MYSQL_BASEDIR:?set the MySQL 8.4 installation prefix}"
here=$repo/.github/mysql-types
read -ra targets <<< "${MYSQL_TEST_TARGETS:-rust go}"
read -ra apps <<< "${MYSQL_TYPE_APPS:-queries stores changes integers times numbers keys secrets}"
for target in "${targets[@]}"; do [[ $target == rust || $target == go ]]; done
for app in "${apps[@]}"; do [[ -d $here/$app/app ]]; done
unset MYSQL_PWD MYSQL_HOST MYSQL_TCP_PORT MYSQL_UNIX_PORT DATABASE_URL DB_URL DB_SOCKET DB_READ_HOSTS DB_WRITE_URL DB_TIMEZONE
export PATH="$MYSQL_BASEDIR/bin:$MYSQL_BASEDIR/sbin:$PATH"
work=$(mktemp -d "$MYSQL_TEST_ROOT/types.XXXXXXXX")
server=$work/server
mkdir "$server" "$work/answers"
runner=()
if [[ $EUID -eq 0 ]]; then
    chmod 711 "$work"
    chown nobody:nogroup "$server"
    runner=(setpriv --reuid=nobody --regid=nogroup --clear-groups)
fi
pids=()
stop() {
    for p in "${pids[@]}"; do kill -TERM "$p" 2>/dev/null || :; done
    for p in "${pids[@]}"; do wait "$p" 2>/dev/null || :; done
    pids=()
}
trap stop EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
args=(--no-defaults --basedir="$MYSQL_BASEDIR" --datadir="$server/data" --tmpdir="$server" --socket="$server/s.sock"
    --pid-file="$server/s.pid" --log-error="$server/errors.log" --mysqlx=OFF --skip-log-bin
    --secure-file-priv=NULL --innodb-buffer-pool-size=64M --innodb-redo-log-capacity=32M
    --innodb-flush-log-at-trx-commit=0)
timeout 120 "${runner[@]}" mysqld "${args[@]}" --initialize-insecure
"${runner[@]}" mysqld "${args[@]}" --bind-address=127.0.0.1 --port=33307 > /dev/null 2>&1 &
pids+=($!)
root() { mysql --no-defaults --no-login-paths --socket="$server/s.sock" --protocol=socket -uroot "$@"; }
for _ in {1..60}; do root -e 'SELECT 1' > /dev/null 2>&1 && break; sleep 1; done
root -BNe "SELECT CONCAT('MySQL ', VERSION())"
export DB_USERNAME=types DB_HOST=127.0.0.1 DB_CONNECTION=mysql
DB_PASSWORD=$(openssl rand -hex 24)
APP_KEY="base64:$(openssl rand -base64 32)"
COGNATE_BRIDGE_SECRET=$(openssl rand -hex 32)
export DB_PASSWORD APP_KEY COGNATE_BRIDGE_SECRET COGNATE_BRIDGE_URL=http://127.0.0.1:9 COGNATE_BRIDGE_BOOT_CHECK=false
export APP_DEBUG=false APP_NAME=Laravel APP_URL=http://localhost QUEUE_CONNECTION=sync LOG_CHANNEL=null SESSION_DRIVER=file CACHE_PREFIX=tide_
root <<< "CREATE USER 'types'@'%' IDENTIFIED BY '$DB_PASSWORD'; GRANT ALL ON \`types\\_%\`.* TO 'types'@'%';"
databases() {
    for who in php rust go; do
        echo "DROP DATABASE IF EXISTS types_$who; CREATE DATABASE types_$who CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;"
    done | root
}
# use <who>: the database of PHP or of a target, on the server or in a SQLite file.
use() {
    if [[ $on == sqlite ]]; then
        export DB_CONNECTION=sqlite DB_DATABASE=$out/$1.sqlite DATABASE_URL=sqlite:$out/$1.sqlite DSN=sqlite:$out/$1.sqlite
        unset DB_PORT ASK_USER ASK_PASSWORD
        return
    fi
    unset DATABASE_URL
    export DB_CONNECTION=mysql ASK_USER=$DB_USERNAME ASK_PASSWORD=$DB_PASSWORD
    export DB_DATABASE=types_$1 DB_PORT=33307 DSN="mysql:host=127.0.0.1;port=33307;dbname=types_$1;charset=utf8mb4"
}
skeleton=${LARAVEL_SKELETON:-}
if [[ -z $skeleton ]]; then
    skeleton=$work/skeleton
    composer create-project --no-interaction --no-progress --no-scripts --prefer-dist laravel/laravel "$skeleton" '^13.0'
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
bin=${COGNATE_BIN:-}
if [[ -z $bin ]]; then
    bin=$CARGO_TARGET_DIR/debug
    (cd "$repo" && cargo build --locked -p cargo-cognate -p cargo-cognate-go)
fi
# serve <who> <port> <directory> <command..>: the requests, and the answers into $out.
serve() {
    local who=$1 port=$2 dir=$3 pid
    shift 3
    use "$who"
    # Laravel Go has no translated cache.
    local store=memory runs=("$@")
    [[ $who != php ]] || { store=array runs=(php artisan); }
    [[ $app != stores || $who == go ]] || store=database
    (cd "$dir" && exec env APP_ENV=production CACHE_STORE="$store" \
        SERVER_HOST=127.0.0.1 SERVER_PORT="$port" "$@") > "$out/$who.log" 2>&1 &
    pid=$!
    pids+=("$pid")
    for _ in {1..80}; do
        curl -qs --noproxy '*' --max-time 3 -o /dev/null "http://127.0.0.1:$port/api/none" && break
        kill -0 "$pid" 2>/dev/null || { tail -20 "$out/$who.log"; return 1; }
        sleep .25
    done
    (cd "$dir" && APP_ENV=production CACHE_STORE="$store" ASK_WORK="${runs[*]} queue:work --stop-when-empty" \
        timeout 1500 php "$here/$app/ask.php" "$port" "$DSN" "$out/$who.json")
    kill -TERM "$pid"
    wait "$pid" 2>/dev/null || :
}
# queue_tables <who> <directory> <program>: the tables of the target's own queue and its cache, as its migrations
# make them in an empty database, beside the application's.
queue_tables() {
    root -e 'DROP DATABASE IF EXISTS types_empty; CREATE DATABASE types_empty CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci'
    (use empty && cd "$2" && CACHE_STORE=memory timeout 120 "$3" migrate --force)
    local t own=cognate_
    [[ $1 != go ]] || own=cognate_go_
    for t in jobs failed_jobs job_batches job_batch_jobs cache cache_locks; do root -e "CREATE TABLE IF NOT EXISTS types_$1.$own$t LIKE types_empty.$own$t"; done
}
# settings <command..>: PHP's session for each config/database.php of settings.php, and what the
# generator makes of the same file. The server's own sql_mode is an empty one meanwhile.
settings() {
    # Each target has its own directory: PHP loads every file in it, so the application generated for
    # the first target would run as the second one's configuration.
    local name read rest at=$out/settings-$target key
    root -e "SET GLOBAL sql_mode = ''"
    (use php && php "$here/settings.php" "$laravel" "$at") > "$out/settings.txt"
    root -e 'SET GLOBAL sql_mode = DEFAULT'
    cat "$out/settings.txt"
    [[ $(grep -c '^SETTING [^ ]* same ' "$out/settings.txt") == 13 && $(wc -l < "$out/settings.txt") == 24 ]] || failed=1
    cp "$laravel/config/database.php" "$out/database.php"
    # The same facts for every variant of the file: without the hashes, which stop the generators at a changed one.
    cp "$out/facts.json" "$out/facts-hashed.json"
    jq 'del(.sources)' "$out/facts-hashed.json" > "$out/facts.json"
    while read -r _ name read rest; do
        rm -f "$laravel/config/database.php"
        cp "$here/bootstrap.php" "$laravel/bootstrap/app.php"
        [[ ! -f $at/$name/database.php ]] || cp "$at/$name/database.php" "$laravel/config/"
        [[ $name != unmerged ]] || sed -i 's/->create();/->create()->dontMergeFrameworkConfiguration();/' "$laravel/bootstrap/app.php"
        key=${name%%-*}
        [[ $name != unmerged ]] || key=strict
        if (use php && "$@" --out "$at/$name/made") > "$at/$name.log" 2>&1 < /dev/null; then
            [[ $read == same ]] || { echo "WRONG setting $name: generated, and PHP's session is another"; failed=1; }
        elif [[ $read == same ]] || ! grep -qE "config/database.php setting: connections\.mysql\.$key[a-z_]*\. .+" "$at/$name.log"; then
            echo "WRONG setting $name: PHP's session is the $read one"
            tail -n 3 "$at/$name.log"
            failed=1
        fi
    done < "$out/settings.txt"
    cp "$out/facts-hashed.json" "$out/facts.json"
    cp "$out/database.php" "$laravel/config/database.php"
    cp "$here/bootstrap.php" "$laravel/bootstrap/app.php"
}
one_app() {
    # The application's zone and the one its MySQL session has.
    # One round is one of these, or the application on SQLite.
    zones=(utc)
    case $app in times) zones=(utc berlin session) ;; numbers) zones=(utc berlin sao-paulo) ;; stores) zones=(utc blank) ;; queries) zones=(utc named) ;; changes) zones=(utc sqlite sqlite-berlin) ;; esac
    export QUEUE_CONNECTION=sync
    [[ $app != stores ]] || export QUEUE_CONNECTION=database
    laravel=$work/$app
    cp -a "$skeleton" "$laravel"
    rm -f "$laravel/.env"
    cp -a "$here/$app/app/." "$laravel/"
    cp "$here/bootstrap.php" "$laravel/bootstrap/app.php"
    mkdir -p "$laravel"/storage/framework/{sessions,views,cache/data} "$laravel/storage/logs" "$laravel/bootstrap/cache"
    (cd "$laravel" && composer dump-autoload --quiet --no-scripts)
    databases
    on=mysql
    for who in php "${targets[@]}"; do (use "$who" && cd "$laravel" && php artisan migrate --force --quiet); done
    for zone in "${zones[@]}"; do
        case $zone in
        berlin | sqlite-berlin) sed -i "s#'timezone' => 'UTC'#'timezone' => 'Europe/Berlin'#" "$laravel/config/app.php" ;;
        # Its clocks skip midnight at the start of summer time.
        sao-paulo) sed -i "s#'timezone' => '[^']*'#'timezone' => 'America/Sao_Paulo'#" "$laravel/config/app.php" ;;
        session) sed -i "0,/'driver' => 'mysql',/s##'driver' => 'mysql', 'timezone' => '+00:00',#" "$laravel/config/database.php" ;;
        esac
        [[ $zone != named ]] || for model in Boat Hand Fare Guest; do
            sed -i "0,/^{\$/s//{\n    protected \\\$connection = 'mysql';\n/" "$laravel/app/Models/$model.php"
            grep -q "^    protected \$connection = 'mysql';" "$laravel/app/Models/$model.php"
        done
        # The queue's, the cache's and the session's connection without a name.
        [[ $zone != blank ]] || export DB_QUEUE_CONNECTION= DB_QUEUE_FAILED_CONNECTION= DB_CACHE_CONNECTION= DB_CACHE_LOCK_CONNECTION= SESSION_CONNECTION=
        [[ $zone != *berlin ]] || grep -q "'Europe/Berlin'" "$laravel/config/app.php"
        [[ $zone != sao-paulo ]] || grep -q "'America/Sao_Paulo'" "$laravel/config/app.php"
        [[ $zone != session ]] || grep -q "'timezone' => '+00:00'" "$laravel/config/database.php"
        out=$work/answers/$app-$zone
        mkdir "$out"
        on=mysql
        source=mysql:types_php
        if [[ $zone == sqlite* ]]; then
            on=sqlite
            source=sqlite:$out/php.sqlite
            for who in php "${targets[@]}"; do
                : > "$out/$who.sqlite"
                (use "$who" && cd "$laravel" && php artisan migrate --force --quiet)
            done
        fi
        sqlite=$out/facts.sqlite
        : > "$sqlite"
        (
            export DB_CONNECTION=sqlite DB_DATABASE=$sqlite CACHE_STORE=array
            unset DB_PORT
            cd "$laravel"
            php artisan migrate --force --quiet
            php "$repo/php/bin/cognate-facts" "$laravel" --work-dir "$out/facts" --out "$out/facts.json" --skip phpstan,lazy_loading
        )
        serve php 18501 "$laravel" php -S 127.0.0.1:18501 -t public public/index.php
        if [[ $app == queries ]]; then
            # What PHP answers a number compared with text, by statement.
            jq -r '.[] | select(.case | test("^POST (tagged/|guests/leave)"))
                | "PHP \(.code) \(.case) body=\(.body[0:60] | gsub("\\s+"; " ")) guests=\(.rows | fromjson | .guests | length)"' "$out/php.json"
        fi
        for target in "${targets[@]}"; do
            use php
            made=$work/made/$target
            rm -rf "$made" "$made-review"
            mkdir -p "$work/made"
            if [[ $target == rust ]]; then
                command=("$bin/cargo-cognate" generate)
                more=(--untranslated 501 --name types-rust --cognate-path "$repo/crates/cognate")
            else
                command=("$bin/cargo-cognate-go" cognate-go generate)
                more=(--untranslated 501 --name types-go --cognate-go-path "$repo/go")
            fi
            command+=("$laravel" --php-facts "$out/facts.json" --database "$source" "${more[@]}")
            "${command[@]}" --out "$made-review"
            # No route has a login: a person decides that anyone may send its input.
            jq '.decisions | .decisions |= map(if .unit | startswith("input:") then .answer = "anyone" | del(.middleware, .binds.middleware) else . end)' \
                "$made-review/cognate/review.json" > "$out/decisions.json"
            "${command[@]}" --out "$made" --decisions "$out/decisions.json"
            jq -r --arg at "$app-$zone-$target" '.units[] | select(.kind == "handler") | .id as $id | .gaps[]? | "GAP \($at) \($id): \(.construct) \(.evidence // "")"' \
                "$made/cognate/report.json" | sort | uniq -c
            if [[ $app == changes ]]; then
                # A redirect whose status the code computes goes to PHP, and only that route.
                jq -e '[.units[] | select(.kind == "route" and .status == "forwarded") | .id] | length == 1 and (.[0] | endswith("moved/computed"))' \
                    "$made/cognate/report.json"
            fi
            if [[ $target == rust ]]; then
                (cd "$made" && cargo build --bin types-rust)
                [[ $app != stores ]] || queue_tables rust "$made" "$CARGO_TARGET_DIR/debug/types-rust"
                serve rust 18502 "$made" "$CARGO_TARGET_DIR/debug/types-rust"
            else
                (cd "$made" && go build -o "$work/types-go" .)
                [[ $app != stores ]] || queue_tables go "$made" "$work/types-go"
                serve go 18503 "$made" "$work/types-go"
            fi
            php "$here/compare.php" "$out/php.json" "$out/$target.json" "$app-$zone-$target" > "$out/$target.txt" || failed=1
            grep -A4 '^WRONG' "$out/$target.txt" | head -80 || :
            grep '^BY' "$out/$target.txt"
            grep '^SCORE' "$out/$target.txt" || failed=1
            # `kept`: a value that may be a number, held in a variable, is refused by name, and so is
            # a write of a model with an event of its own, and a variable a loop or a list leaves a value in.
            # A plain `where()` with a field of decoded JSON is refused by name (checked below).
            # A method of the controller that declares no return type and returns rows is refused by name.
            except='(kept/|moored/name |moored/listed |helpedrows )'
            [[ $app$target != storesgo ]] || except=cached/
            # A query on a relation whose keys are text isn't translated for Laravel Go.
            [[ $app$target != queriesgo ]] || except="($except|tagged/flag/|tagged/strike)"
            if [[ $app == queries ]] && ! jq -e '
                def gaps($name): [.units[] | select(.id == "handler:App\\Http\\Controllers\\" + $name) | .gaps[]?.construct];
                gaps("MooringController@claimedName") == ["MySQL query of a text column with a value that may be a number"]
                and gaps("MooringController@listed") == ["call of `MooringController::among()`, not translated"]
                and gaps("ReadController@helpedRows") == ["call of `ReadController::gradedRows()`, not translated"]' "$made/cognate/report.json" > /dev/null; then
                echo "moored/name, moored/listed or helpedrows is refused by another name on $target"
                failed=1
            fi
            if [[ $zone == named ]]; then
                for asked in php "$target"; do
                    jq 'map(if .code == 501 then {case, code} else . end)' "$work/answers/queries-utc/$asked.json" > "$out/$asked.utc"
                    jq 'map(if .code == 501 then {case, code} else . end)' "$out/$asked.json" > "$out/$asked.named"
                    cmp "$out/$asked.utc" "$out/$asked.named" || { echo "WRONG the connection's name changes an answer of $asked"; failed=1; }
                done
            fi
            [[ $app != secrets ]] || settings "${command[@]}"
            if [[ $app == queries || $app == stores ]] && grep '^BY.*NEVER-PHP' "$out/$target.txt" | grep -vE " $except"; then
                grep '^501' "$out/$target.txt" | cut -c1-330 | sort -u -k3,3 | head -40
                failed=1
            fi
        done
    done
}
# An application that doesn't build is a failure of its own: the others still answer.
broken=()
for app in "${apps[@]}"; do
    set +e
    (
        set -e
        pids=() failed=0
        trap stop EXIT
        one_app
        [[ $failed == 0 ]]
    )
    [[ $? == 0 ]] || broken+=("$app")
    set -e
done
if [[ ${#broken[@]} != 0 ]]; then
    echo "FAILED: ${broken[*]} on ${targets[*]}"
    exit 1
fi
echo "Every column type answers as PHP or says 501: ${apps[*]} on ${targets[*]}."
