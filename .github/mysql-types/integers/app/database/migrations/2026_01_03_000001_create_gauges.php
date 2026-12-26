<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('gauges', function (Blueprint $table) {
            $table->id();
            $table->string('kind', 20);
            $table->tinyInteger('ti')->nullable();
            $table->unsignedTinyInteger('tu')->nullable();
            $table->smallInteger('si')->nullable();
            $table->unsignedSmallInteger('su')->nullable();
            $table->mediumInteger('mi')->nullable();
            $table->unsignedMediumInteger('mu')->nullable();
            $table->integer('i')->nullable();
            $table->unsignedInteger('iu')->nullable();
            $table->bigInteger('b')->nullable();
            $table->unsignedBigInteger('bu')->nullable();
        });
        Schema::create('flags', function (Blueprint $table) {
            $table->id();
            $table->string('name', 20);
            $table->boolean('active')->default(true);
            $table->boolean('maybe')->nullable();
            $table->boolean('raw')->default(false);
            $table->integer('wide')->nullable();
            $table->timestamps();
        });
        Schema::create('smalls', function (Blueprint $table) {
            $table->increments('id');
            $table->string('name', 20);
            $table->unsignedInteger('stock')->default(3);
            $table->integer('part_id');
        });
    }
};
