# Sourced by test-mysql.sh after its private server is running. The model
# facts come from the SQLite workspace just like a normal Laravel project.
mysql_fixture() {
    cat > "$work/app/app/Models/Barge.php" <<'PHP'
<?php
namespace App\Models;
class Barge extends \Illuminate\Database\Eloquent\Model {
    public function entries(): \Illuminate\Database\Eloquent\Relations\HasMany {
        return $this->hasMany(Entry::class, 'name', 'name');
    }
}
PHP
    cat > "$work/app/app/Models/Entry.php" <<'PHP'
<?php
namespace App\Models;
class Entry extends \Illuminate\Database\Eloquent\Model { public $timestamps = false; }
PHP
    cat > "$work/app/app/Models/Sample.php" <<'PHP'
<?php
namespace App\Models;
class Sample extends \Illuminate\Database\Eloquent\Model {}
PHP
    cat > "$work/app/app/Models/Decoded.php" <<'PHP'
<?php
namespace App\Models;
class Decoded extends \Illuminate\Database\Eloquent\Model {
    protected $table = 'samples';
    protected $casts = ['payload'=>'array'];
}
PHP
    cat > "$work/app/app/Http/Controllers/BargeController.php" <<'PHP'
<?php
namespace App\Http\Controllers;
use App\Models\Barge;
use App\Models\Entry;
use Illuminate\Http\Request;
class BargeController {
    public function lookup(Request $request) { return response()->json(Barge::where('name', $request->input('name'))->first()); }
    public function property(Request $request) { return response()->json(Barge::where('name', $request->name)->first()); }
    public function byCount() { return Barge::withCount('entries')->orderBy('id')->get(); }
    private function drop(mixed $value): int { return Entry::where('name', $value)->delete(); }
    public function helper(Request $request) { return response()->json($this->drop($request->input('name'))); }
    public function relation(Request $request) {
        $barge = Barge::where('name', 'Beta')->firstOrFail();
        return response()->json($barge->entries()->where('name', $request->input('name'))->delete());
    }
    public function show(Barge $barge) { return response()->json($barge); }
    public function destroy(Barge $barge) { $barge->delete(); return response()->noContent(); }
    public function text() { return response()->json(Barge::where('name','CAFE')->first()); }
    public function pattern() { return response()->json(Barge::where('name','like','CAFE%')->get()); }
    public function shared() { return response()->json(Barge::where('id',1)->sharedLock()->get()); }
    public function exclusive() { return response()->json(Barge::where('id',1)->lockForUpdate()->get()); }
    public function same() { return response()->json(Entry::where('id',1)->update(['name'=>'Café'])); }
    public function change() { return response()->json(Entry::where('id',1)->update(['name'=>'New'])); }
    public function raw() { return \App\Models\Sample::all(); }
    public function byName(Barge $barge) { return response()->json($barge); }
    public function decoded() { return \App\Models\Decoded::all(); }
    public function gap() { return response()->json(Barge::where('id',2)->update(['updated_at'=>'2026-03-29 02:30:00.654321'])); }
    public function fold() { return response()->json(Barge::where('id',2)->update(['updated_at'=>'2026-10-25 02:30:00.654321'])); }
    public function instant() { return response()->json(Barge::where('id',2)->update(['updated_at'=>'2026-03-29 03:00:00.123456'])); }
    public function pair() { return response()->json(Entry::upsert([['id'=>5,'name'=>'Five','slug'=>'five'],['id'=>6,'slug'=>'beta','name'=>'Mixed']],['id'],['name'])); }
    public function insertRow() { return response()->json(Entry::upsert([['id'=>3,'slug'=>'gamma','name'=>'Gamma']],['id'],['name'])); }
    public function replaceRow() { return response()->json(Entry::upsert([['id'=>3,'slug'=>'gamma','name'=>'Third']],['id'],['name'])); }
    public function conflict() { return response()->json(Entry::upsert([['id'=>4,'slug'=>'beta','name'=>'Other']],['id'],['name'])); }
    public function batch() { return response()->json(Entry::upsert([['id'=>1,'name'=>'Other']],['id'],['name'])); }
    public function unsafeWrite() { Entry::where('id',1)->delete(); return Barge::all(); }
}
PHP
    jq '
      (.laravel.models[] | select(.class=="App\\Models\\Barge")) as $barge |
      (.laravel.routes[] | select(.action=="App\\Http\\Controllers\\BargeController@rename")) as $route |
      .laravel.models=[
        ($barge | .raw.relations=[{"name":"entries","type":"HasMany","related":"App\\Models\\Entry"}]),
        (["Sample","Decoded"][] as $type | $barge | .class=("App\\Models\\"+$type)
           | .raw.class=.class | .raw.table="samples" | .raw.relations=[]
           | .raw.attributes |= map(if .name=="name" then .name="payload" | .type="text" | .nullable=true
             | .cast=(if $type=="Decoded" then "array" else null end) else . end)),
        ($barge | .class="App\\Models\\Entry" | .raw.class=.class | .raw.table="entries"
           | .raw.relations=[] | .raw.attributes |= (map(select(.name=="name" or .name=="id")) + [(.[]|select(.name=="name")|.name="slug"|.unique=true)]))
      ] |
      .laravel.routes=(["show","destroy","text","pattern","shared","exclusive","same","change","batch","unsafeWrite","gap","fold","instant","insertRow","replaceRow","conflict","pair","raw","decoded","byName","lookup","property","byCount","helper","relation"]
        | to_entries | map(.key as $i | .value as $act | $route |
          .order=$i | .action=("App\\Http\\Controllers\\BargeController@"+$act) |
          .method=(if $i==1 then "DELETE" elif ($i>=6 and $i<=16) or $i>=20 then "POST" else "GET|HEAD" end) |
          if $act=="byName" then .bindings[0].field="name" | .bindings[0].field_from="route" | .uri="api/key/{barge}"
          elif $i>1 then .bindings=[] | .uri=("api/check/"+$act) else . end))
    ' "$fixture/php-facts.json" > "$work/mysql-facts.json"
}

# Expected values captured with Laravel and PDO MySQL. Test HTTP bytes as
# well as the stored rows: a 501 after a partial write is still a failure.
mysql_values() (
    local target=$1 bin=$2 port=$3 schema=$4
    local base="http://127.0.0.1:$port/api" file="$work/body-$target" pid
    cd "$work/$target"
    export DB_DATABASE="$schema" DB_TIMEZONE=Europe/Berlin
    sql "$schema" <<'SQL'
SET SESSION time_zone = 'Europe/Berlin';
INSERT INTO barges VALUES (1,'Café','2026-10-25 02:30:00.654321','2026-03-29 01:59:59.123456'),(2,'Beta',NULL,NULL);
INSERT INTO samples VALUES (1,'{"long":2,"a":1}',NULL,NULL),(2,'{}',NULL,NULL),(3,NULL,NULL,NULL);
INSERT INTO entries VALUES (1,'Café','cafe'), (2,'Beta','beta');
SQL
    SERVER_PORT="$port" SERVER_HOST=127.0.0.1 "$bin" > "$work/$target-server.log" 2>&1 &
    pid=$!
    trap 'if kill -0 "$pid" 2>/dev/null; then kill -TERM "$pid"; fi; wait "$pid" || :' EXIT
    for attempt in {1..60}; do
        kill -0 "$pid"
        if curl --max-time 1 -s -o /dev/null "$base/"; then break; fi
        sleep .25
    done
    check() {
        local code
        local body=()
        if [[ $# == 5 ]]; then body=(-H 'Content-Type: application/json' --data "$5"); fi
        code=$(curl -sS --max-time 10 -H 'Accept: application/json' "${body[@]}" -X "$1" -o "$file" -w '%{http_code}' "$base/$2")
        if [[ $code != "$3" ]] || { [[ $# == 4 || -n ${4:-} ]] && ! printf '%s' "$4" | cmp -s - "$file"; }; then
            echo "MySQL $target $1 $2: got $code, expected $3 and the PHP response" >&2
            exit 1
        fi
    }
    local row='{"id":1,"name":"Caf\u00e9","created_at":"2026-10-25T02:30:00.654321Z","updated_at":"2026-03-29T01:59:59.123456Z"}'
    for key in 1 01 1x 1.0 1e0; do check GET "barges/$key" 200 "$row"; done
    check GET barges/9 404
    for key in cafe CAFE caf%C3%A9 CAFE%20; do check GET "key/$key" 200 "$row"; done
    check GET key/missing 404
    check GET check/text 200 "$row"
    for action in lookup property; do
        check POST "check/$action" 200 "$row" '{"name":"CAFE"}'
        for value in 0 5 -5 1.5 true false; do
            check POST "check/$action" 501 '' "{\"name\":$value}"
        done
    done
    check POST check/byCount 501
    check POST check/helper 501 '' '{"name":0}'
    check POST check/relation 501 '' '{"name":0}'
    [[ $(sql "$schema" -e 'SELECT COUNT(*) FROM entries') == 2 ]]
    for action in pattern shared exclusive; do check GET "check/$action" 200 "[$row]"; done
    check GET check/raw 200 '[{"id":1,"payload":"{\"a\": 1, \"long\": 2}","created_at":null,"updated_at":null},{"id":2,"payload":"{}","created_at":null,"updated_at":null},{"id":3,"payload":null,"created_at":null,"updated_at":null}]'
    check GET check/decoded 200 '[{"id":1,"payload":{"a":1,"long":2},"created_at":null,"updated_at":null},{"id":2,"payload":[],"created_at":null,"updated_at":null},{"id":3,"payload":null,"created_at":null,"updated_at":null}]'
    check POST check/same 200 0
    check POST check/change 200 1
    check POST check/change 200 0
    check POST check/batch 501
    check POST check/unsafeWrite 501
    [[ $(sql "$schema" -e 'SELECT name FROM entries WHERE id=1') == New ]]
    check POST check/pair 200 3
    check POST check/pair 200 0
    check POST check/insertRow 200 1
    check POST check/insertRow 200 0
    check POST check/replaceRow 200 2
    check POST check/conflict 200 2
    [[ $(sql "$schema" -e 'SELECT GROUP_CONCAT(CONCAT(id,"=",name) ORDER BY id) FROM entries') == '1=New,2=Other,3=Third,5=Five' ]]
    # The gap must fail in MySQL before any change. Check the stored
    # instant as well as the wall time during the repeated hour.
    stored() {
        sql "$schema" -e "SET SESSION time_zone='Europe/Berlin'; SELECT CONCAT(updated_at,' ',UNIX_TIMESTAMP(updated_at)) FROM barges WHERE id=2"
    }
    check POST check/gap 500
    [[ $(stored) == NULL ]]
    check POST check/fold 200 1
    [[ $(stored) == '2026-10-25 02:30:00.654321 1792888200.654321' ]]
    check POST check/instant 200 1
    [[ $(stored) == '2026-03-29 03:00:00.123456 1774746000.123456' ]]
    check DELETE barges/2 204 ''
    check DELETE barges/2 404
    [[ $(sql "$schema" -e 'SELECT id FROM barges ORDER BY id') == 1 ]]
    # Legacy rows may have been written with a different SQL mode.
    sql "$schema" <<'SQL'
SET SESSION sql_mode = '';
INSERT INTO barges VALUES (7,'Zero','0000-00-00 00:00:00',NULL),
    (18446744073709551615,'Large',NULL,NULL);
SQL
    check GET key/Zero 501
    check GET key/Large 501
    echo "MySQL $target HTTP values and stored rows agree."
)
