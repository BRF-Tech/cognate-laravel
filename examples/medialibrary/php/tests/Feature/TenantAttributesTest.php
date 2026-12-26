<?php

namespace Tests\Feature;

use App\Models\Tenant;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Illuminate\Support\Carbon;
use Illuminate\Support\Facades\DB;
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
}
