<?php

declare(strict_types=1);

namespace App\Http\Middleware;

use App\Models\Note;
use Closure;
use Illuminate\Http\Request;
use Symfony\Component\HttpFoundation\Response;

/**
 * After the request, names the notes of the tenant the handler started (stancl keeps it
 * initialized for the rest of the request) in a header.
 */
class StampNoteTitles
{
    public function handle(Request $request, Closure $next): Response
    {
        $response = $next($request);

        $titles = [];
        if (tenancy()->initialized) {
            $titles = Note::query()->orderBy('id')->get()
                ->flatMap(fn (Note $n): array => [$n->title, $n->title])
                ->map(fn (string $t): string => str_contains($t, ' ') ? $t : 'note:'.$t)
                ->unique()
                ->values()
                ->all();
        }

        $response->headers->set('X-Note-Titles', trim('notes '.implode(',', $titles)));

        return $response;
    }
}
