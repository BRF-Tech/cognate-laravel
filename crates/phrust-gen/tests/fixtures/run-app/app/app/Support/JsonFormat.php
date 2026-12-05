<?php

namespace App\Support;

final class JsonFormat implements Format
{
    public function renderer(): string
    {
        return JsonRenderer::class;
    }
}
