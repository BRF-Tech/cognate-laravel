<?php

declare(strict_types=1);

/*
 * Records which model events Laravel fires around each read and write, and that a listener runs
 * whichever way it was registered. Writes model-event-cases.json's entry for one Laravel major:
 *
 *   php model-event-cases.php <dir with vendor/laravel/framework>
 *
 * `events` is, per operation, every `eloquent.<event>` fired for `Buoy`, in order. `registered`
 * is, per way of registering a `creating` listener, whether `create()` ran it. `answers` is what
 * a listener does to the row a caller gets back.
 */

use Illuminate\Database\Capsule\Manager as Capsule;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Events\Dispatcher;
use Illuminate\Foundation\Application;

require $argv[1].'/vendor/autoload.php';

class Buoy extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    protected $casts = ['depth' => 'integer'];

    public function moorings()
    {
        return $this->hasMany(Mooring::class);
    }
}

class Mooring extends Model
{
    public $timestamps = false;

    protected $guarded = [];

    public function buoy()
    {
        return $this->belongsTo(Buoy::class);
    }
}

class BuoyObserver
{
    public function creating(Buoy $b): void
    {
        $b->name = 'observed';
    }
}

$capsule = new Capsule;
$capsule->addConnection(['driver' => 'sqlite', 'database' => ':memory:']);
$capsule->setAsGlobal();
$capsule->bootEloquent();
$capsule->getConnection()->statement('create table buoys (id integer primary key autoincrement, name text, depth integer)');
$capsule->getConnection()->statement('create table moorings (id integer primary key autoincrement, buoy_id integer)');

$fresh = static function (): Dispatcher {
    Model::clearBootedModels();
    $d = new Dispatcher(new Illuminate\Container\Container);
    Model::setEventDispatcher($d);
    Capsule::table('buoys')->delete();
    Capsule::table('buoys')->insert(['id' => 1, 'name' => 'a', 'depth' => 3]);
    Capsule::table('moorings')->delete();
    Capsule::table('moorings')->insert(['id' => 1, 'buoy_id' => 1]);

    return $d;
};

$operations = [
    'find' => static fn () => Buoy::find(1),
    'first' => static fn () => Buoy::query()->first(),
    'get' => static fn () => Buoy::query()->get(),
    'paginate' => static fn () => Buoy::query()->paginate(5, page: 1),
    'value' => static fn () => Buoy::query()->value('name'),
    'pluck' => static fn () => Buoy::query()->pluck('name'),
    'pluck of a cast column' => static fn () => Buoy::query()->pluck('depth'),
    'count' => static fn () => Buoy::query()->count(),
    'exists' => static fn () => Buoy::query()->exists(),
    'sum' => static fn () => Buoy::query()->sum('depth'),
    'belongs-to' => static fn () => Mooring::find(1)->buoy,
    'eager load' => static fn () => Mooring::with('buoy')->get(),
    'refresh' => static fn () => Buoy::withoutEvents(static fn () => Buoy::find(1))->refresh(),
    'fresh' => static fn () => Buoy::withoutEvents(static fn () => Buoy::find(1))->fresh(),
    'create' => static fn () => Buoy::create(['name' => 'b']),
    'update' => static fn () => Buoy::withoutEvents(static fn () => Buoy::find(1))->update(['name' => 'c']),
    'update without a change' => static fn () => Buoy::withoutEvents(static fn () => Buoy::find(1))->update(['name' => 'a']),
    'increment' => static fn () => Buoy::withoutEvents(static fn () => Buoy::find(1))->increment('depth'),
    'delete' => static fn () => Buoy::withoutEvents(static fn () => Buoy::find(1))->delete(),
    'saveQuietly' => static fn () => Buoy::withoutEvents(static fn () => Buoy::find(1))->forceFill(['name' => 'd'])->saveQuietly(),
    'query update' => static fn () => Buoy::query()->where('id', 1)->update(['name' => 'e']),
    'query delete' => static fn () => Buoy::query()->where('id', 1)->delete(),
    'query insert' => static fn () => Buoy::query()->insert(['name' => 'f']),
    'query upsert' => static fn () => Buoy::query()->upsert([['id' => 1, 'name' => 'g']], ['id']),
    'firstOrCreate of a found row' => static fn () => Buoy::firstOrCreate(['name' => 'a']),
    'firstOrCreate of a new row' => static fn () => Buoy::firstOrCreate(['name' => 'z']),
    'updateOrCreate of a found row' => static fn () => Buoy::updateOrCreate(['name' => 'a'], ['depth' => 9]),
];

$events = [];
foreach ($operations as $name => $run) {
    $d = $fresh();
    $seen = [];
    $d->listen('eloquent.*', static function (string $event) use (&$seen): void {
        if (str_ends_with($event, ': Buoy') && ! str_contains($event, 'boot')) {
            $seen[] = substr($event, strlen('eloquent.'), -strlen(': Buoy'));
        }
    });
    $run();
    $events[$name] = $seen;
}

$name = static fn (Buoy $b) => $b->name = 'observed';
$ways = [
    'Model::creating(closure)' => static fn (Dispatcher $d) => Buoy::creating($name),
    'Model::observe(class)' => static fn (Dispatcher $d) => Buoy::observe(BuoyObserver::class),
    'listen(eloquent.creating: Buoy)' => static fn (Dispatcher $d) => $d->listen('eloquent.creating: Buoy', $name),
    'listen(eloquent.creating: *)' => static fn (Dispatcher $d) => $d->listen('eloquent.creating: *', static fn (string $e, array $p) => $name($p[0])),
    'listen(eloquent.*)' => static fn (Dispatcher $d) => $d->listen('eloquent.*', static function (string $e, array $p) use ($name): void {
        if (str_starts_with($e, 'eloquent.creating')) {
            $name($p[0]);
        }
    }),
    'listen(*)' => static fn (Dispatcher $d) => $d->listen('*', static function (string $e, array $p) use ($name): void {
        if (str_starts_with($e, 'eloquent.creating')) {
            $name($p[0]);
        }
    }),
];
$registered = [];
foreach ($ways as $way => $register) {
    $register($fresh());
    Buoy::create(['name' => 'plain']);
    $registered[$way] = Capsule::table('buoys')->orderByDesc('id')->value('name') === 'observed';
}

$answers = [];
$fresh();
Buoy::retrieved(static function (Buoy $b): void {
    $b->name = strtoupper($b->name);
});
$answers['retrieved changes the name find() returns'] = Buoy::find(1)->toArray();
$fresh();
Buoy::creating(static fn () => false);
$answers['creating returns false: created'] = Buoy::create(['name' => 'no'])->exists;
$answers['creating returns false: rows'] = Capsule::table('buoys')->count();

echo json_encode([
    'laravel' => Application::VERSION,
    'php' => PHP_VERSION,
    'events' => $events,
    'registered' => $registered,
    'answers' => $answers,
], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR), "\n";
