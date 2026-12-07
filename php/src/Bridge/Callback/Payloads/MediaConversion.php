<?php

declare(strict_types=1);

namespace Cognate\Bridge\Callback\Payloads;

use Cognate\Bridge\Callback\EventPayload;

/**
 * spatie/laravel-medialibrary's ConversionHasBeenCompletedEvent (and ConversionWillStartEvent):
 * which media, of which model, and which conversion.
 *
 *     {"media": {"type": "media", "id": 7}, "model": {"type": "post", "id": 1},
 *      "collection": "photos", "conversion": "thumb", "file_name": "beach.jpg"}
 */
final class MediaConversion implements EventPayload
{
    public function payload(object $event): array
    {
        $media = $event->media ?? null;
        $conversion = $event->conversion ?? null;
        if (! is_object($media)) {
            return [];
        }

        return [
            'media' => ['type' => $media->getMorphClass(), 'id' => $media->getKey()],
            'model' => ['type' => (string) $media->model_type, 'id' => $media->model_id],
            'collection' => (string) $media->collection_name,
            'conversion' => is_object($conversion) && method_exists($conversion, 'getName') ? $conversion->getName() : null,
            'file_name' => (string) $media->file_name,
        ];
    }
}
