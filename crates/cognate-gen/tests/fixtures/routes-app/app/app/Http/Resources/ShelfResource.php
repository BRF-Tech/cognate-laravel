<?php

namespace App\Http\Resources;

use Illuminate\Http\Request;
use Illuminate\Http\Resources\Json\JsonResource;

class ShelfResource extends JsonResource
{
    public function toArray(Request $request): array
    {
        return [
            'id' => $this->id,
            'name' => $this->name,
            'room' => new RoomResource($this->whenLoaded('room')),
            'books' => BookResource::collection($this->whenLoaded('books')),
            'made' => ['at' => $this->created_at],
        ];
    }
}
