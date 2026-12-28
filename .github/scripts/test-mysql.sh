#!/usr/bin/env bash
# Run inside a disposable job with MySQL Community Server 8.4 and its client.
# Only the server initialized here receives DDL. No inherited connection is used.
# MYSQL_TEST_TARGETS is the generated applications to build and test ("rust go").
set +x
set -euo pipefail
umask 077
repo=$(cd -- "$(dirname -- "$0")/../.." && pwd -P)
cd "$repo"
unset MYSQL_PWD MYSQL_HOST MYSQL_TCP_PORT MYSQL_UNIX_PORT DATABASE_URL DB_URL DB_SOCKET
unset DB_READ_HOSTS DB_WRITE_URL DB_TIMEZONE MYSQL_ATTR_SSL_CA DB_CHARSET DB_COLLATION
: "${MYSQL_TEST_ROOT:?set an empty test parent on the build volume}"
read -ra targets <<< "${MYSQL_TEST_TARGETS:-rust go}"
[[ ${#targets[@]} -gt 0 ]]
for target in "${targets[@]}"; do [[ $target == rust || $target == go ]]; done
: "${MYSQL_BASEDIR:?set the MySQL 8.4 installation prefix}"
export PATH="$MYSQL_BASEDIR/bin:$MYSQL_BASEDIR/sbin:$PATH"
mysqld --no-defaults --version | grep -E 'Ver 8\.4\.'
work=$(mktemp -d "$MYSQL_TEST_ROOT/clock.XXXXXXXX")
[[ $work == /* && ${#work} -lt 82 ]]
mkdir "$work/server"
server=$work/server
runner=()
if [[ $EUID -eq 0 ]]; then
    chmod 711 "$work"
    chown nobody:nogroup "$server"
    runner=(setpriv --reuid=nobody --regid=nogroup --clear-groups)
fi
export DB_HOST=127.0.0.1 DB_PORT=33306 DB_USERNAME=schema_writer DB_CONNECTION=mysql
DB_PASSWORD=$(openssl rand -hex 24)
export DB_PASSWORD
args=(--no-defaults --basedir="$MYSQL_BASEDIR" --datadir="$server/data" --tmpdir="$server"
    --socket="$server/mysql.sock" --pid-file="$server/mysql.pid" --log-error="$server/errors.log"
    --mysqlx=OFF --skip-log-bin --secure-file-priv=NULL --default-time-zone=+03:00
    --innodb-buffer-pool-size=64M --innodb-redo-log-capacity=32M)
pid=
stop_server() {
    if [[ -n $pid ]]; then
        if kill -0 "$pid" 2>/dev/null; then kill -TERM "$pid"; fi
        wait "$pid"
        pid=
    fi
}
trap stop_server EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
start_server() {
    "${runner[@]}" mysqld "${args[@]}" "$@" &
    pid=$!
    for attempt in {1..60}; do
        kill -0 "$pid"
        if "$client" --no-defaults --no-login-paths --socket="$server/mysql.sock" --protocol=socket -uroot -e 'SELECT 1' >/dev/null 2>&1; then
            return 0
        fi
        sleep 1
    done
    return 1
}
client=$(command -v mysql)
timeout 90 "${runner[@]}" mysqld "${args[@]}" --initialize-insecure
start_server --skip-networking
admin=$(openssl rand -hex 24)
{
    printf "CREATE USER 'schema_writer'@'127.0.0.1' IDENTIFIED BY '%s';\n" "$DB_PASSWORD"
    for name in source_schema rust_schema go_schema tenant_schema tenant_north tenant-South1 tenant_many_{101..160}; do
        printf 'CREATE DATABASE `%s` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;\n' "$name"
        printf "GRANT ALL ON \`%s\`.* TO 'schema_writer'@'127.0.0.1';\n" "$name"
    done
    printf "ALTER USER 'root'@'localhost' IDENTIFIED BY '%s';\n" "$admin"
} | "$client" --no-defaults --no-login-paths --socket="$server/mysql.sock" --protocol=socket -uroot 2>/dev/null
# Load just the zone exercised by the gap and fold tests.
mysql_tzinfo_to_sql /usr/share/zoneinfo/Europe/Berlin Europe/Berlin |
    MYSQL_PWD=$admin "$client" --no-defaults --no-login-paths --socket="$server/mysql.sock" --protocol=socket -uroot mysql
stop_server
MYSQL_PWD=$admin start_server --bind-address=127.0.0.1 --port="$DB_PORT" --skip-name-resolve --max-connections=40
unset admin
sql() {
    MYSQL_PWD=$DB_PASSWORD "$client" --no-defaults --no-login-paths --default-character-set=utf8mb4 --protocol=TCP -h "$DB_HOST" -P "$DB_PORT" -u "$DB_USERNAME" -BNr "$@"
}
sql source_schema < .github/scripts/mysql-schema.sql
sql tenant_schema -e 'CREATE TABLE logbook (id BIGINT UNSIGNED PRIMARY KEY AUTO_INCREMENT, note TEXT NOT NULL); CREATE VIEW notes AS SELECT note FROM logbook'
export APP_ENV=local APP_DEBUG=false SESSION_DRIVER=file CACHE_STORE=memory QUEUE_CONNECTION=sync
APP_KEY="base64:$(openssl rand -base64 32)"
export APP_KEY
export COGNATE_BRIDGE_URL=http://127.0.0.1:9 COGNATE_BRIDGE_BOOT_CHECK=false
COGNATE_BRIDGE_SECRET=$(openssl rand -hex 32)
export COGNATE_BRIDGE_SECRET
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
fixture="$repo/crates/cognate-gen/tests/fixtures/routes-app"
cargo build --locked -p cargo-cognate -p cargo-cognate-go
cp -a "$fixture/app" "$work/app"
mkdir -p "$work/app/config"
cat > "$work/app/config/database.php" <<'PHP'
<?php
return ['connections' => ['mysql' => [
    'driver' => 'mysql',
    'timezone' => env('DB_TIMEZONE'),
    'charset' => env('DB_CHARSET', 'utf8mb4'),
    'collation' => env('DB_COLLATION', 'utf8mb4_unicode_ci'),
    'strict' => true,
]]];
PHP
source .github/scripts/mysql-values.sh
mysql_fixture
inputs=(generate "$work/app" --php-facts "$work/mysql-facts.json" --database mysql:source_schema)
rust=("$CARGO_TARGET_DIR/debug/cargo-cognate" "${inputs[@]}" --untranslated 501 --name clock-rust --cognate-path "$repo/crates/cognate")
# No route of the test has a login: a person decides that anyone may send its input.
"${rust[@]}" --out "$work/review"
jq '.decisions | .decisions |= map(if .unit | startswith("input:") then .answer = "anyone" | del(.middleware, .binds.middleware) else . end)' \
    "$work/review/cognate/review.json" > "$work/decisions.json"
"${rust[@]}" --out "$work/rust" --decisions "$work/decisions.json"
"$CARGO_TARGET_DIR/debug/cargo-cognate-go" cognate-go "${inputs[@]}" --untranslated 501 --name clock-go --out "$work/go" --cognate-go-path "$repo/go"
cmp "$work/rust/cognate/schema.json" "$work/go/cognate/schema.json"
# A tenant's database is read beside the central one, and its name stays out of the output.
inputs+=(--tenant-database tenant_schema --decisions "$work/decisions.json")
"$CARGO_TARGET_DIR/debug/cargo-cognate" "${inputs[@]}" --untranslated 501 --name clock-rust --cognate-path "$repo/crates/cognate" --out "$work/tenant-rust"
"$CARGO_TARGET_DIR/debug/cargo-cognate-go" cognate-go "${inputs[@]}" --untranslated 501 --name clock-go --out "$work/tenant-go" --cognate-go-path "$repo/go"
for target in rust go; do
    jq -e '[(.tables, .views)[] | select(.schema == "tenant").name] == ["logbook", "notes"]' "$work/tenant-$target/cognate/schema.json" > /dev/null
    grep -q '`tenant.logbook` left out' "$work/tenant-$target/cognate/report.json"
    if grep -rq tenant_schema "$work/tenant-$target"; then exit 1; fi
done
for target in rust go; do
    jq -e '[.views[].name] == ["post_counts"]' "$work/$target/cognate/schema.json" > /dev/null
    # Not even a view's text names the database that was read.
    if grep -rl source_schema "$work/$target"; then exit 1; fi
    grep -q 'post_counts` left out: a view' "$work/$target/cognate/report.json"
done
# What stops a route whose model has observers, by its name: a request only shows its 501.
for target in rust go; do
    jq -r '[.units[] | select(.id | test("^handler:.*@(berth|home)[a-z]*$"))]
        | if length == 15 then .[] else error("\(length) routes with observers") end
        | (.id | sub(".*@"; "")) as $route | (.gaps // [])[] | "\($route): \(.construct): \(.evidence)"' \
        "$work/$target/cognate/report.json" > "$work/$target.observers"
    echo "Routes with observers that aren't translated for $target:"
    cat "$work/$target.observers"
done
# The Go target has no save() of a model firstOrNew() gave.
[[ ! -s $work/rust.observers ]]
[[ $(cut -d: -f1 "$work/go.observers" | sort -u | paste -sd ' ') == 'berthnew berthsaved homesaved' ]]
# More tenants than --max-connections.
for name in tenant_many_{101..160}; do
    printf "CREATE TABLE %s.barges (id INT PRIMARY KEY, name VARCHAR(255) NOT NULL); INSERT INTO %s.barges VALUES (1, 'm%s');\n" "$name" "$name" "${name##*_}"
done | sql source_schema
# The tenants' tests need a clean set of rows for each target.
tenant_rows() {
    local name
    for name in tenant_north tenant-South1; do
        sql "$name" -e 'DROP TABLE IF EXISTS barges; CREATE TABLE barges (id BIGINT UNSIGNED PRIMARY KEY AUTO_INCREMENT, name VARCHAR(255) NOT NULL, created_at TIMESTAMP(6) NULL, updated_at TIMESTAMP(6) NULL)'
        sql "$name" -e 'DROP TABLE IF EXISTS buoys; CREATE TABLE buoys (id BIGINT UNSIGNED PRIMARY KEY AUTO_INCREMENT, name VARCHAR(255) NOT NULL, buoy_id BIGINT UNSIGNED NULL)'
    done
    sql tenant_north -e "INSERT INTO barges (name) VALUES ('n1')"
    sql tenant-South1 -e "INSERT INTO barges (name) VALUES ('s1')"
    sql "$1" -e "INSERT INTO barges (name) VALUES ('north'),('south'),('gone')"
}
# What PHP answered for the model that names the connection `mysql` (mysql-own-connection/record.php).
export MYSQL_BUOYS="$repo/.github/mysql-own-connection/answers.json"
snapshot() {
    sql "$1" < crates/cognate-gen/src/mysql.sql | jq -cS 'select(.table != "migrations" and .kind != "view" and (.table // "" | startswith("cognate_") | not))'
}
snapshot source_schema > "$work/expected"
grep -q '"table":"posts"' "$work/expected"
test_rust() (
    set -e
    cd "$work/rust"
    export DB_DATABASE=rust_schema
    echo 'Building the Rust application'
    cargo build --bin clock-rust
    for pass in 1 2; do timeout 60 "$CARGO_TARGET_DIR/debug/clock-rust" migrate; done
    cat "$repo/.github/scripts/mysql-pool.rs" "$repo/.github/scripts/mysql-tenants.rs" >> src/mysql.rs
    tenant_rows rust_schema
    export QUEUE_CONNECTION=database DB_QUEUE_CONNECTION=mysql
    cargo test --lib mysql:: -- --nocapture
    # A setting that names a connection the application doesn't have stops its start.
    env -u DB_QUEUE_CONNECTION cargo test --lib -- --exact boot::a_connection_the_app_does_not_have_stops_the_start | tee "$work/start.rust"
    grep -q '^test result: ok. 1 passed' "$work/start.rust"
    sql rust_schema -e 'TRUNCATE barges'
)
test_go() (
    set -e
    cd "$work/go"
    export DB_DATABASE=go_schema
    echo 'Building the Go application'
    go build -o "$work/clock-go" .
    for pass in 1 2; do timeout 60 "$work/clock-go" migrate; done
    cp "$repo/.github/scripts/mysql-pool.go" bootstrap/mysql_pool_test.go
    cp "$repo/.github/scripts/mysql-tenants.go" bootstrap/mysql_tenants_test.go
    tenant_rows go_schema
    export QUEUE_CONNECTION=database DB_QUEUE_CONNECTION=mysql
    go test -count=1 -v ./bootstrap
    env -u DB_QUEUE_CONNECTION go test -count=1 -v . -run '^(TestAConnectionTheAppDoesNotHaveStopsTheStart|TestPHPsConnectionNameStartsTheApp)$' | tee "$work/start.go"
    [[ $(grep -c '^--- PASS: Test' "$work/start.go") == 2 ]]
    sql go_schema -e 'TRUNCATE barges'
    go test -count=1 -v ./php -run '^TestMySQLColumnValues$'
)
catalog() (
    set -e
    snapshot "$1_schema" > "$work/$1.catalog"
    diff -u "$work/expected" "$work/$1.catalog"
)
values() (
    set -e
    case $1 in
    rust) mysql_values rust "$CARGO_TARGET_DIR/debug/clock-rust" 18101 rust_schema ;;
    go) mysql_values go "$work/clock-go" 18102 go_schema ;;
    esac
)
# A target that fails doesn't keep the other one from being asked. What comes after a failure of its
# own isn't: the rows aren't the ones it starts from.
failed=()
for target in "${targets[@]}"; do
    for step in "test_$target" "catalog $target" "values $target"; do
        # Behind `||` the function would go on past a command that fails.
        set +e
        $step
        status=$?
        set -e
        if [[ $status != 0 ]]; then
            echo "MySQL $target: $step failed."
            failed+=("$target")
            break
        fi
    done
done
# The same application without a setting that names the central connection, and with one whose
# environment variable is empty when the application runs.
unnamed_app() {
    cp -a "$work/app" "$work/$1"
    printf '%s\n' '<?php' "$2" > "$work/$1/config/tenancy.php"
}
unnamed_app unnamed 'return [];'
unnamed_app blank "return ['database' => ['central_connection' => env('CENTRAL_DB', 'mysql')]];"
unnamed=(--php-facts "$work/mysql-facts.json" --database mysql:source_schema --decisions "$work/decisions.json")
unnamed_rust() (
    set -e
    "$CARGO_TARGET_DIR/debug/cargo-cognate" generate "$work/$1" "${unnamed[@]}" --untranslated 501 --name clock-rust --cognate-path "$repo/crates/cognate" --out "$work/$1-rust"
    cd "$work/$1-rust"
    cat "$repo/.github/scripts/mysql-pool.rs" "$repo/.github/scripts/mysql-tenants.rs" >> src/mysql.rs
    cargo test --lib mysql::tenants::a_connection_without_a_name_is_the_tenants -- --ignored --nocapture
)
unnamed_go() (
    set -e
    "$CARGO_TARGET_DIR/debug/cargo-cognate-go" cognate-go generate "$work/$1" "${unnamed[@]}" --untranslated 501 --name clock-go --out "$work/$1-go" --cognate-go-path "$repo/go"
    cd "$work/$1-go"
    cp "$repo/.github/scripts/mysql-pool.go" bootstrap/mysql_pool_test.go
    cp "$repo/.github/scripts/mysql-tenants.go" bootstrap/mysql_tenants_test.go
    CLOCK_UNNAMED=1 go test -count=1 -v ./bootstrap -run '^TestAConnectionWithoutANameIsTheTenants$'
)
wrong=()
for target in "${targets[@]}"; do
    if [[ " ${failed[*]} " == *" $target "* ]]; then continue; fi
    for app in unnamed blank; do
        export DB_DATABASE=${target}_schema APP_DEBUG=true CENTRAL_DB=
        sql "$DB_DATABASE" -e 'TRUNCATE barges'
        tenant_rows "$DB_DATABASE"
        # Behind `||` the function would go on past a command that fails.
        set +e
        "unnamed_$target" "$app"
        [[ $? == 0 ]] || wrong+=("$app-$target")
        set -e
    done
done
if [[ ${#wrong[@]} != 0 ]]; then
    echo "A connection without a name: ${wrong[*]} isn't PHP's."
fi
if [[ ${#wrong[@]} != 0 || ${#failed[@]} != 0 ]]; then
    echo "MySQL failed for: ${failed[*]} ${wrong[*]}"
    exit 1
fi
echo "MySQL catalog, migrations, connection pools and values agree: ${targets[*]}."
