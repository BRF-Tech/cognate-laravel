<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        foreach (['basins', 'shelves', 'racks', 'trays', 'chests', 'sills', 'decks', 'lockers'] as $name) {
            Schema::create($name, function (Blueprint $table) {
                $table->id();
                $table->json('tags')->nullable();
                $table->integer('hits')->default(0);
                $table->integer('freight')->nullable();
                $table->timestamps();
            });
        }
        Schema::create('berths', function (Blueprint $table) {
            $table->id();
            $table->foreignId('port_id');
            $table->string('name');
        });
        Schema::create('kegs', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->string('kind')->nullable();
            $table->integer('qty')->nullable();
            $table->boolean('ok')->default(true);
            $table->timestamp('due')->nullable();
            $table->jsonb('opts')->nullable();
            $table->string('pin')->nullable();
            $table->string('state')->default('new');
            $table->timestamps();
        });
        Schema::create('taps', function (Blueprint $table) {
            $table->id();
            $table->foreignId('keg_id');
            $table->string('name');
        });
        Schema::create('vats', function (Blueprint $table) {
            $table->uuid('id')->primary();
            $table->string('name');
            $table->integer('qty')->nullable();
            $table->string('state')->default('new');
            $table->timestamps();
        });
        Schema::create('tiles', function (Blueprint $table) {
            $table->id();
            $table->string('key');
            $table->integer('load')->default(0);
            $table->string('first')->nullable();
            $table->integer('get')->nullable();
            $table->string('label')->nullable();
            $table->timestamps();
        });
        Schema::create('ports', function (Blueprint $table) {
            $table->id();
            $table->string('name');
        });
        Schema::create('flags', function (Blueprint $table) {
            $table->id();
            $table->string('name');
        });
        Schema::create('flag_port', function (Blueprint $table) {
            $table->foreignId('port_id');
            $table->foreignId('flag_id');
            $table->integer('rank')->default(0);
            $table->timestamps();
        });
    }
};
