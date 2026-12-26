<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('lockers', function (Blueprint $table) {
            $table->id();
            $table->string('name', 40);
            $table->string('token', 40)->nullable();
            $table->unsignedInteger('uses')->default(0);
            $table->text('code')->nullable();
        });
        Schema::create('letters', function (Blueprint $table) {
            $table->id();
            $table->string('name', 40);
            $table->text('body');
        });
    }
};
