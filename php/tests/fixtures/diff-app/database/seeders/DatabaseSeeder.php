<?php

namespace Database\Seeders;

use App\Models\Note;
use App\Models\User;
use Illuminate\Database\Seeder;

/**
 * What `cognate-diff smoke` seeds before its requests: a user (the web guard's first user) and a
 * note, whose key fills the `{note}` parameter of a route no test reaches.
 */
class DatabaseSeeder extends Seeder
{
    public function run(): void
    {
        $user = User::create(['name' => 'Seeded', 'email' => 'seeded@example.test', 'password' => 'seeded-password']);
        Note::create(['user_id' => $user->id, 'title' => 'Seeded note', 'body' => 'From the seeder']);
    }
}
