<?php

namespace App\Http\Resources;

use Illuminate\Http\Request;
use Illuminate\Http\Resources\Json\JsonResource;

class BookResource extends JsonResource
{
    public function toArray(Request $request): array
    {
        return [
            'id' => $this->resource->id,
            'title' => $this->title,
            'pages' => $this->pages,
            'binding' => $this->binding,
            'kept' => ['wear' => $this->resource->wear],
            'long' => $this->pages > 300,
            'shelf' => new ShelfResource($this->whenLoaded('shelf')),
        ];
    }
}
