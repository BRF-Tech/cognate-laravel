<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('prices', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->decimal('raw', 8, 2)->nullable();
            $table->decimal('fixed', 8, 2)->unsigned()->default(0);
            $table->decimal('big', 65, 30)->nullable();
        });
        Schema::create('soundings', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->decimal('percent', 5, 2)->nullable();
            $table->double('plain')->default(0.91);
            $table->double('dbl')->nullable();
            $table->float('four', 24)->nullable();
            $table->float('fourcast', 24)->nullable();
        });
        Schema::create('births', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->date('day')->nullable();
            $table->date('born')->default('2026-01-02');
        });
        Schema::create('days', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->date('day')->nullable();
        });
    }
};
