<?php

namespace App\Http\Controllers;

use App\Http\Requests\StorePostRequest;
use App\Models\Post;
use Illuminate\Http\Request;

class PostController extends Controller
{
    public function index()
    {
        $posts = Post::query()->latest()->get();
        foreach ($posts as $post) {
            echo $post->author->name;
        }

        return view('posts.index', ['posts' => $posts]);
    }

    public function featured()
    {
        $posts = Post::with('author')->get();
        foreach ($posts as $post) {
            echo $post->author->name;
        }
    }

    public function update(Request $request, Post $post)
    {
        $data = $request->validate(['title' => 'required|string']);
        $post->update($data);

        return $post->comments;
    }

    public function store(StorePostRequest $request)
    {
        return Post::create($request->validated());
    }
}
