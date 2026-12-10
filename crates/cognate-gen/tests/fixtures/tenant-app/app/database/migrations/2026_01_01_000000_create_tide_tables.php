<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Schema;

/** The time-zone columns are added with a raw statement: their type is the migrated database's (schema.json), not this file's. */
return new class extends Migration
{
    public function up(): void
    {
        foreach (['tidemarks', 'kelpbeds', 'driftlogs'] as $table) {
            Schema::create($table, function (Blueprint $t) use ($table) {
                $t->id();
                $t->string('label');
                if ($table !== 'tidemarks') {
                    $t->string('serial');
                }
                $t->timestamps();
            });
        }
        DB::statement('ALTER TABLE tidemarks ADD COLUMN noted_at timestamp(0) with time zone NULL');
        DB::statement('ALTER TABLE kelpbeds ADD COLUMN sealed_at timestamp(0) with time zone NULL');
        DB::statement('ALTER TABLE driftlogs ADD COLUMN sealed_at timestamp(0) with time zone NULL');
    }
};
