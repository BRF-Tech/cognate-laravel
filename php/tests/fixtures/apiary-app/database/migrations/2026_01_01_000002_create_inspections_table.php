<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        // The central schema's own `inspections`, with the same columns as a tenant's: a write
        // meant for the tenant that runs outside it lands here without an error.
        Schema::create('inspections', function (Blueprint $table) {
            $table->id();
            $table->unsignedInteger('hive');
            $table->string('note');
            $table->timestamps();
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('inspections');
    }
};
