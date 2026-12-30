#!/usr/bin/env bash
# A generated application on the database PHP made and uses, on SQLite, PostgreSQL and MySQL 8.4.
# The application of .github/php-database has a route that sends a job on the `database` queue. After each
# step PHP's tables hold what they held: their columns, their rows and PHP's rows of `migrations`.
#   - without its own tables the app doesn't start, and says which command makes them;
#   - `migrate --force` adds those tables, and only them; a second one has nothing to do, and ends at once;
#   - a `migrate` that can't take its lock doesn't run, and one that loses it stops;
#   - the app starts, and a job a request sends runs once;
#   - `migrate:fresh --force` refuses, before and after `migrate`, and still works on a database of the app's own;
#   - with some of PHP's tables gone `migrate` names them and writes nothing;
#   - PHP's migrate, migrate:status and migrate:rollback work beside the app's rows of `migrations`;
#   - the queue's tables aren't taken for PHP's when the app is generated again.
# `both` is the Rust and the Go application on one database, beside PHP, with their queues in it and in Redis:
#   - each makes its own tables, whichever comes first, also when both migrate at once;
#   - neither one's worker, nor PHP's, runs or loses a job another side sent, and each job runs once;
#   - queue:failed, queue:retry, queue:flush, queue:clear and queue:restart reach their own side's jobs only;
#   - with the .env a new Laravel application has (SESSION_DRIVER, CACHE_STORE and QUEUE_CONNECTION on the
#     database) both serve, work and clear their caches, and PHP's sessions, cache and locks stay as they were.
# PHP_DATABASE_TARGETS are the targets ("rust go both"), MYSQL_BASEDIR a MySQL 8.4 installation. `both` needs
# redis-server.
source "$(dirname "${BASH_SOURCE[0]}")/test-postgres.sh"
: "${MYSQL_BASEDIR:?set the MySQL 8.4 installation prefix}"
export PATH="$MYSQL_BASEDIR/bin:$PATH"
unset MYSQL_PWD MYSQL_HOST MYSQL_TCP_PORT MYSQL_UNIX_PORT DB_URL DB_SOCKET DB_TIMEZONE
here=$ci_root/.github/php-database
read -ra targets <<< "${PHP_DATABASE_TARGETS:-rust go both}"
for target in "${targets[@]}"; do [[ $target == rust || $target == go || $target == both ]]; done
start_test_postgres driver
work=$(mktemp -d "$RUNNER_TEMP/db.XXXXXXXX")
server=$work/mysql
mkdir "$server"
runner=()
if [[ $EUID -eq 0 ]]; then
    chmod 711 "$work"
    chown nobody:nogroup "$server"
    runner=(setpriv --reuid=nobody --regid=nogroup --clear-groups)
fi
mysql_pid= app_pid= redis_pid=
declare -A side_pids=()
stop_all() {
    local status=$?
    local pid
    for pid in $app_pid $redis_pid ${side_pids[*]}; do kill -TERM "$pid" 2>/dev/null || :; done
    if [[ -n $mysql_pid ]]; then
        kill -TERM "$mysql_pid" 2>/dev/null || :
        wait "$mysql_pid" 2>/dev/null || :
    fi
    (exit "$status")
    stop_test_postgres
}
trap stop_all EXIT
args=(--no-defaults --basedir="$MYSQL_BASEDIR" --datadir="$server/data" --tmpdir="$server" --socket="$server/s.sock"
    --pid-file="$server/s.pid" --log-error="$server/errors.log" --mysqlx=OFF --skip-log-bin
    --secure-file-priv=NULL --innodb-buffer-pool-size=64M --innodb-redo-log-capacity=32M
    --innodb-flush-log-at-trx-commit=0)
timeout 120 "${runner[@]}" "$MYSQL_BASEDIR/bin/mysqld" "${args[@]}" --initialize-insecure
"${runner[@]}" "$MYSQL_BASEDIR/bin/mysqld" "${args[@]}" --bind-address=127.0.0.1 --port=33308 > /dev/null 2>&1 &
mysql_pid=$!
root() { "$MYSQL_BASEDIR/bin/mysql" --no-defaults --no-login-paths --socket="$server/s.sock" --protocol=socket -uroot "$@"; }
for _ in {1..60}; do root -e 'SELECT 1' > /dev/null 2>&1 && break; sleep 1; done
mysql_password=$(openssl rand -hex 24)
root <<< "CREATE USER 'kept'@'%' IDENTIFIED BY '$mysql_password'; GRANT ALL ON \`kept\\_%\`.* TO 'kept'@'%';"

APP_KEY="base64:$(openssl rand -base64 32)"
COGNATE_BRIDGE_SECRET=$(openssl rand -hex 32)
export APP_KEY COGNATE_BRIDGE_SECRET COGNATE_BRIDGE_URL=http://127.0.0.1:9 COGNATE_BRIDGE_BOOT_CHECK=false
export APP_ENV=production APP_DEBUG=false APP_NAME=Laravel APP_URL=http://localhost QUEUE_CONNECTION=database
export LOG_CHANNEL=stderr SESSION_DRIVER=file
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
laravel=$work/laravel
composer create-project --no-interaction --no-progress --no-scripts --prefer-dist laravel/laravel "$laravel" '^13.0'
rm -f "$laravel/.env"
cp -a "$here/app/." "$laravel/"
cp "$ci_root/.github/kept-columns/bootstrap.php" "$laravel/bootstrap/app.php"
# With Laravel's default, DEFERRED, PHP's worker reads its jobs and then writes in one transaction. SQLite doesn't wait
# for another writer there: "database is locked", and a job that was running stays reserved until retry_after. Two
# workers of PHP's own do the same to each other.
sed -i "s/'transaction_mode' => 'DEFERRED'/'transaction_mode' => 'IMMEDIATE'/" "$laravel/config/database.php"
grep -q "'transaction_mode' => 'IMMEDIATE'" "$laravel/config/database.php"
mkdir -p "$laravel"/storage/framework/{sessions,views,cache/data} "$laravel/storage/logs" "$laravel/bootstrap/cache"
(cd "$laravel" && composer dump-autoload --quiet --no-scripts)
(cd "$ci_root" && cargo build --locked -p cargo-cognate -p cargo-cognate-go)

# use <name>: a database of this round.
use() {
    unset DATABASE_URL DB_HOST DB_PORT DB_USERNAME DB_PASSWORD ASK_USER ASK_PASSWORD
    export DB_CONNECTION=$on DB_DATABASE=kept_$1
    case $on in
    sqlite)
        export DB_DATABASE=$out/$1.sqlite DSN=sqlite:$out/$1.sqlite DATABASE_URL=sqlite:$out/$1.sqlite
        ;;
    pgsql)
        export DB_HOST=$PGHOST DB_PORT=$PGPORT DB_USERNAME=$PGUSER ASK_USER=$PGUSER
        export DATABASE_URL="postgresql:///kept_$1?host=$PGHOST&user=$PGUSER&port=$PGPORT&sslmode=disable"
        export DSN="pgsql:host=$PGHOST;port=$PGPORT;dbname=kept_$1"
        ;;
    mysql)
        export DB_HOST=127.0.0.1 DB_PORT=33308 DB_USERNAME=kept DB_PASSWORD=$mysql_password
        export ASK_USER=kept ASK_PASSWORD=$mysql_password DSN="mysql:host=127.0.0.1;port=33308;dbname=kept_$1;charset=utf8mb4"
        ;;
    esac
}
# create <name>: an empty one, and use it.
create() {
    use "$1"
    case $on in
    sqlite) : > "$DB_DATABASE" ;;
    pgsql) "$pgbin/dropdb" --if-exists "$DB_DATABASE" && "$pgbin/createdb" "$DB_DATABASE" ;;
    mysql) root -e "DROP DATABASE IF EXISTS $DB_DATABASE; CREATE DATABASE $DB_DATABASE CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci" ;;
    esac
}
ask() { php "$here/ask.php" "$DSN" "$1"; }
artisan() { (cd "$laravel" && CACHE_STORE=array php artisan "$@"); }
# app <arguments..>: a command of the generated app, its output into $out/said.
app() { (cd "$made" && CACHE_STORE=memory timeout 120 "$program" "$@") > "$out/said" 2>&1 < /dev/null; }
wrong() {
    echo "WRONG $on-$target: $1"
    [[ ! -s $out/said ]] || tail -n 12 "$out/said" | cut -c1-600
    failed=1
}
said() { grep -qF -- "$1" "$out/said" || wrong "it doesn't say '$1' ($2)"; }
# full: a database PHP made, with rows of its own, and a job that waits for PHP's worker.
full() {
    artisan migrate --force --quiet
    ask "insert into users (name, email, password) values ('Ada', 'ada@example.test', 'x')"
    ask "insert into parcels (status) values ('packed')"
    ask "insert into parcels (status) values ('packed')"
    ask "insert into marks (parcel_id, seen) values (2, 'before')"
    ask "insert into jobs (queue, payload, attempts, available_at, created_at) values ('default', '{}', 0, 1, 1)"
}
keep() { ask php > "$out/before.json"; }
same() { ask php > "$out/after.json"; cmp -s "$out/before.json" "$out/after.json" || { wrong "PHP's tables changed: $1"; diff "$out/before.json" "$out/after.json" | head -n 20 || :; }; }
queue_there() {
    local n=0 t
    for t in jobs failed_jobs job_batches job_batch_jobs; do ask "select count(*) from $own$t" > /dev/null 2>&1 && n=$((n + 1)); done
    [[ $n == "$1" ]] || wrong "$n of the queue's 4 tables, not $1 ($2)"
}
count() { local n; n=$(ask "select count(*) from $1" 2> /dev/null) || n=no; [[ $n == "$2" ]] || wrong "$n rows in $1, not $2 ($3)"; }
refuses_fresh() {
    if app migrate:fresh --force; then wrong "migrate:fresh ran ($1)"; fi
    same "migrate:fresh, $1"
    said "migrate:fresh" "$1"
}

# holds <seconds>: keeps `migrations` from everyone else, so that a `migrate` waits with its lock taken.
holds() {
    case $on in
    pgsql) "$pgbin/psql" -qd "$DB_DATABASE" -c "begin; lock table migrations; select pg_sleep($1)" ;;
    mysql) root "$DB_DATABASE" -e "lock tables migrations write; select sleep($1)" ;;
    esac > /dev/null 2>&1
}
# locker: the server's number of the connection that has the generated apps' lock.
locker() {
    case $on in
    pgsql) "$pgbin/psql" -Atd "$DB_DATABASE" -c "select pid from pg_locks where locktype = 'advisory' and granted and database = (select oid from pg_database where datname = current_database()) and (classid::bigint << 32) + objid::bigint = 27988512718550117" ;;
    mysql) root -N -e "select is_used_lock(left('cognate_migrate:$DB_DATABASE', 64))" | grep -v NULL ;;
    esac
}
loses_its_lock() {
    local holder pid lock="" status=0 began
    holds 25 &
    holder=$!
    sleep 1
    app migrate --force &
    pid=$!
    for _ in {1..50}; do
        lock=$(locker) && [[ -n $lock ]] && break
        sleep 0.2
    done
    if [[ -z $lock ]]; then
        wrong "migrate takes no lock"
    else
        case $on in
        pgsql) "$pgbin/psql" -Atd "$DB_DATABASE" -c "select pg_terminate_backend($lock)" > /dev/null ;;
        mysql) root -e "kill $lock" ;;
        esac
    fi
    began=$SECONDS
    wait "$pid" || status=$?
    [[ $status == 1 && $((SECONDS - began)) -lt 10 ]] || wrong "migrate went on without its lock (exit $status after $((SECONDS - began))s)"
    said "lost its lock" "a lost lock"
    wait "$holder" || :
    same "a lost lock"
    # A server that doesn't answer isn't a database that isn't there.
    if (export DB_PORT=1 DATABASE_URL="${DATABASE_URL:+${DATABASE_URL/port=$PGPORT/port=1}}"; [[ -n $DATABASE_URL ]] || unset DATABASE_URL; app migrate --force); then wrong "migrate ran without a server"; fi
    said "can't take its lock" "no server"
}

# fresh_loses_its_lock: the lock's connection breaks while migrate:fresh looks for PHP's tables. Another app may
# have the lock by then, so nothing is dropped.
fresh_loses_its_lock() {
    local breaker
    ask "insert into parcels (status) values ('kept')"
    case $on in
    pgsql)
        "$pgbin/psql" -qd "$DB_DATABASE" > "$out/breaker.log" 2>&1 <<'SQL' &
begin;
lock table migrations;
do $$
declare holder int;
begin
    for i in 1..200 loop
        select pid into holder from pg_locks where locktype = 'advisory' and granted
            and database = (select oid from pg_database where datname = current_database())
            and (classid::bigint << 32) + objid::bigint = 27988512718550117;
        if holder is not null and exists (select 1 from pg_locks where relation = 'migrations'::regclass and not granted) then
            perform pg_terminate_backend(holder, 5000);
            return;
        end if;
        perform pg_sleep(0.05);
    end loop;
    raise exception 'no migrate:fresh waits for its rows';
end $$;
commit;
SQL
        ;;
    mysql)
        root "$DB_DATABASE" > "$out/breaker.log" 2>&1 <<SQL &
lock tables migrations write;
select sleep(4);
set @holder = is_used_lock(left('cognate_migrate:$DB_DATABASE', 64));
kill @holder;
select sleep(0.1);
unlock tables;
SQL
        ;;
    esac
    breaker=$!
    sleep 1
    if app migrate:fresh --force; then wrong "migrate:fresh ran without its lock"; fi
    said "lost its lock" "migrate:fresh without its lock"
    wait "$breaker" || { cat "$out/breaker.log"; wrong "the lock of migrate:fresh can't be taken away"; }
    count parcels 1 "migrate:fresh without its lock"
    queue_there 4 "migrate:fresh without its lock"
}

# build <target>: the application for the database in use, into $made, and its $program.
build() {
    made=$out/made-$1
    if [[ $1 == rust ]]; then
        command=("$CARGO_TARGET_DIR/debug/cargo-cognate" generate --cognate-path "$ci_root/crates/cognate")
        program=$CARGO_TARGET_DIR/debug/kept-rust
    else
        command=("$CARGO_TARGET_DIR/debug/cargo-cognate-go" cognate-go generate --cognate-go-path "$ci_root/go")
        program=$out/kept-go
    fi
    command+=("$laravel" --php-facts "$facts" --database "$on:$DB_DATABASE" --name "kept-$1")
    "${command[@]}" --out "$made"
    # Every request cleans up expired sessions, where it is 2 in 100 otherwise.
    if [[ $1 == rust ]]; then
        sed -i 's/^        \.with_migrations(migrations())$/&\n        .with_config(|config, _| config.session.lottery = laravel::lottery::Lottery::odds(1, 1))/' "$made/src/app.rs"
        grep -q 'Lottery::odds(1, 1)' "$made/src/app.rs"
    else
        sed -i -e 's/^import ($/&\n\t"go.laravel.com\/lottery"/' -e 's/^\tcfg\.Database\.Default = ""$/&\n\tcfg.Session.Lottery = lottery.Odds(1, 1)/' "$made/bootstrap/app.go"
        grep -q 'lottery.Odds(1, 1)' "$made/bootstrap/app.go"
    fi
    # PHP isn't there: the app has to answer the routes itself.
    jq -e '.routes.php.routes == 0' "$made/cognate/report.json" > /dev/null || {
        wrong "PHP answers a route of the $1 app"
        jq -c '.routes.php.translated' "$made/cognate/report.json"
    }
    if [[ $1 == rust ]]; then
        (cd "$made" && cargo build --bin kept-rust)
    else
        (cd "$made" && go build -o "$program" .)
    fi
}
# names <target>: what its queue's tables start with.
names() { if [[ $1 == go ]]; then own=cognate_go_; else own=cognate_; fi; }

# as: what a generated app's command starts with; `phps_env` takes this script's settings away with it.
as=()
# side <rust|go|php> <arguments..>: a command of one of the three, its output into $out/said.
side() {
    local who=$1
    shift
    if [[ $who == php ]]; then
        artisan "$@" > "$out/said" 2>&1 < /dev/null
    else
        (cd "$out/made-$who" && CACHE_STORE=$store timeout 120 "${as[@]}" "${programs[$who]}" "$@") > "$out/said" 2>&1 < /dev/null
    fi
}
# open <who> <what> <arguments..>: a process of a side that stays.
open() {
    local who=$1 what=$2
    shift 2
    if [[ $who == php ]]; then
        (cd "$laravel" && CACHE_STORE=array exec php artisan "$@") > "$out/$who-$what.log" 2>&1 < /dev/null &
    else
        (cd "$out/made-$who" && CACHE_STORE=$store SERVER_PORT=${ports[$who]} exec "${as[@]}" "${programs[$who]}" "$@") > "$out/$who-$what.log" 2>&1 < /dev/null &
    fi
    side_pids[$who-$what]=$!
}
close() {
    local pid=${side_pids[$1]:-}
    unset "side_pids[$1]"
    [[ -n $pid ]] || return 0
    kill -TERM "$pid" 2>/dev/null || :
    wait "$pid" 2>/dev/null || :
}
work_on() { open "$1" work queue:work "$QUEUE_CONNECTION" --sleep=1; }
# sends <who> <parcel> <labels> <late labels>: one side sends a job for each.
sends() {
    local who=$1 parcel=$2 label answer
    if [[ $who == php ]]; then
        CACHE_STORE=array php "$here/send.php" "$laravel" "$parcel" "$3" "${4:-}" || echo "WRONG $round: PHP can't send"
        return
    fi
    for label in ${3//,/ }; do
        answer=$(curl -qs --noproxy '*' --max-time 30 -w ' %{http_code}' -X POST -H 'Accept: application/json' "http://127.0.0.1:${ports[$who]}/api/parcels/$parcel/label/$label" || :)
        [[ $answer == "{\"sent\":\"$label\"} 200" ]] || echo "WRONG $round: $who answers $answer to $label"
    done
    for label in $(tr , ' ' <<< "${4:-}"); do
        answer=$(curl -qs --noproxy '*' --max-time 30 -w ' %{http_code}' -X POST -H 'Accept: application/json' "http://127.0.0.1:${ports[$who]}/api/parcels/$parcel/late/$label" || :)
        [[ $answer == "{\"sent\":\"$label\"} 200" ]] || echo "WRONG $round: $who answers $answer to $label"
    done
}
# why: the exception of each failed job, the jobs a worker still holds, and what the workers' logs have on a lock.
why() {
    local who table
    for who in rust go php; do
        table=${prefix[$who]}failed_jobs
        echo "$table:"
        ask "select $([[ $who == php ]] && echo exception || echo error) from $table" 2>&1 | grep -v '^#[0-9]' | cut -c1-600 | head -n 20 || :
        echo "${prefix[$who]}jobs, held: $(ask "select count(*) from ${prefix[$who]}jobs where reserved_at is not null" 2>&1 | head -n 1)"
    done
    grep -iE -A 12 "database (table )?is locked" "$out"/*-work.log | cut -c1-300 | head -n 60 || :
}
# marks <pattern> <number> <when>: waits for that many marks, then looks for one too many.
marks() {
    local n=
    for _ in {1..60}; do
        n=$(ask "select count(*) from marks where seen like '$1'")
        [[ $n -ge $2 ]] && break
        sleep 1
    done
    sleep 2
    n=$(ask "select count(*) from marks where seen like '$1'")
    [[ $n == "$2" ]] || { : > "$out/said"; wrong "$n marks like $1, not $2 ($3)"; tail -n 6 "$out"/*-work.log | cut -c1-300; why; }
    n=$(ask "select seen from marks where seen like '$1' group by seen having count(*) <> 1")
    [[ -z $n ]] || { : > "$out/said"; wrong "ran more than once: $n ($3)"; }
}
# failures <rust> <go> <php> <when>: the failed jobs each side has.
failures() {
    local n
    n="$(ask "select count(*) from cognate_failed_jobs") $(ask "select count(*) from cognate_go_failed_jobs") $(ask "select count(*) from failed_jobs")"
    [[ $n == "$1 $2 $3" ]] || { : > "$out/said"; wrong "failed jobs of rust, go and php: $n, not $1 $2 $3 ($4)"; why; }
}

# serve_both: the two applications answer.
serve_both() {
    local who
    for who in rust go; do open "$who" serve; done
    for who in rust go; do
        for _ in {1..80}; do
            curl -qs --noproxy '*' --max-time 3 -o /dev/null "http://127.0.0.1:${ports[$who]}/up" && break
            sleep .25
        done
    done
}
# restarts: each app's queue:restart ends its own worker, Go's first.
restarts() {
    local who
    for who in go rust; do
        side "$who" queue:restart || wrong "$who queue:restart failed"
        sleep 6
        if kill -0 "${side_pids[$who-work]}" 2>/dev/null; then : > "$out/said"; wrong "$who's worker didn't restart"; fi
        [[ $who == rust ]] || kill -0 "${side_pids[rust-work]}" 2>/dev/null || { : > "$out/said"; wrong "Go's queue:restart ended Rust's worker"; }
    done
}
# phps_env: both applications with the .env of a new Laravel application, as it is. Only the key and the
# database are this script's.
phps_env() {
    local who now i answer
    round=$on-both-env
    as=(env -u APP_ENV -u APP_DEBUG -u APP_NAME -u APP_URL -u LOG_CHANNEL -u SESSION_DRIVER -u CACHE_STORE -u QUEUE_CONNECTION
        -u REDIS_CLIENT -u REDIS_HOST -u REDIS_PORT -u REDIS_URL)
    for i in SESSION_DRIVER CACHE_STORE QUEUE_CONNECTION; do grep -q "^$i=database$" "$laravel/.env.example"; done
    create env
    full
    now=$(date +%s)
    ask "insert into sessions values ('visitor', null, '127.0.0.1', 'browser', 'YTowOnt9', $now), ('idle', null, '127.0.0.1', 'browser', 'YTowOnt9', $((now - 3600)))"
    ask "insert into cache values ('laravel-cache-kept', 'i:1;', $((now + 86400))), ('laravel-cache-old', 'i:2;', $((now - 10)))"
    ask "insert into cache_locks values ('laravel-cache-lock', 'php', $((now + 86400)))"
    keep
    for who in rust go; do
        grep -v '^APP_KEY=' "$laravel/.env.example" > "$out/made-$who/.env"
        if side "$who" serve; then wrong "$who starts without its own tables"; fi
        said "\`${prefix[$who]}sessions\`, which isn't there" "$who's start"
        as+=(APP_ENV=testing)
        if side "$who" serve; then wrong "$who starts without its own tables with APP_ENV=testing"; fi
        said "\`${prefix[$who]}sessions\`, which isn't there" "$who's start with APP_ENV=testing"
        unset 'as[-1]'
        same "$who's start with PHP's .env"
        side "$who" migrate --force || wrong "$who can't migrate with PHP's .env"
        same "$who's migrate with PHP's .env"
    done
    serve_both
    for who in rust go; do
        open "$who" work queue:work database --sleep=1
        for i in 1 2 3; do
            answer=$(curl -qs --noproxy '*' --max-time 30 -b "$out/$who.jar" -c "$out/$who.jar" -w ' %{http_code}' -H 'Accept: application/json' "http://127.0.0.1:${ports[$who]}/parcels/1" || :)
            [[ $answer == '{"parcel":1} 200' ]] || { cp "$out/$who-serve.log" "$out/said"; wrong "$who's page $i answers $(cut -c1-200 <<< "$answer")"; }
            same "$who's page $i"
        done
        # A session cookie of its own name: the browser sends each app, and PHP, every cookie of the host.
        i=$(awk '$6 ~ /[_-]session$/ { print $6 }' "$out/$who.jar" | sort | tr '\n' ' ')
        [[ $i == "app_${who}_session " ]] || { : > "$out/said"; wrong "$who's session cookie is $i"; }
        [[ $(ask "select count(*) from ${prefix[$who]}sessions" 2> /dev/null) == 1 ]] || { : > "$out/said"; wrong "$who has no session of its own"; }
        sends "$who" 1 "$who-env-1,$who-env-2,$who-env-3"
        marks "$who-env-_" 3 "$who's worker with PHP's .env"
        # The jobs' own rows, which PHP's tables are compared without.
        ask "delete from marks where seen like '%-env-%'"
    done
    restarts
    for who in rust go; do
        side "$who" cache:prune || wrong "$who cache:prune failed"
        side "$who" cache:clear || wrong "$who cache:clear failed"
        close "$who-work"
        close "$who-serve"
        rm -f "$out/made-$who/.env"
    done
    same "both apps with PHP's .env"
    as=()
    echo "ROUND $round done, failed=$failed"
}

# both_sides: the two applications and PHP on one database.
both_sides() {
    local who other i labels late n pid
    declare -gA programs=() prefix=([rust]=cognate_ [go]=cognate_go_ [php]=) ports=([rust]=18520 [go]=18521)
    create php
    full
    for who in rust go; do build "$who"; programs[$who]=$program; done

    # The tables, whichever app comes first.
    store=memory round=$on-both
    for i in "rust go" "go rust" together; do
        create php
        full
        keep
        if [[ $i == together ]]; then
            for who in rust go; do open "$who" migrate migrate --force; done
            for who in rust go; do
                pid=${side_pids[$who-migrate]}
                unset "side_pids[$who-migrate]"
                wait "$pid" || { cp "$out/$who-migrate.log" "$out/said"; wrong "$who can't migrate beside the other"; }
            done
        else
            for who in $i; do
                side "$who" migrate --force || wrong "$who can't migrate ($i)"
                [[ $who != rust || $i != "rust go" ]] || ask "insert into cognate_jobs (queue, payload, attempts, available_at, created_at) values ('default', '{}', 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00')"
            done
            [[ $i != "rust go" ]] || said "Jobs are left in \`cognate_jobs\` (1)" "Go's migrate beside the old table"
        fi
        same "both apps' migrate ($i)"
        for who in rust go; do
            own=${prefix[$who]}
            queue_there 4 "$i"
            side "$who" migrate:status || wrong "$who migrate:status failed"
            if grep -qi pending "$out/said"; then wrong "a migration of $who is pending ($i)"; fi
            if side "$who" migrate:fresh --force; then wrong "$who ran migrate:fresh beside the other ($i)"; fi
        done
        same "both apps' migrate:fresh ($i)"
    done

    # Two of each app at once, as when several containers of a deployment start, on an empty database and on PHP's.
    for i in empty php; do
        for n in 1 2 3; do
            create many
            [[ $i == empty ]] || { full; keep; }
            for who in rust go; do for late in a b; do open "$who" "migrate-$late" migrate --force; done; done
            for who in rust go; do
                for late in a b; do
                    pid=${side_pids[$who-migrate-$late]}
                    unset "side_pids[$who-migrate-$late]"
                    wait "$pid" || { cp "$out/$who-migrate-$late.log" "$out/said"; wrong "one of four migrates at once failed, $who's ($i database, $n)"; }
                done
                own=${prefix[$who]}
                queue_there 4 "four migrates at once ($i database)"
            done
            : > "$out/said"
            [[ $(ask "select count(*) from migrations") == $(ask "select count(distinct migration) from migrations") ]] || wrong "a migration ran twice ($i database, $n)"
            [[ $i == empty ]] || same "four migrates at once"
        done
    done

    # One .env for both, with a prefix of its own.
    create prefix
    full
    for who in rust go; do COGNATE_QUEUE_PREFIX=shop_ side "$who" migrate --force || wrong "$who can't migrate with a prefix"; done
    own=shop_
    queue_there 4 "a prefix"
    own=shop_go_
    queue_there 4 "a prefix"

    # One as Redis keys have it, in a database of its own: the migrations count as run in the last one. A table's
    # name takes no `:`.
    create acme
    full
    for who in rust go; do COGNATE_QUEUE_PREFIX=acme: side "$who" migrate --force || wrong "$who can't migrate with the prefix acme:"; done
    own=acme_
    queue_there 4 "the prefix acme:"
    own=acme_go_
    queue_there 4 "the prefix acme:"
    # The Go app of 0.1.0-beta.2 took it as it is.
    if [[ $on == mysql ]]; then q='`'; else q='"'; fi
    for i in jobs failed_jobs job_batches job_batch_jobs; do ask "alter table acme_go_$i rename to ${q}acme:go_$i$q"; done
    if COGNATE_QUEUE_PREFIX=acme: side go migrate --force; then wrong "go's migrate leaves the queue without its tables"; fi
    said '`acme:go_jobs` to `acme_go_jobs`' "the tables of 0.1.0-beta.2"
    if COGNATE_QUEUE_PREFIX=acme: QUEUE_CONNECTION=database side go serve; then wrong "go starts without its queue's tables"; fi
    said "\`acme_go_jobs\` isn't there" "the start without the queue's tables"
    for i in jobs failed_jobs job_batches job_batch_jobs; do ask "alter table ${q}acme:go_$i$q rename to acme_go_$i"; done
    COGNATE_QUEUE_PREFIX=acme: side go migrate --force || wrong "go can't migrate after the renames"
    # The names of the Go app with `acme:`.
    for i in migrate serve; do
        if COGNATE_QUEUE_PREFIX=acme.go: side rust $i; then wrong "rust takes the Go app's tables ($i)"; fi
        said '`acme_go_jobs`' "the prefix acme.go: ($i)"
    done
    if [[ $on == pgsql ]]; then
        # 0.1.0-beta.2 of the Rust app took `old.` for a schema.
        ask 'create schema old'
        for i in jobs failed_jobs job_batches job_batch_jobs; do
            ask "alter table acme_$i set schema old"
            ask "alter table old.acme_$i rename to $i"
        done
        if COGNATE_QUEUE_PREFIX=old. side rust migrate --force; then wrong "rust's migrate leaves the queue without its tables"; fi
        said '`old.jobs` to `old_jobs`' "a schema's tables"
        # One of the four has its new name.
        ask 'alter table old.job_batch_jobs rename to old_job_batch_jobs'
        ask 'alter table old.old_job_batch_jobs set schema public'
        if COGNATE_QUEUE_PREFIX=old. side rust migrate --force; then wrong "rust's migrate leaves the queue without three tables"; fi
        said '`old.jobs` to `old_jobs`' "a schema's tables, one renamed"
    fi
    phps_env
    use php

    for QUEUE_CONNECTION in database redis; do
        export QUEUE_CONNECTION
        round=$on-both-$QUEUE_CONNECTION
        if [[ $QUEUE_CONNECTION == redis ]]; then
            [[ $on != mysql ]] || continue
            store=redis
            redis-cli -p 18379 flushall > /dev/null
        fi
        ask "delete from marks"
        ask "delete from jobs"
        serve_both

        # Two sides' workers leave the third's jobs where they are.
        for who in rust go php; do
            for other in rust go php; do [[ $other == "$who" ]] || work_on "$other"; done
            sends "$who" 1 "$who-a,$who-b,$who-c"
            sleep 6
            marks "$who-_" 0 "$who has no worker"
            work_on "$who"
            marks "$who-_" 3 "$who's worker"
            for other in rust go php; do close "$other-work"; done
        done
        failures 0 0 0 "the first jobs"

        # All three at once.
        for who in rust go php; do work_on "$who"; done
        for who in rust go php; do
            labels= late=
            for i in {10..29}; do labels+=$who-many-$i,; done
            for i in {10..14}; do late+=$who-late-$i,; done
            sends "$who" 1 "$labels" "$late" > "$out/$who-sent.txt" 2>&1 &
            side_pids[$who-sends]=$!
        done
        for who in rust go php; do
            wait "${side_pids[$who-sends]}" || :
            unset "side_pids[$who-sends]"
            if [[ -s $out/$who-sent.txt ]]; then cat "$out/$who-sent.txt"; failed=1; fi
        done
        for who in rust go php; do
            marks "$who-many-%" 20 "all at once"
            marks "$who-late-%" 5 "all at once, on the second try"
        done
        failures 0 0 0 "all at once"

        # Failed jobs, and their commands.
        ask "update parcels set status = 'held' where id = 2"
        for who in rust go php; do sends "$who" 2 "$who-held"; done
        for _ in {1..30}; do
            n=0
            for who in rust go php; do n=$((n + $(ask "select count(*) from ${prefix[$who]}failed_jobs"))); done
            [[ $n -lt 3 ]] || break
            sleep 1
        done
        failures 1 1 1 "a held parcel"
        ask "update parcels set status = 'packed' where id = 2"
        n=0
        for who in rust go php; do
            side "$who" queue:failed || wrong "$who queue:failed failed"
            [[ $(grep -c MarkLabel "$out/said") == 1 ]] || wrong "$who queue:failed doesn't list its one job"
            side "$who" queue:retry all || wrong "$who queue:retry failed"
            n=$((n + 1))
            marks "$who-held" 1 "$who's queue:retry"
            marks "%-held" "$n" "$who's queue:retry"
        done
        failures 0 0 0 "queue:retry"
        ask "update parcels set status = 'held' where id = 2"
        for who in rust go php; do sends "$who" 2 "$who-lost"; done
        sleep 8
        failures 1 1 1 "held again"
        side rust queue:flush || wrong "rust queue:flush failed"
        failures 0 1 1 "Rust's queue:flush"
        side go queue:flush || wrong "go queue:flush failed"
        failures 0 0 1 "Go's queue:flush"
        side php queue:flush || wrong "php queue:flush failed"

        # The restart signal is in the cache, which only Redis shares here.
        if [[ $store == redis ]]; then
            restarts
            # Laravel's cache:clear empties a Redis database whoever wrote to it.
            redis-cli -p 18379 -n 1 set php-kept 1 > /dev/null
            for who in rust go; do
                if side "$who" cache:clear; then wrong "$who ran cache:clear in Redis"; fi
                said "cache:clear would empty the whole Redis database" "$who's cache:clear"
            done
            [[ $(redis-cli -p 18379 -n 1 get php-kept) == 1 ]] || wrong "cache:clear took PHP's key"
        fi
        for who in rust go php; do close "$who-work"; done

        # queue:clear.
        ask "update parcels set status = 'packed' where id = 2"
        for who in rust go php; do sends "$who" 1 "$who-kept"; done
        side go queue:clear --force || wrong "go queue:clear failed"
        side rust queue:clear --force || wrong "rust queue:clear failed"
        for who in rust go php; do work_on "$who"; done
        marks "php-kept" 1 "the others' queue:clear"
        marks "%-kept" 1 "queue:clear"
        side php queue:clear --force || wrong "php queue:clear failed"
        for who in rust go; do sends "$who" 1 "$who-stays"; done
        marks "%-stays" 2 "PHP's queue:clear"
        for who in rust go php; do close "$who-work"; done
        for who in rust go; do close "$who-serve"; done
        failures 0 0 0 "the end"
        echo "ROUND $round done, failed=$failed"
    done
    export QUEUE_CONNECTION=database
}

failed=0
# Before the facts: a package installed after them makes them out of date.
if [[ " ${targets[*]} " == *" both "* ]]; then
    (cd "$laravel" && composer require --no-interaction --no-progress --no-scripts --quiet predis/predis)
fi
out=$work/facts
mkdir "$out"
on=sqlite
create facts
artisan migrate --force --quiet
CACHE_STORE=array php "$ci_root/php/bin/cognate-facts" "$laravel" --work-dir "$out/facts" --out "$out/facts.json" --skip phpstan,lazy_loading
facts=$out/facts.json
if [[ " ${targets[*]} " == *" both "* ]]; then
    redis-server --port 18379 --bind 127.0.0.1 --save '' --appendonly no --daemonize no > "$work/redis.log" 2>&1 &
    redis_pid=$!
    export REDIS_CLIENT=predis REDIS_HOST=127.0.0.1 REDIS_PORT=18379 REDIS_URL=redis://127.0.0.1:18379
fi
for on in sqlite pgsql mysql; do
    for target in "${targets[@]}"; do
        out=$work/$on-$target
        mkdir "$out"
        export SERVER_HOST=127.0.0.1 SERVER_PORT=18520
        if [[ $target == both ]]; then
            both_sides
            continue
        fi
        create php
        full
        build "$target"
        names "$target"

        # Without its own tables.
        keep
        if app; then wrong "it starts without its queue's tables"; fi
        said "\`${own}jobs\` isn't there" "the start"
        said "kept-$target migrate --force" "the start"
        same "the start"
        refuses_fresh "before migrate"

        # Its tables, beside PHP's.
        app migrate --force || wrong "migrate failed"
        said "already" "migrate"
        same "migrate"
        queue_there 4 "migrate"
        for i in second third; do
            began=$SECONDS
            app migrate --force || wrong "the $i migrate failed"
            took=$((SECONDS - began))
            echo "the $i migrate on $on-$target: ${took}s"
            [[ $took -lt 5 ]] || wrong "the $i migrate took $took seconds"
            if grep -q "still checked out" "$out/said"; then wrong "the $i migrate left a connection behind"; fi
            same "the $i migrate"
        done
        [[ $on == sqlite ]] || loses_its_lock
        app migrate:status || wrong "migrate:status failed"
        if grep -q pending "$out/said"; then wrong "a migration is pending after migrate"; fi

        # A request's job runs once, and PHP's waits on.
        (cd "$made" && CACHE_STORE=memory exec "$program") > "$out/serve.log" 2>&1 &
        app_pid=$!
        for _ in {1..80}; do
            curl -qs --noproxy '*' --max-time 3 -o /dev/null http://127.0.0.1:18520/up && break
            kill -0 "$app_pid" 2>/dev/null || { tail -n 20 "$out/serve.log"; break; }
            sleep .25
        done
        answer=$(curl -qs --noproxy '*' --max-time 20 -w ' %{http_code}' -X POST -H 'Accept: application/json' http://127.0.0.1:18520/api/parcels/1/send || :)
        [[ $answer == '{"sent":1} 200' ]] || wrong "the request answers $answer"
        count "${own}jobs" 1 "sent"
        app queue:work database --stop-when-empty || wrong "queue:work failed"
        app queue:work database --stop-when-empty || wrong "the second queue:work failed"
        count "${own}jobs" 0 "worked"
        count marks 2 "worked"
        count jobs 1 "PHP's"
        kill -TERM "$app_pid" 2>/dev/null || :
        wait "$app_pid" 2>/dev/null || :
        app_pid=
        keep

        refuses_fresh "after migrate"
        queue_there 4 "migrate:fresh"

        # PHP beside the app's rows.
        artisan migrate:status > "$out/said" 2>&1 || wrong "PHP's migrate:status failed"
        if grep -q Pending "$out/said"; then wrong "PHP has a pending migration"; fi
        artisan migrate --force > "$out/said" 2>&1 || wrong "PHP's migrate failed"
        said "Nothing to migrate" "PHP"
        artisan migrate:rollback --force > "$out/said" 2>&1 || wrong "PHP's migrate:rollback failed"
        echo "PHP migrate:rollback on $on-$target: $(tr -s ' .\n' ' ' < "$out/said" | cut -c1-300)"
        same "PHP's migrate:rollback of the app's batch"
        queue_there 4 "PHP's migrate:rollback"
        cp "$here/later.php" "$laravel/database/migrations/2026_01_04_000001_create_laters.php"
        artisan migrate --force > "$out/said" 2>&1 || wrong "PHP's next migrate failed"
        count laters 0 "PHP's next migrate"
        artisan migrate:rollback --force > "$out/said" 2>&1 || wrong "PHP's next migrate:rollback failed"
        rm -f "$laravel/database/migrations/2026_01_04_000001_create_laters.php"
        same "PHP's next migrate and its migrate:rollback"
        app migrate --force || wrong "migrate failed after PHP's"
        same "migrate after PHP's"

        # Generated again, from the database with the queue's tables.
        "${command[@]}" --out "$out/again" > "$out/said" 2>&1 || wrong "it can't be generated again"
        if grep -rnE 'cognate_(go_)?job_batch_jobs' "$out/again/database/migrations" | grep -v 'left out'; then wrong "the base migration has the queue's tables"; fi

        # PHP's own batch, by its number.
        use php
        artisan migrate:rollback --force --batch=1 > "$out/said" 2>&1 || wrong "PHP's migrate:rollback --batch=1 failed"
        if ask "select count(*) from parcels" > /dev/null 2>&1; then wrong "PHP's migrate:rollback --batch=1 left its tables"; fi
        queue_there 4 "PHP's migrate:rollback --batch=1"

        # Some of PHP's tables.
        create part
        full
        ask "drop table marks"
        keep
        if app migrate --force; then wrong "migrate ran on a part of the tables"; fi
        said "marks" "a part of the tables"
        same "migrate on a part of the tables"
        queue_there 0 "a part of the tables"
        count "migrations where migration like '%cognate%'" 0 "a part of the tables"

        # A database of its own.
        create own
        app migrate --force || wrong "migrate failed on an empty database"
        queue_there 4 "an empty database"
        ask "insert into parcels (status) values ('packed')"
        app migrate:fresh --force || wrong "migrate:fresh failed on a database of its own"
        count parcels 0 "migrate:fresh on its own database"
        queue_there 4 "migrate:fresh on its own database"
        [[ $on == sqlite ]] || fresh_loses_its_lock
        if [[ $on-$target == mysql-go ]]; then
            # One connection for its lock, one for Laravel Go's and one for the migration.
            root <<< "ALTER USER 'kept'@'%' WITH MAX_USER_CONNECTIONS 2"
            if app migrate --force; then wrong "migrate ran with 2 connections"; fi
            root <<< "ALTER USER 'kept'@'%' WITH MAX_USER_CONNECTIONS 0"
            said "needs 3 connections" "2 connections"
        fi
        echo "ROUND $on-$target done, failed=$failed"
    done
done
[[ $failed == 0 ]]
echo "PHP's database is as PHP left it: ${targets[*]}."
