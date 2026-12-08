<?php

namespace App\Http\Controllers;

use App\Models\User;

/**
 * Users' cast columns: `password` is hashed and `note` encrypted when they are written, and
 * `note` is decrypted when it is read.
 */
class UserController
{
    public function store(string $name)
    {
        $user = User::create([
            'name' => $name,
            'email' => $name.'@example.com',
            'password' => 'secret '.$name,
            'note' => 'a note for '.$name,
        ]);

        return ['id' => $user->id, 'note' => $user->note];
    }

    public function password(User $user, string $password)
    {
        $user->update(['password' => $password]);

        return ['note' => $user->note];
    }
}
