<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('crews', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->timestamps();
        });
        Schema::create('casks', function (Blueprint $table) {
            $table->id();
            $table->foreignId('crew_id')->nullable();
            $table->string('name');
            $table->timestamps();
            $table->softDeletes();
        });
        Schema::create('kegs', function (Blueprint $table) {
            $table->id();
            $table->foreignId('crew_id')->nullable();
            $table->string('name');
            $table->string('kind')->nullable();
            $table->integer('qty')->default(3);
            $table->boolean('ok')->default(true);
            $table->timestamp('due')->nullable();
            $table->string('pin')->nullable();
            $table->foreignId('cask_id')->nullable();
            $table->string('state')->default('new');
            $table->timestamps();
        });
    }
};
