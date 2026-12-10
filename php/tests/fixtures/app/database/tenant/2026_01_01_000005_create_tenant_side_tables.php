<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

// The tenant side of tables the central migrations create too, each with other columns
// (database/migrations/2026_01_01_000006_create_central_side_tables.php).
return new class extends Migration
{
    public function up(): void
    {
        Schema::create('glyphs', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->string('motif');
            $table->timestamp('inked_at')->nullable();
            $table->timestamps();
        });
        Schema::create('sigils', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->string('motif');
            $table->timestamps();
        });
        Schema::create('runes', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->string('motif');
        });
        Schema::create('totems', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->string('motif');
        });
        Schema::create('lanterns', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->string('tint');
        });
    }

    public function down(): void
    {
        foreach (['lanterns', 'totems', 'runes', 'sigils', 'glyphs'] as $table) {
            Schema::dropIfExists($table);
        }
    }
};
