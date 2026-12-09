<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

// The central side of tables the tenant migrations create too, each with other columns
// (database/tenant/2026_01_01_000005_create_tenant_side_tables.php).
return new class extends Migration
{
    public function up(): void
    {
        foreach (['glyphs', 'sigils', 'runes', 'totems'] as $name) {
            Schema::create($name, function (Blueprint $table) {
                $table->id();
                $table->string('name');
            });
        }
        Schema::create('lanterns', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->string('hue');
        });
    }

    public function down(): void
    {
        foreach (['lanterns', 'totems', 'runes', 'sigils', 'glyphs'] as $table) {
            Schema::dropIfExists($table);
        }
    }
};
