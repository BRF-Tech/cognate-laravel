<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('quays', function (Blueprint $table) {
            $table->id();
            $table->string('name', 40);
        });
        Schema::create('boats', function (Blueprint $table) {
            $table->id();
            $table->string('name', 40)->index();
            $table->integer('berth');
            $table->boolean('active')->default(true);
            $table->timestamp('sailed_at')->nullable();
            $table->unsignedBigInteger('quay_id')->nullable();
            $table->timestamps();
            $table->softDeletes();
        });
        Schema::create('hands', function (Blueprint $table) {
            $table->id();
            $table->foreignId('boat_id')->constrained();
            $table->string('name', 40);
            $table->integer('grade')->default(0);
        });
        Schema::create('fares', function (Blueprint $table) {
            $table->id();
            $table->decimal('price', 8, 2);
            $table->double('rate');
            $table->date('day')->nullable();
        });
        Schema::create('guests', function (Blueprint $table) {
            $table->id();
            $table->string('tag', 20);
            $table->string('kind', 20);
            $table->integer('score');
            $table->softDeletes();
            $table->index(['tag', 'score']);
            $table->index(['kind', 'score']);
        });
        Schema::create('flags', function (Blueprint $table) {
            $table->id();
            $table->string('tag', 20)->unique();
            $table->string('note', 20);
        });
        // As the value test has them (.github/scripts/mysql-schema.sql).
        Schema::create('barges', function (Blueprint $table) {
            $table->id();
            $table->string('name');
        });
        Schema::create('entries', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->string('slug')->unique();
        });
        Schema::create('moorings', function (Blueprint $table) {
            $table->string('id', 36)->primary();
            $table->string('name', 20);
        });
        Schema::create('boat_quay', function (Blueprint $table) {
            $table->id();
            $table->unsignedBigInteger('boat_id');
            $table->unsignedBigInteger('quay_id');
        });
    }
};
