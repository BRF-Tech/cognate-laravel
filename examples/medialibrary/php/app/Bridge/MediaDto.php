<?php

namespace App\Bridge;

use App\Models\Post;
use DateTimeInterface;
use Spatie\MediaLibrary\MediaCollections\Models\Media;

/**
 * What the Rust app gets back for a media item. A data class: every constructor parameter is a
 * public promoted property, so the bridge can describe it in the schema.
 */
final class MediaDto
{
    /**
     * @param  array<string, bool>  $generatedConversions
     */
    public function __construct(
        public readonly int $id,
        public readonly string $uuid,
        public readonly Post $owner,
        public readonly string $collection,
        public readonly string $fileName,
        public readonly ?string $mimeType,
        public readonly int $size,
        public readonly array $generatedConversions,
        public readonly DateTimeInterface $createdAt,
    ) {
    }

    public static function from(Media $media, Post $owner): self
    {
        return new self(
            id: $media->getKey(),
            uuid: (string) $media->uuid,
            owner: $owner,
            collection: $media->collection_name,
            fileName: $media->file_name,
            mimeType: $media->mime_type,
            size: (int) $media->size,
            generatedConversions: array_map('boolval', (array) $media->generated_conversions),
            createdAt: $media->created_at,
        );
    }
}
