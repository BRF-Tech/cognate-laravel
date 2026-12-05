<?php

namespace Tests\Feature;

use Tests\TestCase;

class PostTest extends TestCase
{
    public function test_index(): void
    {
        exec('true');
        $this->get('/posts')->assertOk();
    }
}
