<?php

namespace App\Models;

trait FillsPrice
{
    public static function bootFillsPrice(): void
    {
        static::creating(function ($model) {
            if (blank($model->price)) {
                $model->price = '7.50';
            }
        });
    }

    public function label(): string
    {
        return "fare $this->id";
    }
}
