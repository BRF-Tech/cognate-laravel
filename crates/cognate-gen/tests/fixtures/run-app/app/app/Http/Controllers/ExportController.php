<?php

namespace App\Http\Controllers;

use App\Support\FormatRegistry;

class ExportController
{
    public function __construct(private readonly FormatRegistry $formats)
    {
    }

    /** The class comes from config(): not proved, so the generator asks. */
    public function driver(): array
    {
        $driver = app(config('exports.driver'));

        return ['driver' => $driver::class];
    }

    /** The class comes from the format's renderer(): proved from every implementation. */
    public function render(string $name): array
    {
        $format = $this->formats->get($name);
        abort_if($format === null, 404);
        $renderer = app($format->renderer());

        return ['renderer' => $renderer::class];
    }
}
