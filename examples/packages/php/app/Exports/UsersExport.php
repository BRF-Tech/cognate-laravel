<?php

namespace App\Exports;

use App\Models\User;
use Illuminate\Support\Collection;
use Maatwebsite\Excel\Concerns\Exportable;
use Maatwebsite\Excel\Concerns\FromCollection;
use Maatwebsite\Excel\Concerns\WithHeadings;

/**
 * maatwebsite/excel: every user as a row. The Rust app gets the file through the generated
 * adapter (`excel.exportUsers`), a Download.
 */
class UsersExport implements FromCollection, WithHeadings
{
    use Exportable;

    public function collection(): Collection
    {
        return User::query()->orderBy('id')->get(['id', 'name', 'email']);
    }

    public function headings(): array
    {
        return ['id', 'name', 'email'];
    }
}
