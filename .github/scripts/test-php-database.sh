#!/usr/bin/env bash
# A generated application on the database PHP made and uses, on SQLite, PostgreSQL and MySQL 8.4.
# The application of .github/php-database has a route that sends a job on the `database` queue. After each
# step PHP's tables hold what they held: their columns, their rows and PHP's rows of `migrations`.
#   - without its own tables the app doesn't start, and says which command makes them;
#   - `migrate --force` adds those tables, and only them; a second one has nothing to do;
#   - the app starts, and a job a request sends runs once;
#   - `migrate:fresh --force` refuses, before and after `migrate`, and still works on a database of the app's own;
#   - with some of PHP's tables gone `migrate` names them and writes nothing;
#   - PHP's migrate, migrate:status and migrate:rollback work beside the app's rows of `migrations`;
#   - the queue's tables aren't taken for PHP's when the app is generated again.
# PHP_DATABASE_TARGETS are the targets ("rust go"), MYSQL_BASEDIR a MySQL 8.4 installation.
source "$(dirname "${BASH_SOURCE[0]}")/test-postgres.sh"
: "${MYSQL_BASEDIR:?set the MySQL 8.4 installation prefix}"
export PATH="$MYSQL_BASEDIR/bin:$PATH"
unset MYSQL_PWD MYSQL_HOST MYSQL_TCP_PORT MYSQL_UNIX_PORT DB_URL DB_SOCKET DB_TIMEZONE
here=$ci_root/.github/php-database
read -ra targets <<< "${PHP_DATABASE_TARGETS:-rust go}"
for target in "${targets[@]}"; do [[ $target == rust || $target == go ]]; done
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
mysql_pid= app_pid=
stop_all() {
    local status=$?
    [[ -z $app_pid ]] || kill -TERM "$app_pid" 2>/dev/null || :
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
    for t in jobs failed_jobs job_batches job_batch_jobs; do ask "select count(*) from cognate_$t" > /dev/null 2>&1 && n=$((n + 1)); done
    [[ $n == "$1" ]] || wrong "$n of the queue's 4 tables, not $1 ($2)"
}
count() { local n; n=$(ask "select count(*) from $1" 2> /dev/null) || n=no; [[ $n == "$2" ]] || wrong "$n rows in $1, not $2 ($3)"; }
refuses_fresh() {
    if app migrate:fresh --force; then wrong "migrate:fresh ran ($1)"; fi
    same "migrate:fresh, $1"
    said "migrate:fresh" "$1"
}

failed=0
out=$work/facts
mkdir "$out"
on=sqlite
create facts
artisan migrate --force --quiet
CACHE_STORE=array php "$ci_root/php/bin/cognate-facts" "$laravel" --work-dir "$out/facts" --out "$out/facts.json" --skip phpstan,lazy_loading
facts=$out/facts.json
for on in sqlite pgsql mysql; do
    for target in "${targets[@]}"; do
        out=$work/$on-$target
        mkdir "$out"
        create php
        full
        made=$out/made
        if [[ $target == rust ]]; then
            command=("$CARGO_TARGET_DIR/debug/cargo-cognate" generate --cognate-path "$ci_root/crates/cognate")
        else
            command=("$CARGO_TARGET_DIR/debug/cargo-cognate-go" cognate-go generate --cognate-go-path "$ci_root/go")
        fi
        source=$on:$DB_DATABASE
        command+=("$laravel" --php-facts "$facts" --database "$source" --name "kept-$target")
        "${command[@]}" --out "$made"
        # PHP isn't there: the app has to answer the route itself.
        jq -e '.routes.php.routes == 0' "$made/cognate/report.json" > /dev/null || {
            wrong "PHP answers the route"
            jq -c '.routes.php.translated' "$made/cognate/report.json"
        }
        if [[ $target == rust ]]; then
            (cd "$made" && cargo build --bin kept-rust)
            program=$CARGO_TARGET_DIR/debug/kept-rust
        else
            program=$out/kept-go
            (cd "$made" && go build -o "$program" .)
        fi
        export SERVER_HOST=127.0.0.1 SERVER_PORT=18520

        # Without its own tables.
        keep
        if app; then wrong "it starts without its queue's tables"; fi
        said "\`cognate_jobs\` isn't there" "the start"
        said "kept-$target migrate --force" "the start"
        same "the start"
        refuses_fresh "before migrate"

        # Its tables, beside PHP's.
        app migrate --force || wrong "migrate failed"
        said "already" "migrate"
        same "migrate"
        queue_there 4 "migrate"
        app migrate --force || wrong "the second migrate failed"
        same "the second migrate"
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
        count cognate_jobs 1 "sent"
        app queue:work database --stop-when-empty || wrong "queue:work failed"
        app queue:work database --stop-when-empty || wrong "the second queue:work failed"
        count cognate_jobs 0 "worked"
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
        if grep -rn 'cognate_job_batch_jobs' "$out/again/database/migrations" | grep -v 'left out'; then wrong "the base migration has the queue's tables"; fi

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
        echo "ROUND $on-$target done, failed=$failed"
    done
done
[[ $failed == 0 ]]
echo "PHP's database is as PHP left it: ${targets[*]}."
