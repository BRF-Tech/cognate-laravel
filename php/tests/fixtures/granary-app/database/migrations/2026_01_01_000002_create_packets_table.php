<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        // No foreign key: the members are joined in the app, not by the database.
        Schema::create('packets', function (Blueprint $table) {
            $table->id();
            $table->unsignedBigInteger('member_id');
            $table->string('variety');
            $table->string('code');
            $table->string('status');
            $table->timestamp('lent_at');
            $table->timestamp('due_at');
            $table->timestamps();
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('packets');
    }
};
