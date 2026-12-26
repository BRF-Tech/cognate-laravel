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
    }
};
