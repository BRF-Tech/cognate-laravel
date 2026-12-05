<?php

namespace Tests\Feature;

use App\Models\User;
use App\Services\PostDigest;
use Illuminate\Foundation\Testing\RefreshDatabase;
use Tests\TestCase;

final class PostDigestTest extends TestCase
{
    use RefreshDatabase;

    public function test_the_digest_lists_every_post_with_its_author(): void
    {
        $user = User::query()->create([
            'name' => 'Ada',
            'email' => 'ada@example.test',
            'password' => 'fixture-password',
        ]);

        foreach (['First', 'Second'] as $title) {
            $post = $user->posts()->create(['title' => $title, 'body' => 'Body of '.$title]);
            $post->comments()->create(['body' => 'Nice']);
        }

        $rows = (new PostDigest)->build();

        $this->assertSame(['Ada', 'Ada'], array_column($rows, 'author'));
        $this->assertSame([1, 1], array_column($rows, 'comments'));
    }
}
