<?php

declare(strict_types=1);

// php store.php <app> <session cookie> plain|none|age|mark|out|stale|unread|flash|empty|id|dump: changes or prints the session the
// browser's (encrypted) cookie names, with the app's own session store. The app's settings come from the
// environment.
//
// plain  the password hash in its older form: the hash itself
// none   no password hash
// age    last used three hours ago
// mark   something of the visitor's own in it
// out    no login, the rest kept
// stale  no login, and the password hash of another one
// unread a value no program is told, where the board looks for its flash
// flash  something flashed for the next request
// empty  nothing at all
// id     changes nothing; prints the ID's digest
// dump   changes nothing; prints the keys, the old input, the token's digest, the pages it remembers, the flash's keys and
//        the row's columns
//
// php store.php <app> <remember cookie> recaller:<cookie's name>:plain|<user's ID>: prints that cookie as it
// is under the encryption, or encrypted again for another user.
//
// Every other form prints the session's password hash, which no log may show.

[, $app, $cookie, $how] = $argv;
require $app.'/vendor/autoload.php';
$laravel = require $app.'/bootstrap/app.php';
$laravel->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

$plain = $laravel->make('encrypter')->decrypt(rawurldecode($cookie), false);
$id = substr($plain, strpos($plain, '|') + 1);
$config = $laravel->make('config');
$store = $laravel->make('session')->driver();
$row = fn () => $laravel->make('db')->table('sessions')->where('id', $id);
$database = $config->get('session.driver') === 'database';

if (str_starts_with($how, 'recaller:')) {
    [, $name, $as] = explode(':', $how);
    $encrypter = $laravel->make('encrypter');
    $other = preg_replace('/^[^|]+/', $as, $id);
    echo rawurlencode($as === 'plain' ? $id : $encrypter->encrypt(Illuminate\Cookie\CookieValuePrefix::create($name, $encrypter->getKey()).$other, false));
    exit(0);
}
if ($how === 'id') {
    echo sha1($id);
    exit(0);
}
if ($how === 'dump') {
    $raw = $store->getHandler()->read($id);
    $data = json_decode($raw, true) ?? @unserialize($raw);
    if (! is_array($data)) {
        fwrite(STDERR, "the session can't be read\n");
        exit(1);
    }
    $keys = array_keys($data);
    sort($keys);
    $flash = array_map(function (array $list): array {
        sort($list);

        return $list;
    }, $data['_flash'] ?? []);
    ksort($flash);
    echo json_encode([
        'keys' => $keys,
        'token' => isset($data['_token']) ? sha1($data['_token']) : null,
        'previous' => $data['_previous'] ?? null,
        'intended' => $data['url']['intended'] ?? null,
        'input' => isset($data['_old_input']) ? array_diff_key($data['_old_input'], ['_token' => 1]) : null,
        'flash' => $flash,
        'row' => $database ? $row()->first(['user_id', 'ip_address', 'user_agent']) : null,
    ]);
    exit(0);
}

$store->setId($id);
$store->start();
echo $store->get('password_hash_web', '');
if ($how === 'age') {
    $then = time() - 3 * 3600;
    $aged = $database ? $row()->update(['last_activity' => $then]) === 1 : touch($config->get('session.files').'/'.$id, $then);
    exit($aged ? 0 : 1);
}
$user = null;
foreach ($store->all() as $key => $value) {
    if (str_starts_with($key, 'login_web_')) {
        $user = $value;
    }
}
if ($user === null) {
    fwrite(STDERR, "no user in the session\n");
    exit(1);
}
match ($how) {
    'plain' => $store->put('password_hash_web', $laravel->make('db')->table('users')->where('id', $user)->value('password')),
    'none' => $store->forget('password_hash_web'),
    'mark' => $store->put('cart', 'kept'),
    'out' => $store->forget(array_filter(array_keys($store->all()), fn ($key) => str_starts_with($key, 'login_web_') || $key === 'password_hash_web')),
    'unread' => $store->put('status', 'not flashed'),
    'flash' => $store->flash('seen', 'Seen once.'),
    'empty' => $store->flush(),
    'stale' => $store->put('password_hash_web', 'the hash of another password'),
};
if ($how === 'stale') {
    $store->forget(array_filter(array_keys($store->all()), fn ($key) => str_starts_with($key, 'login_web_')));
}
$store->save();
if ($how === 'mark' && $database) {
    $row()->update(['user_id' => $user, 'ip_address' => '192.0.2.1', 'user_agent' => 'before']);
}
