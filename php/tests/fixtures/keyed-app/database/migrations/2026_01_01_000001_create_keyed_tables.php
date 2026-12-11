<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::create('authors', function (Blueprint $table) {
            $table->id();
            $table->string('name');
            $table->timestamps();
        });
        Schema::create('posts', function (Blueprint $table) {
            $table->id();
            $table->foreignId('author_id')->constrained();
            $table->string('slug')->unique();
            $table->string('title');
            $table->softDeletes();
            $table->timestamps();
        });
        foreach (['badges' => 'code', 'crests' => 'handle', 'ribbons' => 'tag', 'banners' => 'code', 'seals' => 'mark'] as $name => $key) {
            Schema::create($name, function (Blueprint $table) use ($key) {
                $table->id();
                $table->string($key)->unique();
                $table->string('label');
                $table->timestamps();
            });
        }
        Schema::create('stamps', function (Blueprint $table) {
            $table->id();
            $table->string('label');
            $table->timestamps();
        });
    }

    public function down(): void
    {
        foreach (['stamps', 'seals', 'banners', 'ribbons', 'crests', 'badges', 'posts', 'authors'] as $name) {
            Schema::dropIfExists($name);
        }
    }
};
