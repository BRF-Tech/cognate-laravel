# Sourced by test-mysql.sh after its private server is running. The model
# facts come from the SQLite workspace just like a normal Laravel project.
mysql_fixture() {
    cat > "$work/app/app/Models/Barge.php" <<'PHP'
<?php
namespace App\Models;
class Barge extends \Illuminate\Database\Eloquent\Model {
    public function badges(): \Illuminate\Database\Eloquent\Relations\MorphMany {
        return $this->morphMany(Badge::class, 'owner');
    }
    public function entries(): \Illuminate\Database\Eloquent\Relations\HasMany {
        return $this->hasMany(Entry::class, 'name', 'name');
    }
    public function scopePublished($query) {
        return $query->where(fn ($q) => $q->where('name', 'Missing')->orWhereNull('updated_at'));
    }
}
PHP
    cat > "$work/app/app/Models/Badge.php" <<'PHP'
<?php
namespace App\Models;
class Badge extends \Illuminate\Database\Eloquent\Model {
    public $timestamps = false;
    public function owner(): \Illuminate\Database\Eloquent\Relations\MorphTo {
        return $this->morphTo();
    }
}
PHP
    # The barges of the application's own database, in a tenant too.
    cat > "$work/app/app/Models/Quay.php" <<'PHP'
<?php
namespace App\Models;
class Quay extends \Illuminate\Database\Eloquent\Model {
    protected $table = 'barges';
    protected $fillable = ['name'];
    public function getConnectionName(): ?string {
        return config('tenancy.database.central_connection');
    }
}
PHP
    # A model that names the connection `mysql`, and one of the same table that names none.
    cp "$repo/.github/mysql-own-connection/"{Buoy,Raft}.php "$work/app/app/Models/"
    cp "$repo/.github/mysql-own-connection/BuoyController.php" "$work/app/app/Http/Controllers/"
    # Another model of those rows, whose observer writes a row that names no connection: PHP writes
    # that one to the database current at the time.
    mkdir -p "$work/app/app/Observers" "$work/app/app/Support"
    cat > "$work/app/app/Models/Berth.php" <<'PHP'
<?php
namespace App\Models;
use Illuminate\Database\Eloquent\Attributes\ObservedBy;
#[ObservedBy(\App\Observers\BerthObserver::class)]
class Berth extends \Illuminate\Database\Eloquent\Model {
    protected $table = 'barges';
    protected $fillable = ['name'];
    public function getConnectionName(): ?string {
        return config('tenancy.database.central_connection');
    }
}
PHP
    cat > "$work/app/app/Models/Mark.php" <<'PHP'
<?php
namespace App\Models;
class Mark extends \Illuminate\Database\Eloquent\Model {
    protected $table = 'barges';
    protected $fillable = ['name'];
}
PHP
    cat > "$work/app/app/Observers/BerthObserver.php" <<'PHP'
<?php
namespace App\Observers;
use App\Models\Berth;
use App\Models\Quay;
use App\Support\Logbook;
class BerthObserver {
    public function created(Berth $berth): void {
        if ($berth->name === 'refused') { throw new \RuntimeException('refused'); }
        if ($berth->name === 'double') { Quay::query()->updateOrCreate(['name' => 'beside'], ['name' => 'beside']); }
        // Names those databases have: the first a tenant's, the second the application's own.
        if ($berth->name === 'clash') { Logbook::note('n1'); }
        if ($berth->name === 'homeclash') { Logbook::note('north'); }
        Logbook::note('opened '.$berth->name);
    }
    public function updated(Berth $berth): void { Logbook::note('changed '.$berth->name); }
}
PHP
    cat > "$work/app/app/Support/Logbook.php" <<'PHP'
<?php
namespace App\Support;
use App\Models\Mark;
class Logbook {
    public static function note(string $text): void { Mark::query()->create(['name' => $text]); }
}
PHP
    cat > "$work/app/config/tenancy.php" <<'PHP'
<?php
return [
    'database' => ['central_connection' => env('DB_CONNECTION', 'mysql')],
    'bootstrappers' => [
        \Stancl\Tenancy\Bootstrappers\DatabaseTenancyBootstrapper::class,
        \Stancl\Tenancy\Bootstrappers\QueueTenancyBootstrapper::class,
    ],
];
PHP
    cat > "$work/app/app/Models/Entry.php" <<'PHP'
<?php
namespace App\Models;
class Entry extends \Illuminate\Database\Eloquent\Model { public $timestamps = false; }
PHP
    cat > "$work/app/app/Models/Sample.php" <<'PHP'
<?php
namespace App\Models;
class Sample extends \Illuminate\Database\Eloquent\Model {
    public function scopePublished($query) {
        return $query->where(fn ($q) => $q->where('id', 9)->orWhereNotNull('payload'));
    }
}
PHP
    cat > "$work/app/app/Models/Decoded.php" <<'PHP'
<?php
namespace App\Models;
class Decoded extends \Illuminate\Database\Eloquent\Model {
    protected $table = 'samples';
    protected $casts = ['payload'=>'array'];
    protected $fillable = ['payload'];
}
PHP
    mkdir -p "$work/app/app/Http/Middleware" "$work/app/resources/views"
    cat > "$work/app/app/Http/Middleware/RefuseSent.php" <<'PHP'
<?php
namespace App\Http\Middleware;
use App\Models\Barge;
use Closure;
use Illuminate\Http\Request;
class RefuseSent {
    public function handle(Request $request, Closure $next) {
        if (Barge::where('name', $request->input('name'))->exists()) { abort(403); }
        return $next($request);
    }
}
PHP
    cat > "$work/app/app/Http/Middleware/RefuseNamed.php" <<'PHP'
<?php
namespace App\Http\Middleware;
use App\Models\Barge;
use Closure;
use Illuminate\Http\Request;
class RefuseNamed {
    public function handle(Request $request, Closure $next) {
        $name = $request->header('X-Name');
        if (! $name) { abort(401); }
        if (Barge::where('name', $name)->exists()) { abort(403); }
        return $next($request);
    }
}
PHP
    # A tenancy as stancl/tenancy's: the generated app asks PHP where the tenant's database is.
    cat > "$work/app/app/Http/Middleware/EnterHarbor.php" <<'PHP'
<?php
namespace App\Http\Middleware;
use App\Models\Barge;
use Closure;
use Illuminate\Http\Request;
class EnterHarbor {
    public function handle(Request $request, Closure $next) {
        $name = $request->header('X-Harbor');
        if (! $name) { abort(401); }
        $harbor = Barge::where('name', $name)->first();
        if (! $harbor) { abort(404); }
        tenancy()->initialize($harbor);
        return $next($request);
    }
}
PHP
    # A job that carries its tenant (stancl's bootstrapper), in the central database's queue.
    mkdir -p "$work/app/app/Jobs"
    cat > "$work/app/app/Jobs/MoveBarge.php" <<'PHP'
<?php
namespace App\Jobs;
use App\Models\Barge;
use Illuminate\Bus\Queueable;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Bus\Dispatchable;
use Illuminate\Queue\InteractsWithQueue;
use Illuminate\Queue\SerializesModels;
class MoveBarge implements ShouldQueue {
    use Dispatchable, InteractsWithQueue, Queueable, SerializesModels;
    public function __construct(public int $barge) {}
    public function handle(): void {
        Barge::where('id', $this->barge)->update(['name' => 'moved']);
        if ($this->barge === 1) { throw new \RuntimeException('The barge is stuck.'); }
    }
    public function failed(\Throwable $e): void {
        Barge::where('id', 2)->update(['name' => 'stuck']);
    }
}
PHP
    cat > "$work/app/config/queue.php" <<'PHP'
<?php
return [
    'default' => env('QUEUE_CONNECTION', 'sync'),
    'connections' => [
        'sync' => ['driver' => 'sync'],
        'database' => [
            'driver' => 'database',
            'connection' => env('DB_QUEUE_CONNECTION'),
            'table' => 'jobs',
            'queue' => 'default',
            'retry_after' => 60,
            'after_commit' => false,
        ],
    ],
];
PHP
    printf '%s\n' '@foreach ($barges as $barge)' '@foreach ($barge->entries as $entry)' '<p>{{ $barge->id }} {{ $entry->id }}</p>' '@endforeach' '@endforeach' > "$work/app/resources/views/entries.blade.php"
    cat > "$work/app/app/Http/Controllers/BargeController.php" <<'PHP'
<?php
namespace App\Http\Controllers;
use App\Models\Barge;
use App\Models\Berth;
use App\Models\Entry;
use App\Models\Mark;
use App\Models\Quay;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\DB;
class BargeController {
    public function lookup(Request $request) { return response()->json(Barge::where('name', $request->input('name'))->first()); }
    public function property(Request $request) { return response()->json(Barge::where('name', $request->name)->first()); }
    public function badges() { return response()->json(Barge::with('badges')->orderBy('id')->get()); }
    public function owners() { return response()->json(\App\Models\Badge::with('owner')->orderBy('id')->get()); }
    public function byCount() { return Barge::withCount('entries')->orderBy('id')->get(); }
    private function drop(mixed $value): int { return Entry::where('name', $value)->delete(); }
    public function helper(Request $request) { return response()->json($this->drop($request->input('name'))); }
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
    public function refusesent() { return response()->json(['passed'=>true]); }
    public function harbor() { return response()->json(Barge::all()); }
    public function quays() { return response()->json(\App\Models\Quay::all()); }
    public function quayon() { return response()->json([Quay::on('mysql')->find(2)]); }
    public function quayonwhere() { return response()->json([Quay::on('mysql')->where('id', 2)->first()]); }
    public function quaycount() { return response()->json(Quay::where('id', Barge::where('name', 'n1')->count())->update(['name'=>'counted'])); }
    public function quaygiven() { return response()->json(Quay::where('id', 2)->update(['name'=>Barge::where('id', 1)->firstOrFail()->name])); }
    public function quaynamed() { Quay::firstOrCreate(['name'=>Barge::where('id', 1)->firstOrFail()->name]); return response()->noContent(); }
    public function quayset() { return response()->json(Quay::where('id', 2)->update(['name'=>'set'])); }
    public function quaydrop() { return response()->json(Quay::where('id', 2)->delete()); }
    public function quayfirst() { Quay::firstOrCreate(['name'=>'first']); return response()->noContent(); }
    public function quayupsert() { Quay::updateOrCreate(['name'=>'south'], ['name'=>'renamed']); return response()->noContent(); }
    public function quaygone() { $quay = Quay::where('id', 2)->firstOrFail(); $quay->delete(); return response()->noContent(); }
    public function quayundone() {
        DB::transaction(function () {
            Barge::where('id', 1)->update(['name'=>'lost']);
            Quay::where('id', 2)->update(['name'=>'kept']);
            Quay::firstOrCreate(['name'=>'too']);
            throw new \RuntimeException('undone');
        });
        return response()->noContent();
    }
    public function centralundone() {
        DB::transaction(function () {
            Barge::where('id', 1)->update(['name'=>'lost']);
            Quay::where('id', 2)->update(['name'=>'lost too']);
            throw new \RuntimeException('undone');
        });
        return response()->noContent();
    }
    public function quaymade() { Quay::create(['name'=>'made']); return response()->noContent(); }
    public function quayfilled() { $quay = Quay::where('id', 2)->firstOrFail(); $quay->update(['name'=>'filled']); return response()->noContent(); }
    public function quaysaved() { $quay = Quay::where('id', 2)->firstOrFail(); $quay->name = 'saved'; $quay->save(); return response()->noContent(); }
    public function quayforced() { $quay = Quay::where('id', 2)->firstOrFail(); $quay->forceFill(['name'=>'forced'])->save(); return response()->noContent(); }
    public function quaydraft() { $quay = Quay::firstOrNew(['name'=>'draft']); $quay->save(); return response()->noContent(); }
    public function quayread() { $quay = Quay::where('id', 2)->firstOrFail(); $quay->refresh(); return response()->json([$quay]); }
    public function quaybarge() { Mark::on('mysql')->updateOrCreate(['name'=>'named'], ['name'=>'named']); return response()->noContent(); }
    public function quaybargenew() {
        $barge = Mark::on('mysql')->firstOrCreate(['name'=>'named']);
        if (! $barge->wasRecentlyCreated) { abort(409); }
        return response()->noContent();
    }
    public function quaybargeold() {
        $barge = Mark::on('mysql')->firstOrCreate(['name'=>'south']);
        if ($barge->wasRecentlyCreated) { abort(409); }
        return response()->noContent();
    }
    public function quayoutside() {
        $inside = tenancy()->central(function () { return tenancy()->initialized; });
        if ($inside) { abort(409); }
        $key = tenancy()->central(function () { return tenant()?->getTenantKey(); });
        if ($key !== null) { abort(410); }
        if (! tenancy()->initialized) { abort(411); }
        return response()->noContent();
    }
    public function quaymove() {
        tenancy()->central(function () { \App\Jobs\MoveBarge::dispatch(2); });
        \App\Jobs\MoveBarge::dispatch(3);
        return response()->noContent();
    }
    public function quaylost() {
        try {
            tenancy()->central(function () { if (Quay::where('id', 2)->exists()) { abort(409); } });
        } catch (\Throwable $e) {
            Barge::where('id', 1)->update(['name'=>'lost']);
            return response()->noContent();
        }
        return response()->noContent();
    }
    public function quaylostnew() {
        try {
            tenancy()->central(function () { Quay::where('id', 9)->firstOrFail(); });
        } catch (\Throwable $e) {
            Mark::query()->create(['name'=>'lost']);
            return response()->noContent();
        }
        return response()->noContent();
    }
    public function quaylostsave() {
        try {
            tenancy()->central(function () { if (Quay::where('id', 2)->exists()) { throw new \RuntimeException('lost'); } });
        } catch (\Throwable $e) {
            $barge = Barge::where('id', 1)->firstOrFail();
            $barge->name = 'lost';
            $barge->save();
            return response()->noContent();
        }
        return response()->noContent();
    }
    public function quaylostdrop() {
        try {
            tenancy()->central(function () { $this->leave(); });
        } catch (\Throwable $e) {
            Barge::where('id', 1)->delete();
            return response()->noContent();
        }
        return response()->noContent();
    }
    private function leave(): void { if (Quay::where('id', 2)->exists()) { abort(409); } }
    public function quaycaught() {
        try {
            tenancy()->central(function () { if (Quay::where('id', 2)->exists()) { abort(409); } });
        } catch (\Throwable $e) {
            return response()->json(['caught'=>true], 418);
        }
        return response()->noContent();
    }
    public function berthmade() { Berth::query()->updateOrCreate(['name'=>'made'], ['name'=>'made']); return response()->noContent(); }
    public function berthchanged() { Berth::query()->updateOrCreate(['name'=>'south'], ['name'=>'renamed']); return response()->noContent(); }
    public function berthdouble() { Berth::query()->updateOrCreate(['name'=>'double'], ['name'=>'double']); return response()->noContent(); }
    public function berthclash() { Berth::query()->updateOrCreate(['name'=>'clash'], ['name'=>'clash']); return response()->noContent(); }
    public function berthrefused() { Berth::query()->updateOrCreate(['name'=>'refused'], ['name'=>'refused']); return response()->noContent(); }
    public function berthundone() {
        DB::transaction(function () {
            Berth::query()->updateOrCreate(['name'=>'kept'], ['name'=>'kept']);
            throw new \RuntimeException('undone');
        });
        return response()->noContent();
    }
    public function berthcentral() {
        tenancy()->central(function () {
            DB::transaction(function () {
                Berth::query()->updateOrCreate(['name'=>'lost'], ['name'=>'lost']);
                throw new \RuntimeException('undone');
            });
        });
        return response()->noContent();
    }
    public function berthnew() { $berth = Berth::query()->firstOrNew(['name'=>'new']); $berth->save(); return response()->noContent(); }
    public function berthsaved() { $berth = Berth::query()->firstOrNew(['name'=>'south']); $berth->name = 'saved'; $berth->save(); return response()->noContent(); }
    public function homemade() { Berth::query()->updateOrCreate(['name'=>'made'], ['name'=>'made']); return response()->noContent(); }
    public function homechanged() { Berth::query()->updateOrCreate(['name'=>'south'], ['name'=>'renamed']); return response()->noContent(); }
    public function homeundone() {
        DB::transaction(function () {
            Berth::query()->updateOrCreate(['name'=>'lost'], ['name'=>'lost']);
            throw new \RuntimeException('undone');
        });
        return response()->noContent();
    }
    public function homeclash() { Berth::query()->updateOrCreate(['name'=>'homeclash'], ['name'=>'homeclash']); return response()->noContent(); }
    public function homeclashed() {
        DB::transaction(function () { Berth::query()->updateOrCreate(['name'=>'homeclash'], ['name'=>'homeclash']); });
        return response()->noContent();
    }
    public function homesaved() { $berth = Berth::query()->firstOrNew(['name'=>'south']); $berth->name = 'saved'; $berth->save(); return response()->noContent(); }
    public function movefirst() { \App\Jobs\MoveBarge::dispatch(1); return response()->noContent(); }
    public function movesecond() { \App\Jobs\MoveBarge::dispatch(2); return response()->noContent(); }
    public function movethird() { \App\Jobs\MoveBarge::dispatch(3); return response()->noContent(); }
    public function refusenamed() { return response()->json(['passed'=>true]); }
    public function lazypage() { return view('entries', ['barges'=>Barge::orderBy('name')->get()]); }
    public function loadedpage() { return view('entries', ['barges'=>Barge::with('entries')->orderBy('id')->get()]); }
    public function optional(Request $request) {
        $data = $request->validate(['payload'=>'nullable|array']);
        $made = \App\Models\Decoded::create($data);
        return response()->json(['payload'=>$made->payload]);
    }
    public function ornull() { return response()->json(Barge::published()->get()); }
    public function ornotnull() { return response()->json(\App\Models\Sample::published()->get()); }
    public function unsafeWrite() { Entry::where('id',1)->delete(); return Barge::all(); }
}
PHP
    local buoys
    buoys=$(sed -nE 's/^ *public function ([a-z]+)\(\)$/\1/p' "$repo/.github/mysql-own-connection/BuoyController.php" | paste -sd ' ')
    jq --arg buoys "$buoys" '
      (.laravel.models[] | select(.class=="App\\Models\\Barge")) as $barge |
      (.laravel.routes[] | select(.action=="App\\Http\\Controllers\\BargeController@rename")) as $route |
      .laravel.models=[
        ($barge | .raw.relations=[{"name":"entries","type":"HasMany","related":"App\\Models\\Entry"},
           {"name":"badges","type":"MorphMany","related":"App\\Models\\Badge"}]),
        ($barge | .class="App\\Models\\Badge" | .raw.class=.class | .raw.table="badges"
           | .raw.relations=[{"name":"owner","type":"MorphTo","related":"App\\Models\\Badge"}]
           | .raw.attributes |= [(.[]|select(.name=="id")), (.[]|select(.name=="name")|.name="owner_type"),
             (.[]|select(.name=="id")|.name="owner_id"|.increments=false|.unique=false)]),
        (["Sample","Decoded"][] as $type | $barge | .class=("App\\Models\\"+$type)
           | .raw.class=.class | .raw.table="samples" | .raw.relations=[]
           | .raw.attributes |= map(if .name=="name" then .name="payload" | .type="text" | .nullable=true
             | .cast=(if $type=="Decoded" then "array" else null end) else . end)),
        ($barge | .class="App\\Models\\Quay" | .raw.class=.class | .raw.relations=[]),
        (["Buoy","Raft"][] as $type | $barge | .class=("App\\Models\\"+$type) | .raw.class=.class | .raw.table="buoys"
           | .raw.relations=([{"name":"above","type":"BelongsTo","related":"App\\Models\\Buoy"}]
             + if $type=="Buoy" then [{"name":"below","type":"HasMany","related":"App\\Models\\Buoy"}] else [] end)
           | .raw.attributes |= [(.[]|select(.name=="id")), (.[]|select(.name=="name")),
             (.[]|select(.name=="id")|.name="buoy_id"|.increments=false|.unique=false|.nullable=true|.cast=null)]),
        ($barge | .class="App\\Models\\Mark" | .raw.class=.class | .raw.relations=[]),
        ($barge | .class="App\\Models\\Berth" | .raw.class=.class | .raw.relations=[]
           | .raw.observers=(["created","updated"] | map({event:., observer:["App\\Observers\\BerthObserver@"+.]}))),
        ($barge | .class="App\\Models\\Entry" | .raw.class=.class | .raw.table="entries"
           | .raw.relations=[] | .raw.attributes |= (map(select(.name=="name" or .name=="id")) + [(.[]|select(.name=="name")|.name="slug"|.unique=true)]))
      ] |
      .laravel.routes=(["show","destroy","text","pattern","shared","exclusive","same","change","batch","unsafeWrite","gap","fold","instant","insertRow","replaceRow","conflict","pair","raw","decoded","byName","lookup","property","byCount","helper","optional","refusesent","refusenamed","lazypage","loadedpage","badges","owners","harbor","quays","ornull","ornotnull","quayon","quayonwhere","quaycount","quaygiven","quaynamed","quayset","quaydrop","quayfirst","quayupsert","quaygone","quayundone","quaymade","quayfilled","quaysaved","quayforced","quaydraft","quayread","centralundone","movefirst","movesecond","movethird","berthmade","berthchanged","berthdouble","berthclash","berthrefused","berthundone","berthcentral","berthnew","berthsaved","homemade","homechanged","homeundone","homeclash","homeclashed","homesaved","quaybarge","quaybargenew","quaybargeold","quayoutside","quaymove","quaylost","quaylostnew","quaylostsave","quaylostdrop","quaycaught"]
        | to_entries | map(.key as $i | .value as $act | $route |
          .order=$i | .action=("App\\Http\\Controllers\\BargeController@"+$act) |
          (if $act=="refusesent" then .middleware+=["App\\Http\\Middleware\\RefuseSent"]
           elif $act=="refusenamed" then .middleware+=["App\\Http\\Middleware\\RefuseNamed"]
           elif $act=="harbor" or $act=="movefirst" or $act=="movesecond" or ($act | startswith("quay") or startswith("berth")) then .middleware+=["App\\Http\\Middleware\\EnterHarbor"] else . end) |
          .method=(if $i==1 then "DELETE" elif ($i>=6 and $i<=16) or $i>=20 then "POST" else "GET|HEAD" end) |
          if $act=="byName" then .bindings[0].field="name" | .bindings[0].field_from="route" | .uri="api/key/{barge}"
          elif $i>1 then .bindings=[] | .uri=("api/check/"+$act) else . end)) |
      .laravel.routes += ((.laravel.routes | length) as $after
        | [("harbor","open") as $at | ($buoys | split(" "))[] | [$at, .]] | to_entries | map(($after + .key) as $i | .value as [$at, $act] | $route |
          .order=$i | .action=("App\\Http\\Controllers\\BuoyController@"+$act) | .method="POST" | .bindings=[] | .uri="api/buoys/\($at)/\($act)" |
          if $at=="harbor" then .middleware+=["App\\Http\\Middleware\\EnterHarbor"] else . end))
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
        if [[ -n ${5:-} ]]; then body=(-H 'Content-Type: application/json' --data "$5"); fi
        if [[ -n ${6:-} ]]; then body+=(-H "$6"); fi
        code=$(curl -sS --max-time 10 -H 'Accept: application/json' "${body[@]}" -X "$1" -o "$file" -w '%{http_code}' "$base/$2")
        if [[ $code != "$3" ]] || { [[ $# == 4 || -n ${4:-} ]] && ! printf '%s' "$4" | cmp -s - "$file"; }; then
            echo "MySQL $target $1 $2: got $code, expected $3 and the PHP response: $(head -c 300 "$file")" >&2
            exit 1
        fi
    }
    local row='{"id":1,"name":"Caf\u00e9","created_at":"2026-10-25T02:30:00.654321Z","updated_at":"2026-03-29T01:59:59.123456Z"}'
    for key in 1 01 1x 1.0 1e0; do check GET "barges/$key" 200 "$row"; done
    # MySQL can match a noncanonical type on the parent side. PHP retains
    # its spelling in JSON and resolves class names only on the inverse side.
    if [[ $target == rust ]]; then
        local parent='{"id":2,"name":"Beta","created_at":null,"updated_at":null'
        local tag encoded badge
        for tag in 'app\models\barge' 'App\Models\Barge ' 'App\Models\Bárge' ''; do
            sql "$schema" -e "REPLACE INTO badges VALUES (1,UNHEX('$(printf '%s' "$tag" | od -An -tx1 | tr -d ' \n')'),2)"
            encoded=$(printf '%s' "$tag" | jq -aRs .)
            badge="{\"id\":1,\"owner_type\":$encoded,\"owner_id\":2"
            if [[ -z $tag ]]; then
                check POST check/owners 501
            else
                check POST check/badges 200 "[${row%?},\"badges\":[]},$parent,\"badges\":[$badge}]}]"
                if [[ $tag == 'app\models\barge' ]]; then
                    check POST check/owners 200 "[$badge,\"owner\":$parent}}]"
                else
                    check POST check/owners 500
                fi
            fi
            [[ $(sql "$schema" -e 'SELECT CONCAT(owner_type,"!") FROM badges WHERE id=1') == "$tag!" ]]
        done
    fi
    check GET barges/9 404
    for key in cafe CAFE caf%C3%A9 CAFE%20; do check GET "key/$key" 200 "$row"; done
    check GET key/missing 404
    check GET check/text 200 "$row"
    for action in lookup property; do
        check POST "check/$action" 200 "$row" '{"name":"CAFE"}'
        # A number compares the names as numbers, and a name without one is 0.
        for value in 0 false; do check POST "check/$action" 200 "$row" "{\"name\":$value}"; done
        for value in 5 -5 1.5 true; do check POST "check/$action" 200 '{}' "{\"name\":$value}"; done
    done
    check POST check/byCount 501
    # PHP answers 403 to the number 5 where a name starts with it.
    for value in 5 '"5"' '"CAFE"'; do check POST check/refusesent 501 '' "{\"name\":$value}"; done
    check POST check/refusenamed 401
    for name in 5 none; do check POST check/refusenamed 200 '{"passed":true}' '' "X-Name: $name"; done
    for name in Beta CAFE cafe; do check POST check/refusenamed 403 '' '' "X-Name: $name"; done
    # PHP reads each barge's entries where the view does, by the collation; `with()` by the text.
    sql "$schema" -e "UPDATE entries SET name='CAFE' WHERE id=1"
    check POST check/lazypage 501
    check POST check/loadedpage 200
    [[ $(tr -d '\n ' < "$file") == '<p>22</p>' ]]
    sql "$schema" -e "UPDATE entries SET name='Café' WHERE id=1"
    check POST check/loadedpage 200
    [[ $(tr -d '\n ' < "$file") == '<p>11</p><p>22</p>' ]]
    if [[ $target == rust ]]; then
        check POST check/optional 200 '{"payload":{"b":1,"a":{"x":null}}}' '{"payload":{"b":1.0,"a":{"x":null}}}'
        check POST check/optional 200 '{"payload":null}' '{"payload":null}'
        sql "$schema" -e 'DELETE FROM samples WHERE id>3'
    fi
    # A strict session refuses a delete that reads the names as numbers.
    check POST check/helper 500 '' '{"name":0}'
    [[ $(sql "$schema" -e 'SELECT COUNT(*) FROM entries') == 2 ]]
    for action in pattern shared exclusive; do check GET "check/$action" 200 "[$row]"; done
    check GET check/raw 200 '[{"id":1,"payload":"{\"a\": 1, \"long\": 2}","created_at":null,"updated_at":null},{"id":2,"payload":"{}","created_at":null,"updated_at":null},{"id":3,"payload":null,"created_at":null,"updated_at":null}]'
    # MySQL reads a column name in double quotes as text, which is never null.
    check POST check/ornull 200 '[{"id":2,"name":"Beta","created_at":null,"updated_at":null}]'
    check POST check/ornotnull 200 '[{"id":1,"payload":"{\"a\": 1, \"long\": 2}","created_at":null,"updated_at":null},{"id":2,"payload":"{}","created_at":null,"updated_at":null}]'
    check GET check/decoded 200 '[{"id":1,"payload":{"a":1,"long":2},"created_at":null,"updated_at":null},{"id":2,"payload":[],"created_at":null,"updated_at":null},{"id":3,"payload":null,"created_at":null,"updated_at":null}]'
    check POST check/same 200 0
    check POST check/change 200 1
    check POST check/change 200 0
    check POST check/batch 501
    [[ $(sql "$schema" -e 'SELECT name FROM entries WHERE id=1') == New ]]
    check POST check/unsafeWrite 200 "[$row,{\"id\":2,\"name\":\"Beta\",\"created_at\":null,\"updated_at\":null}]"
    [[ $(sql "$schema" -e 'SELECT COUNT(*) FROM entries WHERE id=1') == 0 ]]
    sql "$schema" -e "INSERT INTO entries VALUES (1,'New','cafe')"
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
