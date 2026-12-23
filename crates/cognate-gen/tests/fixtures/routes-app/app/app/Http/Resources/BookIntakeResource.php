<?php

namespace App\Http\Resources;

use Illuminate\Http\Request;
use Illuminate\Http\Resources\Json\JsonResource;

class BookIntakeResource extends JsonResource
{
    public function toArray(Request $request): array
    {
        return [
            'title' => $this->title,
            'pages' => $this->pages,
            'copies' => $this->copies,
            'shelf_id' => $this->shelf_id,
        ];
    }
}
