<?php

namespace App\Http\Controllers;

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Process;
use Symfony\Component\Process\Process as SymfonyProcess;

class ReportController extends Controller
{
    public function show(string $id)
    {
        $rows = DB::select('select * from reports where id = ?', [$id]);
        $total = DB::table('reports')->selectRaw('count(*) as total')->value('total');
        $raw = DB::raw('now()');

        exec('wkhtmltopdf report.html report.pdf');
        $size = shell_exec('du -sh storage');
        $who = `whoami`;
        Process::run(['zip', 'report.zip', 'report.pdf']);
        (new SymfonyProcess(['ls']))->run();

        $plain = $this->decryptRaw($id);

        return compact('rows', 'total', 'raw', 'size', 'who', 'plain');
    }

    // An app method whose name ends in "Raw" is not raw SQL.
    private function decryptRaw(string $value): string
    {
        return $value;
    }
}
