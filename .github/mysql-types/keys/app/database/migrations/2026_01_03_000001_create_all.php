<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('shops', function (Blueprint $table) {
            $table->string('id')->primary();
            $table->string('name', 20);
            $table->char('code', 4)->nullable();
            $table->string('type', 10)->nullable();
        });
        Schema::create('items', function (Blueprint $table) {
            $table->id();
            $table->string('shop_id');
            $table->string('label', 20);
        });
        Schema::create('moorings', function (Blueprint $table) {
            $table->uuid('id')->primary();
            $table->string('name', 20);
            $table->uuid('other')->nullable();
        });
    }
};
