<?php

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Spatie\MediaLibrary\HasMedia;
use Spatie\MediaLibrary\InteractsWithMedia;
use Spatie\MediaLibrary\MediaCollections\Models\Media;

/**
 * The "shadow" model on the PHP side: medialibrary's HasMedia and its collections live here,
 * while the Rust app reads the `media` rows directly.
 */
class Post extends Model implements HasMedia
{
    use InteractsWithMedia;

    protected $fillable = ['title', 'user_id'];

    public function registerMediaCollections(): void
    {
        $this->addMediaCollection('default');
        $this->addMediaCollection('attachments');
        $this->addMediaCollection('images');
    }

    /**
     * A thumbnail of every image (GD): made at once (nonQueued), so its "conversion completed"
     * event fires inside the request that added the image. The bridge's event callbacks
     * (cognate-bridge.callback.events) queue the Rust app's callback from there.
     */
    public function registerMediaConversions(?Media $media = null): void
    {
        $this->addMediaConversion('thumb')
            ->width(16)
            ->height(16)
            ->performOnCollections('images')
            ->nonQueued();
    }
}
