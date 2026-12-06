<?php

namespace Tests\Feature;

use Illuminate\Foundation\Testing\DatabaseMigrations;
use Illuminate\Support\Facades\DB;
use Tests\TestCase;

/**
 * What PHP answers and writes when one of the controller's own methods returns a nullable value
 * object (taxa) or starts a tenant (herbaria). Each test makes one request (the differential test
 * replays it on the generated Rust app); the bodies are asserted byte for byte.
 */
class HerbariumTest extends TestCase
{
    use DatabaseMigrations;

    protected function setUp(): void
    {
        parent::setUp();

        // The herbarium `sample` and its schema, committed: a schema made inside a test's open
        // transaction would be missing from the recording's schema dump.
        DB::statement('DROP SCHEMA IF EXISTS tenant_sample CASCADE');
        DB::statement('CREATE SCHEMA tenant_sample');
        DB::statement('CREATE TABLE tenant_sample.specimens (id bigserial PRIMARY KEY, taxon varchar(255) NOT NULL, created_at timestamp(0) NULL, updated_at timestamp(0) NULL)');
        DB::statement('CREATE TABLE tenant_sample.lookups (id bigserial PRIMARY KEY, page varchar(255) NOT NULL, created_at timestamp(0) NULL, updated_at timestamp(0) NULL)');

        $at = '2026-01-01 08:00:00';
        DB::table('tenants')->insert(['id' => 'sample', 'data' => '{}', 'created_at' => $at, 'updated_at' => $at]);
        DB::table('tenant_sample.specimens')->insert([
            ['taxon' => 'OSM', 'created_at' => $at, 'updated_at' => $at],
            ['taxon' => 'DRO', 'created_at' => $at, 'updated_at' => $at],
        ]);
    }

    protected function tearDown(): void
    {
        // A request may have initialized the tenant in this process: the rollback runs centrally.
        tenancy()->end();

        parent::tearDown();
    }

    public function test_a_taxon_narrowed_by_an_if_that_aborts(): void
    {
        $this->getJson('/api/taxa/osm')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent('{"code":"OSM","name":"Osmunda regalis","fern":true}');
    }

    public function test_a_taxon_whose_code_is_upper_case_in_the_path(): void
    {
        $this->getJson('/api/taxa/DRO')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent('{"code":"DRO","name":"Drosera rotundifolia","fern":false}');
    }

    public function test_an_unknown_taxon_aborts_with_its_message(): void
    {
        $this->getJson('/api/taxa/xyz')
            ->assertNotFound()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent("{\n    \"message\": \"No such taxon.\"\n}");
    }

    public function test_the_nullable_held_as_it_is(): void
    {
        $this->getJson('/api/taxa/lin/peek')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent('{"known":true,"name":"Linnaea borealis"}');
    }

    public function test_the_nullable_held_as_it_is_when_null(): void
    {
        $this->getJson('/api/taxa/xyz/peek')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent('{"known":false,"name":null}');
    }

    public function test_a_fern_passed_to_another_method(): void
    {
        $this->getJson('/api/taxa/osm/loan/3')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent('{"code":"OSM","sheets":2}');
    }

    public function test_a_non_fern_passed_to_another_method(): void
    {
        $this->getJson('/api/taxa/lin/loan/9')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent('{"code":"LIN","sheets":5}');
    }

    public function test_a_request_under_the_limit(): void
    {
        $this->getJson('/api/taxa/dro/loan/1')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent('{"code":"DRO","sheets":1}');
    }

    public function test_an_unknown_taxon_aborts_without_a_message(): void
    {
        $this->getJson('/api/taxa/xyz/loan/1')
            ->assertNotFound()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent("{\n    \"message\": \"\"\n}");
    }

    public function test_an_object_is_true(): void
    {
        $this->getJson('/api/taxa/osm/badge')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent('{"badge":"listed"}');
    }

    public function test_null_is_false(): void
    {
        $this->getJson('/api/taxa/xyz/badge')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertContent('{"badge":"unlisted"}');
    }

    public function test_the_middleware_sees_the_tenant_the_method_started(): void
    {
        $this->getJson('/api/herbaria/sample/shelf')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertHeader('X-Herbarium', 'tenant')
            ->assertContent('{"herbarium":"sample","specimens":2}');

        $this->assertSame(0, DB::table('tenant_sample.lookups')->count());
    }

    public function test_an_unknown_herbarium_is_not_found_before_any_tenant(): void
    {
        $this->getJson('/api/herbaria/missing/shelf')
            ->assertNotFound()
            ->assertHeader('Content-Type', 'application/json')
            ->assertHeader('X-Herbarium', 'central')
            ->assertContent("{\n    \"message\": \"\"\n}");
    }

    public function test_a_write_after_the_call_goes_to_the_tenant(): void
    {
        $this->postJson('/api/herbaria/sample/shelf')
            ->assertOk()
            ->assertHeader('Content-Type', 'application/json')
            ->assertHeaderMissing('X-Herbarium')
            ->assertContent('{"herbarium":"sample","specimens":2}');

        $this->assertSame(1, DB::table('tenant_sample.lookups')->where('page', 'shelf')->whereNotNull('created_at')->count());
        $this->assertSame(1, DB::table('public.tenants')->count());
    }

    public function test_an_unknown_herbarium_writes_nothing(): void
    {
        $this->postJson('/api/herbaria/missing/shelf')
            ->assertNotFound()
            ->assertHeader('Content-Type', 'application/json')
            ->assertHeaderMissing('X-Herbarium')
            ->assertContent("{\n    \"message\": \"\"\n}");

        $this->assertSame(0, DB::table('tenant_sample.lookups')->count());
    }
}
