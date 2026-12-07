<?php

namespace App\Bridge;

use App\Models\Post;
use Cognate\Bridge\Expose;

/**
 * spatie/laravel-medialibrary for the Rust app.
 *
 * The Rust app writes an upload to the shared inbox directory and calls `media.add` with the
 * file's name there; medialibrary moves the file onto its disk, writes the `media` row and runs
 * its events (and its conversions, on the PHP queue, when a model registers any).
 */
#[Expose('media')]
final class MediaService
{
    public function __construct(private readonly Inbox $inbox)
    {
    }

    /**
     * Attach a file from the shared inbox to a post.
     */
    #[Expose]
    public function add(Post $post, string $path, string $collection = 'default'): MediaDto
    {
        $media = $post->addMedia($this->inbox->resolve($path))->toMediaCollection($collection);

        return MediaDto::from($media, $post);
    }

    /**
     * The media of a post, oldest first.
     *
     * @return list<MediaDto>
     */
    #[Expose(idempotent: true)]
    public function list(Post $post, string $collection = 'default'): array
    {
        return $post->getMedia($collection)
            ->map(fn ($media) => MediaDto::from($media, $post))
            ->values()
            ->all();
    }

    /**
     * Not exposed: public, but without #[Expose], so the bridge can't call it.
     */
    public function purge(Post $post): void
    {
        $post->clearMediaCollection();
    }
}
