<?php

declare(strict_types=1);

namespace App\Weaving;

use App\Models\Skein;
use Illuminate\Support\Collection;

/** What a loom wove: its draft, the first skein it took and the bobbin's skeins by code. */
final class Weft
{
    /**
     * @param  Collection<string, Skein>  $byCode
     */
    public function __construct(
        public readonly Draft $draft,
        public readonly ?Skein $first,
        public readonly Collection $byCode,
    ) {}

    public function skein(string $code): ?Skein
    {
        return $this->byCode->get($code);
    }
}
