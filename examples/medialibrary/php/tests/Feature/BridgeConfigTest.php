<?php

namespace Tests\Feature;

use Illuminate\Filesystem\Filesystem;
use PHPUnit\Framework\Attributes\DataProvider;
use Symfony\Component\Process\Process;
use Tests\TestCase;

/**
 * What the app's config/cognate-bridge.php says and what the package fills in, as an app of its own
 * reads them: without and with `php artisan config:cache`.
 */
class BridgeConfigTest extends TestCase
{
    /** The file `cargo cognate generate` writes, copied as it is. */
    private const GENERATED = <<<'PHP'
        <?php return [
            'enabled' => true,
            'forward' => ['prefixes' => ['/admin'], 'routes' => ['POST posts'], 'policy' => ['raw' => [], 'uploads' => ['POST files']]],
            'auth' => ['guards' => ['staff']],
            'session' => ['flash' => ['status']],
        ];
        PHP;

    private const ENV = [
        'COGNATE_BRIDGE_FORWARD_RAW' => 'POST /events',
        'COGNATE_BRIDGE_FORWARD_HEADERS' => 'X-Region',
        'COGNATE_BRIDGE_FORWARD_GUARD' => 'false',
        'COGNATE_BRIDGE_CALLBACK_URL' => 'http://127.0.0.1:9',
        'COGNATE_CONNECTOR_TABLE' => '/srv/table.json',
    ];

    private string $dir;

    protected function setUp(): void
    {
        parent::setUp();
        $this->dir = sys_get_temp_dir().'/cognate-config-'.bin2hex(random_bytes(6));
        $files = new Filesystem;
        foreach (['bootstrap/cache', 'config', 'storage/framework/cache', 'storage/framework/views', 'storage/logs'] as $path) {
            mkdir($this->dir.'/'.$path, 0777, true);
        }
        copy(base_path('bootstrap/app.php'), $this->dir.'/bootstrap/app.php');
        copy(base_path('bootstrap/providers.php'), $this->dir.'/bootstrap/providers.php');
        copy(base_path('artisan'), $this->dir.'/artisan');
        foreach ($files->files(config_path()) as $file) {
            copy($file->getPathname(), $this->dir.'/config/'.$file->getFilename());
        }
        foreach (['app', 'database', 'resources', 'routes', 'vendor', 'composer.json'] as $name) {
            symlink(base_path($name), $this->dir.'/'.$name);
        }
        file_put_contents($this->dir.'/show.php', <<<'PHP'
            <?php
            require __DIR__.'/vendor/autoload.php';
            $app = require __DIR__.'/bootstrap/app.php';
            $app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();
            echo json_encode([$app->configurationIsCached(), $app['config']->get('cognate-bridge')]);
            PHP);
    }

    protected function tearDown(): void
    {
        foreach (['app', 'database', 'resources', 'routes', 'vendor', 'composer.json'] as $name) {
            unlink($this->dir.'/'.$name);
        }
        (new Filesystem)->deleteDirectory($this->dir);
        parent::tearDown();
    }

    /**
     * @param  list<string>  $arguments
     * @param  array<string, string>  $env
     */
    private function php(array $arguments, array $env): string
    {
        $process = new Process([PHP_BINARY, ...$arguments], $this->dir, $env + ['APP_KEY' => 'base64:'.base64_encode(str_repeat('k', 32))]);
        $process->mustRun();

        return $process->getOutput();
    }

    /** What the app reads, which `config:cache` must not change. The cached one runs without the variables. */
    private function read(?string $file, array $env = self::ENV): array
    {
        // The one an earlier call of this test cached.
        (new Filesystem)->delete($this->dir.'/bootstrap/cache/config.php');
        if ($file === null) {
            (new Filesystem)->delete($this->dir.'/config/cognate-bridge.php');
        } else {
            file_put_contents($this->dir.'/config/cognate-bridge.php', $file);
        }
        [$cached, $config] = json_decode($this->php(['show.php'], $env), true);
        $this->assertFalse($cached);
        $this->php(['artisan', 'config:cache'], $env);
        [$cached, $again] = json_decode($this->php(['show.php'], []), true);
        $this->assertTrue($cached);
        $this->assertSame($config, $again);

        return $config;
    }

    private static function package(): string
    {
        return dirname((new \ReflectionClass(\Cognate\Bridge\BridgeServiceProvider::class))->getFileName()).'/config/cognate-bridge.php';
    }

    public function test_the_generated_file_copied_as_it_is_keeps_the_other_settings(): void
    {
        $config = $this->read(self::GENERATED);

        $this->assertTrue($config['enabled']);
        $this->assertSame('POST /events', $config['forward']['raw']);
        $this->assertSame('X-Region', $config['forward']['headers']);
        $this->assertFalse($config['forward']['guard']);
        $this->assertSame(64 * 1024 * 1024, $config['forward']['max_body']);
        $this->assertSame(['name', 'email'], $config['auth']['attributes']);
        $this->assertSame(16384, $config['session']['max_value']);
        $this->assertSame('/srv/table.json', $config['connector']['table']);
        // The file's own lists, not mixed with the package's.
        $this->assertSame(['/admin'], $config['forward']['prefixes']);
        $this->assertSame(['POST posts'], $config['forward']['routes']);
        $this->assertSame(['raw' => [], 'uploads' => ['POST files']], $config['forward']['policy']);
        $this->assertSame(['staff'], $config['auth']['guards']);
        $this->assertSame(['status'], $config['session']['flash']);
    }

    public function test_the_same_file_laid_over_the_packages_reads_the_same(): void
    {
        $own = '(static function () { '.str_replace('<?php ', '', self::GENERATED).' })()';
        $laid = '<?php return array_replace_recursive(require '.var_export(self::package(), true).', '.$own.');';

        $this->assertEquals($this->read(self::GENERATED), $this->read($laid));
    }

    public function test_the_published_file_and_none_read_as_the_package_says(): void
    {
        $published = $this->read(file_get_contents(self::package()));

        $this->assertSame('POST /events', $published['forward']['raw']);
        $this->assertSame($published, $this->read(null));
    }

    /** @return array<string, array{string, string, mixed}> */
    public static function one(): array
    {
        return [
            'a number' => ["'forward' => ['max_body' => 5]", 'forward.max_body', 5],
            'false over a variable' => ["'forward' => ['raw' => false]", 'forward.raw', false],
            'null over a variable' => ["'callback' => ['url' => null]", 'callback.url', null],
            'a shorter list' => ["'queue' => ['backoff' => [1]]", 'queue.backoff', [1]],
            'an empty list' => ["'auth' => ['attributes' => []]", 'auth.attributes', []],
            'a map with names of its own' => ["'peers' => ['go' => ['url' => 'http://127.0.0.1:1']]", 'peers', ['go' => ['url' => 'http://127.0.0.1:1']]],
        ];
    }

    #[DataProvider('one')]
    public function test_one_setting_changes_only_itself(string $line, string $key, mixed $value): void
    {
        $config = $this->read("<?php return [{$line}];");
        $expected = $this->read(null);
        data_set($expected, $key, $value);

        $this->assertEquals($expected, $config);
    }
}
