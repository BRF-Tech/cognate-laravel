<?php

namespace Tests\Feature;

use App\Models\Tenant;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
use Stancl\VirtualColumn\VirtualColumn;
use Tests\TestCase;

/**
 * What a stancl/tenancy tenant shows of its row: the package spreads the `data` column over the
 * model's attributes when it reads one, and puts them back when it saves. The generated model
 * reads the columns alone.
 */
class TenantAttributesTest extends TestCase
{
    use RefreshDatabase;

    protected function tearDown(): void
    {
        Carbon::setTestNow();
        parent::tearDown();
    }

    public function test_a_tenants_json_shows_the_attributes_inside_its_data_column(): void
    {
        Carbon::setTestNow('2026-01-02 03:04:05');
        Tenant::query()->create(['id' => 'north', 'plan' => 'gold']);

        $shown = Tenant::query()->findOrFail('north')->toArray();
        $row = DB::table('tenants')->where('id', 'north')->first();

        $this->assertSame('gold', json_decode($row->data, true)['plan']);
        $this->assertSame('gold', $shown['plan']);
        $this->assertNull($shown['data']);
    }

    public function test_an_updated_tenant_shows_the_times_its_data_column_kept(): void
    {
        Carbon::setTestNow('2026-01-02 03:04:05');
        Tenant::query()->create(['id' => 'north', 'plan' => 'gold']);
        Carbon::setTestNow('2026-02-03 04:05:06');
        Tenant::query()->findOrFail('north')->update(['plan' => 'silver']);

        $shown = Tenant::query()->findOrFail('north');
        $row = DB::table('tenants')->where('id', 'north')->first();

        $this->assertSame('2026-02-03 04:05:06', $row->updated_at);
        $this->assertSame('2026-01-02 03:04:05', $shown->updated_at->format('Y-m-d H:i:s'));
    }

    public function test_a_column_the_model_names_is_read_from_the_column(): void
    {
        Carbon::setTestNow('2026-01-02 03:04:05');
        NamedColumns::query()->create(['id' => 'north', 'plan' => 'gold']);
        Carbon::setTestNow('2026-02-03 04:05:06');
        NamedColumns::query()->findOrFail('north')->update(['plan' => 'silver']);

        $shown = NamedColumns::query()->findOrFail('north');
        $row = DB::table('tenants')->where('id', 'north')->first();

        $this->assertSame(['plan' => 'silver'], json_decode($row->data, true));
        $this->assertSame('2026-02-03 04:05:06', $row->updated_at);
        $this->assertSame('2026-02-03 04:05:06', $shown->updated_at->format('Y-m-d H:i:s'));
    }

    /** Written before the model named the column: the package reads it until the row is saved again. */
    public function test_a_key_left_in_the_data_column_hides_the_named_column(): void
    {
        DB::table('tenants')->insert([
            'id' => 'north',
            'data' => json_encode(['updated_at' => '2026-01-02 03:04:05']),
            'updated_at' => '2026-02-03 04:05:06',
        ]);
        $time = fn (): string => NamedColumns::query()->findOrFail('north')->updated_at->format('Y-m-d H:i:s');

        $this->assertSame('2026-01-02 03:04:05', $time());

        Carbon::setTestNow('2026-03-04 05:06:07');
        NamedColumns::query()->findOrFail('north')->update(['plan' => 'gold']);

        $this->assertSame('2026-03-04 05:06:07', $time());
        $this->assertSame(['plan' => 'gold'], json_decode(DB::table('tenants')->where('id', 'north')->value('data'), true));
    }
}

class NamedColumns extends Model
{
    use VirtualColumn;

    public $incrementing = false;

    protected $table = 'tenants';

    protected $keyType = 'string';

    protected $guarded = [];

    public static function getCustomColumns(): array
    {
        return ['id', 'created_at', 'updated_at'];
    }
}
