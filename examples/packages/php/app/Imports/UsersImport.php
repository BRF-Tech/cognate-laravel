<?php

namespace App\Imports;

use App\Models\User;
use Illuminate\Support\Collection;
use Maatwebsite\Excel\Concerns\Importable;
use Maatwebsite\Excel\Concerns\ToCollection;
use Maatwebsite\Excel\Concerns\WithHeadingRow;

/**
 * maatwebsite/excel: users from a spreadsheet (`name`, `email` columns). The Rust app sends the
 * file with the call (an upload) through the generated adapter (`excel.importUsers`).
 */
class UsersImport implements ToCollection, WithHeadingRow
{
    use Importable;

    public function collection(Collection $rows): void
    {
        foreach ($rows as $row) {
            User::query()->firstOrCreate(
                ['email' => (string) $row['email']],
                ['name' => (string) $row['name'], 'password' => bin2hex(random_bytes(16))],
            );
        }
    }
}
