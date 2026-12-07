<?php

namespace App\Console\Commands;

use App\Services\OrderStats;
use App\Services\ReportFormatter;
use Illuminate\Console\Command;

class SummarizeOrders extends Command
{
    protected $signature = 'orders:summarize
                            {label? : Printed before the summary}
                            {--limit=10 : How many orders a report may hold}
                            {--detailed : Print the table}';

    protected $description = 'Print a summary of the open orders.';

    public function __construct(private readonly ReportFormatter $formatter)
    {
        parent::__construct();
    }

    public function handle(OrderStats $stats): int
    {
        $open = $stats->countOpen();
        $limit = (int) $this->option('limit');

        $this->info($this->formatter->line('open', $open));
        $this->comment('<info>limit</info> '.$limit);
        $this->warn('Reports over the limit are cut.');
        $this->error('<fg=red>Orders without a customer are skipped.</>');

        if ($this->option('detailed')) {
            $this->table(['Status', 'Count'], [['open', $open], ['limit', $limit]]);
        }

        $bar = $this->output->createProgressBar(3);
        $bar->advance();
        $bar->advance(2);
        $bar->finish();
        $this->newLine(2);
        $this->line('Done.', 'comment');

        return self::SUCCESS;
    }
}
