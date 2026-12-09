<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Support\Facades\DB;

// PostgreSQL-only SQL: it fails on the work copy's SQLite database. cognate-facts migrates the
// tenant migrations one file at a time, so the ones after it still run.
return new class extends Migration
{
    public function up(): void
    {
        DB::statement("ALTER TABLE tags ADD CONSTRAINT tags_label_filled CHECK (label <> '')");
    }

    public function down(): void
    {
        DB::statement('ALTER TABLE tags DROP CONSTRAINT tags_label_filled');
    }
};
