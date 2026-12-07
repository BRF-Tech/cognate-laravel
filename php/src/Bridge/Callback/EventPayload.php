<?php

declare(strict_types=1);

namespace Cognate\Bridge\Callback;

/**
 * Turns a package event into the plain data its callback carries (see EventCallbacks).
 */
interface EventPayload
{
    /**
     * @return array<string, mixed> scalars, arrays and nulls only
     */
    public function payload(object $event): array;
}
