<?php

namespace Database\Seeders;

use App\Models\Post;
use App\Models\User;
use Illuminate\Database\Seeder;
use Illuminate\Support\Facades\Artisan;
use App\Models\Tenant;

class DatabaseSeeder extends Seeder
{
    // Example credentials for the tests, not a real account.
    public const EMAIL = 'ada@example.com';

    public const PASSWORD = 'example-password';

    // The example's tenant (stancl/tenancy), with its own SQLite database.
    public const TENANT = 'acme';

    public const TENANT_DOMAIN = 'acme.localhost';

    public function run(): void
    {
        $ada = User::query()->create([
            'name' => 'Ada Example',
            'email' => self::EMAIL,
            'password' => self::PASSWORD,
        ]);
        // A second user, who isn't the author of post 1 (acting_as and PostPolicy).
        User::query()->create([
            'name' => 'Bob Example',
            'email' => 'bob@example.com',
            'password' => self::PASSWORD,
        ]);

        Post::query()->create(['title' => 'Hello from PHP', 'user_id' => $ada->id]);

        self::tenant(self::TENANT, self::TENANT_DOMAIN);
    }

    /**
     * A tenant with a fresh database, migrated with database/migrations/tenant.
     */
    public static function tenant(string $id, string $domain): Tenant
    {
        $tenant = Tenant::query()->create(['id' => $id]);
        $tenant->domains()->create(['domain' => $domain]);

        $manager = $tenant->database()->manager();
        if ($manager->databaseExists((string) $tenant->database()->getName())) {
            $manager->deleteDatabase($tenant);
        }
        $manager->createDatabase($tenant);
        Artisan::call('tenants:migrate', ['--tenants' => [$id], '--force' => true]);

        return $tenant;
    }
}
