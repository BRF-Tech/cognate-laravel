<?php

namespace App\Support;

final class CsvFormat implements Format
{
    public function renderer(): string
    {
        return CsvRenderer::class;
    }
}
