<?php

namespace Tests\Feature;

use Illuminate\Foundation\Testing\DatabaseMigrations;
use Illuminate\Support\Facades\DB;
use Tests\TestCase;

/**
 * app-fn-tenant: what PHP answers and writes when one of the controller's own methods starts the tenant.
 * Each test makes one request (the differential test replays it on the generated Rust app).
 */
class ApiaryTest extends TestCase
{
    use DatabaseMigrations;

    protected function setUp(): void
    {
        parent::setUp();

        // The apiary `north` and its schema, committed: a schema made inside a test's open
        // transaction would be missing from the recording's schema dump.
        DB::statement('DROP SCHEMA IF EXISTS tenant_north CASCADE');
        DB::statement('CREATE SCHEMA tenant_north');
        DB::statement('CREATE TABLE tenant_north.hives (id bigserial PRIMARY KEY, name varchar(255) NOT NULL, created_at timestamp(0) NULL, updated_at timestamp(0) NULL)');
        DB::statement('CREATE TABLE tenant_north.inspections (id bigserial PRIMARY KEY, hive integer NOT NULL, note varchar(255) NOT NULL, created_at timestamp(0) NULL, updated_at timestamp(0) NULL)');
        DB::statement('CREATE TABLE tenant_north.notes (id bigserial PRIMARY KEY, text varchar(255) NOT NULL, created_at timestamp(0) NULL, updated_at timestamp(0) NULL)');

        $at = '2026-01-01 08:00:00';
        DB::table('tenants')->insert(['id' => 'north', 'data' => '{}', 'created_at' => $at, 'updated_at' => $at]);
        DB::table('tenant_north.hives')->insert([
            ['name' => 'Linden', 'created_at' => $at, 'updated_at' => $at],
            ['name' => 'Heather', 'created_at' => $at, 'updated_at' => $at],
        ]);
    }

    protected function tearDown(): void
    {
        // The request initialized the tenant in this process: the rollback runs centrally.
        tenancy()->end();

        parent::tearDown();
    }

    public function test_the_method_s_response_returned_as_it_is(): void
    {
        $this->getJson('/api/apiaries/north/hives')
            ->assertOk()
            ->assertContent('{"apiary":"north","hives":2}');
    }

    public function test_an_unknown_apiary_is_not_found(): void
    {
        // abort()'s JSON, pretty-printed by the exception handler (JSON_PRETTY_PRINT).
        $this->getJson('/api/apiaries/south/hives')
            ->assertNotFound()
            ->assertContent("{\n    \"message\": \"\"\n}");
    }

    public function test_a_write_after_the_call_goes_to_the_tenant_not_the_central_table_of_the_same_name(): void
    {
        $this->postJson('/api/apiaries/north/inspections')
            ->assertOk()
            ->assertContent('{"apiary":"north","hives":2}');

        $this->assertSame(1, DB::table('tenant_north.inspections')->where('hive', 1)->where('note', 'calm')->count());
        $this->assertSame(0, DB::table('public.inspections')->count());
    }

    public function test_a_tenant_only_table_after_the_call(): void
    {
        $this->postJson('/api/apiaries/north/notes')
            ->assertOk()
            ->assertContent('{"notes":1}');

        $this->assertSame(1, DB::table('tenant_north.notes')->where('text', 'visited')->count());
    }

    public function test_the_tenant_goes_back_through_two_methods(): void
    {
        $this->postJson('/api/apiaries/north/rounds')
            ->assertOk()
            ->assertContent('{"apiary":"north","hives":2}');

        $this->assertSame(1, DB::table('tenant_north.inspections')->where('hive', 2)->where('note', 'round')->count());
        $this->assertSame(1, DB::table('tenant_north.notes')->where('text', 'round')->count());
        $this->assertSame(0, DB::table('public.inspections')->count());
    }

    public function test_a_tenant_a_transaction_s_callback_initializes_stays_for_the_caller(): void
    {
        $this->postJson('/api/apiaries/north/ledger')
            ->assertOk()
            ->assertContent('{"apiary":"north","hives":2}');

        $this->assertSame(1, DB::table('tenant_north.notes')->where('text', 'ledger')->count());
    }

    public function test_a_tenant_central_s_callback_initializes_stays_when_none_was_before(): void
    {
        $this->postJson('/api/apiaries/north/visit')
            ->assertOk()
            ->assertContent('{"apiary":"north","hives":2}');

        $this->assertSame(1, DB::table('tenant_north.notes')->where('text', 'visit')->count());
    }

    public function test_a_tenant_call_inside_another_one_s_argument(): void
    {
        $this->getJson('/api/apiaries/north/twice')
            ->assertOk()
            ->assertContent('{"apiary":"north","hives":2}');
    }
}
