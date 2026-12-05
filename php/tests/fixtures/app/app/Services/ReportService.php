<?php

namespace App\Services;

final class ReportService
{
    /**
     * @var array<string, int>
     */
    private array $counts = [];

    private $cache;

    /**
     * @var list<string>
     */
    public $labels = [];

    public mixed $extra = null;

    public function __construct(
        private readonly string $title,
        protected $clock = null,
    ) {}

    public function add(string $key, int $by = 1): void
    {
        $this->counts[$key] = ($this->counts[$key] ?? 0) + $by;
        $this->cache = null;
    }

    /**
     * @param  array<string, int>  $rows
     */
    public function merge($rows): static
    {
        foreach ($rows as $key => $by) {
            $this->add($key, $by);
        }

        return $this;
    }

    public function total(): int
    {
        return $this->cache ??= array_sum($this->counts);
    }

    public function format($value, string ...$suffixes)
    {
        return $value.implode('', $suffixes);
    }

    /**
     * @return array{title: string, total: int}
     */
    public function toArray(): array
    {
        return ['title' => $this->title, 'total' => $this->total()];
    }
}
