<?php

namespace App\Bridge;

/**
 * An uploaded file as PHP saw it.
 */
final class FileInfo
{
    public function __construct(
        public readonly string $name,
        public readonly string $type,
        public readonly int $size,
        public readonly string $sha256,
        public readonly string $label,
    ) {
    }
}
