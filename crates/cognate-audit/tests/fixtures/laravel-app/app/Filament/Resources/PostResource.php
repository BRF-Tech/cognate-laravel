<?php

namespace App\Filament\Resources;

use App\Filament\Resources\PostResource\Pages\ListPosts;
use App\Models\Post;
use Filament\Resources\Resource;

class PostResource extends Resource
{
    protected static ?string $model = Post::class;

    public static function getPages(): array
    {
        return ['index' => ListPosts::route('/')];
    }
}
