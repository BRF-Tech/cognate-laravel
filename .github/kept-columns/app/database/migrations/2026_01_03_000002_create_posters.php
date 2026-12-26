<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('posters', function (Blueprint $table) {
            $table->id();
            $table->string('slug', 20);
            $table->string('code', 20);
        });
        Schema::create('badges', function (Blueprint $table) {
            $table->string('code', 20)->primary();
            $table->string('slug', 20);
        });
    }
};
