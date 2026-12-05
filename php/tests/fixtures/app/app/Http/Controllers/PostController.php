<?php

namespace App\Http\Controllers;

use App\Models\Post;
use Illuminate\Http\JsonResponse;
use Illuminate\Http\Request;

final class PostController extends Controller
{
    public function index(): JsonResponse
    {
        $posts = Post::query()->with('author')->published()->get();

        return response()->json($posts->map(fn (Post $post): array => [
            'title' => $post->title,
            'author' => $post->author->name,
        ]));
    }

    /**
     * @return array{title: string, comments: int}
     */
    public function show(Post $post): array
    {
        return [
            'title' => $post->title,
            'comments' => $post->comments->count(),
        ];
    }

    public function store(Request $request)
    {
        $data = $request->validate([
            'title' => 'required|string|max:200',
            'body' => 'nullable|string',
        ]);

        $post = $request->user()->posts()->create($data);

        return response()->json($post, 201);
    }

    public function legacy($id)
    {
        return Post::findOrFail($id);
    }
}
