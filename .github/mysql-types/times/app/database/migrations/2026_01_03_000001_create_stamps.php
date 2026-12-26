<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('stamps', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->timestamp('expires_at')->nullable();
            $table->timestamp('needed_at')->useCurrent();
            $table->dateTime('starts_on')->nullable();
            $table->timestamp('exact_at', 6)->nullable();
            $table->dateTime('exact_on', 6)->nullable();
            $table->mediumText('body')->nullable();
            $table->tinyText('small')->nullable();
            $table->longText('big')->nullable();
        });
        Schema::create('raws', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->timestamp('seen_at')->useCurrent();
        });
    }
};
