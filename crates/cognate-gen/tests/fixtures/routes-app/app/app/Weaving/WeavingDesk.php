<?php

declare(strict_types=1);

namespace App\Weaving;

use App\Models\Skein;
use Illuminate\Support\Facades\DB;
use LogicException;

final class WeavingDesk
{
    public function __construct(private readonly PatternBook $book) {}

    public function weave(string $patternId, string $zone, int $part, int $bobbin): Weft
    {
        $pattern = $this->book->lookup($patternId);
        if ($pattern === null) {
            throw new UnknownPattern;
        }
        $ready = Skein::query()->where('bobbin', $bobbin)->orderBy('id')->get()
            ->filter(fn (Skein $skein): bool => $skein->held < 5)->values();
        if ($ready->isEmpty()) {
            throw new EmptyBobbin;
        }
        $loom = app($pattern->loomClass());
        $draft = $loom->draft($part, $zone);

        return new Weft($draft, $ready->first(), $ready->keyBy('code'));
    }

    public function knot(string $zone): string
    {
        $pattern = $this->book->lookup('plain');
        if ($pattern === null) {
            throw new UnknownPattern;
        }
        $loom = app($pattern->loomClass());
        $draft = $loom->draft(1, $zone);

        return $draft->knot;
    }

    /** Stores a skein; some codes make it fail after the row is written. */
    public function tie(string $code): int
    {
        $id = 0;
        try {
            $id = DB::transaction(function () use ($code): int {
                $skein = Skein::create(['code' => $code, 'bobbin' => 8]);
                if ($code === 'frayed' || $code === 'short' || $code === 'odd') {
                    throw new LogicException($code);
                }

                return $skein->id;
            });
        } catch (LogicException $e) {
            throw $this->fault($e);
        }

        return $id;
    }

    private function fault(LogicException $e): WeavingFault
    {
        $reason = $e->getMessage();

        return new WeavingFault(
            match ($reason) {
                'frayed' => 'The thread is frayed.',
                'short' => 'The thread is too short.',
                default => 'The loom stopped.',
            },
            $reason,
            match ($reason) {
                'short' => 409,
                'frayed' => 422,
                default => 500,
            },
        );
    }

    /** A code no skein has yet: three tries, then the long one. */
    public function freeCode(string $stem): string
    {
        for ($try = 0; $try < 3; $try++) {
            $code = $stem.'-'.$try;
            if (! Skein::query()->where('code', $code)->exists()) {
                return $code;
            }
        }

        return $stem.'-long';
    }
}
