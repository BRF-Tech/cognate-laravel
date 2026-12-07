<?php

namespace Modules\Blog\Http\Controllers;

use App\Http\Controllers\Controller;
use Modules\Blog\Models\Article;

class ArticleController extends Controller
{
    public function index()
    {
        return Article::query()->orderByRaw('published_at desc')->get();
    }
}
