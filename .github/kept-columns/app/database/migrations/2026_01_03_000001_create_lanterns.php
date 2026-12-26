<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('lanterns', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->boolean('active')->default(true);
            $table->boolean('spare')->nullable();
            $table->json('payload')->nullable();
            $table->dateTime('lit_at', 6)->nullable();
            $table->timestamps();
        });
        Schema::create('leases', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->date('until')->nullable();
        });
        Schema::create('keepers', function (Blueprint $table) {
            $table->string('id', 20)->primary();
            $table->string('name', 20);
            $table->timestamps();
        });
        Schema::create('crates', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->softDeletes();
        });
        Schema::create('shelves', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->boolean('open');
        });
        // Two columns without a constraint, and two whose constraint finds a row PHP may not show.
        Schema::create('tags', function (Blueprint $table) {
            $table->id();
            $table->unsignedBigInteger('lantern_id');
            $table->string('keeper_id', 20);
            $table->foreignId('crate_id')->constrained();
            $table->foreignId('shelf_id')->constrained();
            $table->string('type', 20)->nullable();
        });
    }
};
