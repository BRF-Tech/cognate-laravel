<?php

namespace Tests\Feature;

use Composer\InstalledVersions;
use Illuminate\Support\Facades\Route;
use Tests\SymfonyReleases;
use Tests\TestCase;

/**
 * The page PHP answers, with `APP_DEBUG` off, for an HTTP exception whose status has no `errors::`
 * view (php/tests/fixtures/symfony-error-page.json): Laravel's handler renders Symfony's
 * `HtmlErrorRenderer` (`convertExceptionToResponse`). Every status from 400 to 599 is asked for;
 * the table has those Laravel has no view of. The generators' tests check both runtimes' page
 * against it (crates/cognate-gen/tests/php_views.rs and crates/cognate-go-gen/tests/app-tests).
 *
 * The page has a viewport line since symfony/error-handler 7.4.28 and 8.1.16: the table has both
 * pages, and the installed version decides which one is compared.
 *
 * COGNATE_SYMFONY_PAGE_WRITE=1 writes the table: the first time as it answers; then every page must
 * be the table's, and these versions join `versions`.
 */
class SymfonyErrorPageTest extends TestCase
{
    private const TABLE = __DIR__.'/../../../../../php/tests/fixtures/symfony-error-page.json';

    public function test_a_status_without_a_view_gets_symfonys_page(): void
    {
        config(['app.debug' => false]);
        Route::get('symfony-page/{status}', static fn (string $status) => abort((int) $status, 'not shown'));
        $pages = [];
        $page = '';
        for ($status = 400; $status < 600; $status++) {
            if (view()->exists("errors::$status")) {
                continue;
            }
            $response = $this->call('GET', "/symfony-page/$status", [], [], [], ['HTTP_ACCEPT' => 'text/html'])->baseResponse;
            $this->assertSame($status, $response->getStatusCode());
            $this->assertSame('text/html; charset=utf-8', $response->headers->get('Content-Type'));
            $this->assertSame('no-cache, private', $response->headers->get('Cache-Control'));
            $body = (string) $response->getContent();
            $this->assertStringNotContainsString('not shown', $body);
            $pages[(string) $status] = hash('sha256', $body);
            if ($status === 405) {
                $page = $body;
            }
        }
        $version = 'PHP '.PHP_VERSION.', Laravel '.app()->version().', symfony/error-handler '.InstalledVersions::getPrettyVersion('symfony/error-handler');
        [$page405, $statuses] = SymfonyReleases::errorPageHasViewport() ? ['page_405_viewport', 'pages_viewport'] : ['page_405', 'pages'];
        $old = is_file(self::TABLE) ? json_decode((string) file_get_contents(self::TABLE), true, 512, JSON_THROW_ON_ERROR) : null;

        if (getenv('COGNATE_SYMFONY_PAGE_WRITE') === '1') {
            $versions = $old['versions'] ?? [];
            if (isset($old[$statuses])) {
                $this->assertEquals($old[$statuses], $pages, $version.' answers otherwise than '.implode('; ', $versions));
            }
            $versions = array_values(array_unique([...$versions, $version]));
            sort($versions, SORT_NATURAL);
            file_put_contents(self::TABLE, json_encode(array_merge($old ?? [], [
                'format' => 'cognate.symfony-error-page/1',
                'about' => 'The page Laravel answers, with APP_DEBUG off, for an HTTP exception whose status has no errors:: view (Handler::convertExceptionToResponse, Symfony\'s HtmlErrorRenderer): `page_405` = the page of a 405, `pages` = each status\'s page as its sha256; `page_405_viewport` and `pages_viewport` = the same where symfony/error-handler\'s page has its viewport line (7.4.28, 8.1.16 and later in those branches); `versions` = what wrote or confirmed every page of its own. Written and checked by examples/medialibrary/php/tests/Feature/SymfonyErrorPageTest.php.',
                'versions' => $versions,
                $page405 => $page,
                $statuses => $pages,
            ]), JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_THROW_ON_ERROR)."\n");
            $this->markTestSkipped('wrote '.realpath(self::TABLE).' ('.implode('; ', $versions).')');
        }

        $this->assertNotNull($old, 'no '.self::TABLE);
        $this->assertSame($old[$page405], $page);
        $this->assertEquals($old[$statuses], $pages);
    }
}
