<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('glazes', function (Blueprint $table) {
            $table->id();
            $table->string('code');
            $table->string('batch')->nullable();
            $table->integer('cone');
            $table->boolean('retired')->default(false);
            $table->timestamps();
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('glazes');
    }
};
