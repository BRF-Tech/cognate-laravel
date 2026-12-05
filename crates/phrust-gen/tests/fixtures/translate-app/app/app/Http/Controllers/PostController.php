<?php

namespace App\Http\Controllers;

use App\Models\Post;

/**
 * Post pages. Labels come from App\Services\Reports\Label (named here, so the Rust app keeps it).
 */
class PostController extends Controller
{
    public function index()
    {
        return Post::where('published', true)->orderByDesc('id')->limit(10)->get();
    }

    public function show(Post $post)
    {
        return response()->json(['data' => $post, 'title' => strtoupper($post->title)]);
    }

    public function stats()
    {
        $count = Post::query()->count();
        $any = Post::query()->exists();

        return ['count' => $count, 'any' => $any, 'label' => $any ? 'some' : 'none'];
    }

    public function first(int $id)
    {
        $post = Post::find($id) ?? Post::findOrFail(1);
        abort_if($post->title === '', 404);

        return redirect('/posts/'.$post->id);
    }
}
