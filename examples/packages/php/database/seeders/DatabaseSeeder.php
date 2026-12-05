<?php

namespace Database\Seeders;

use App\Models\User;
use Illuminate\Database\Seeder;
use Spatie\Permission\Models\Permission;
use Spatie\Permission\Models\Role;

class DatabaseSeeder extends Seeder
{
    public function run(): void
    {
        // Example users, not real accounts: Ada edits, Bob only reads.
        $ada = User::query()->create(['name' => 'Ada Example', 'email' => 'ada@example.com', 'password' => 'example-password']);
        $bob = User::query()->create(['name' => 'Bob Example', 'email' => 'bob@example.com', 'password' => 'example-password']);

        // spatie/laravel-permission: an editor role that may edit articles.
        Permission::query()->create(['name' => 'edit articles', 'guard_name' => 'web']);
        Permission::query()->create(['name' => 'read articles', 'guard_name' => 'web']);
        Role::query()->create(['name' => 'editor', 'guard_name' => 'web'])->givePermissionTo(['edit articles', 'read articles']);
        Role::query()->create(['name' => 'reader', 'guard_name' => 'web'])->givePermissionTo('read articles');
        $bob->assignRole('reader');
    }
}
