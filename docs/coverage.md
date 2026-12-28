# What works, and what answers 501

With PHP connected, a route the generator can't translate in full [stays PHP's](generate.md#routes-left-to-php).
This page says what those routes are: each `501` below is what the generated app answers without PHP, or with
`--untranslated=501`. With PHP connected, two cases can still answer `501`. [Routes left to
PHP](generate.md#routes-left-to-php) explains both:

- An app that leaves PHP no route and keeps a session of its own, on a route with a session: for input only PHP
  can judge, and for a stored value, an answer or an error only PHP handles, such as a date past the year 9999 or
  `NaN` in a JSON answer. `generate` says how many routes that may be. Generate the app with `--session php` to
  avoid it.
- A route that did something that can't be taken back, and then meets a value no analysis of the app foresees: a
  stored value in a form the app doesn't read. Before that, PHP answers the request instead.

What the generator can't translate isn't guessed. The route answers `501 Not Implemented`, and
`cognate/report.json` says why, with the file and line. A handler that is only partly translated stops
before its first write. A few translated handlers can still answer 501 after a write and keep what they
wrote; the report [names them](generate.md#a-501-after-a-write).

This is a goal the project tests against, not a guarantee. Known differences from PHP are still being
closed, so [compare every route](diff.md) before you rely on it.

## By feature

Both targets come from the same analysis, but Go covers less than Rust today.

| | Laravel Rust 0.5.0 | Laravel Go 0.5.0 |
|---|---|---|
| Routes, middleware, inline `validate()`, handlers | Translated by rules; other constructs answer 501 | Fewer constructs than Rust |
| Validation rules | The common rules run as Laravel runs them: on the value as it was sent, in the rules' order, with its English messages. Any other rule answers 501 | The same |
| Laravel's own routes (`/up`, `sanctum/csrf-cookie`, `Route::view()`) | Yes; forwarded to PHP where the app listens to the health event or the route's settings can't be read | The same |
| Form requests (`store(StorePostRequest $request)`) | Yes, for a class with `rules()`, `messages()`, `attributes()`, a one-line `authorize()` and a `prepareForValidation()` that only merges input; `withValidator()`, `after()` and computed rules answer 501 | The same |
| Models and relations | Yes; some relations in JSON answer 501 | Fewer: belongs-to, has-one, has-many and many-to-many relations load; polymorphic ones answer 501 |
| `SoftDeletes` | Yes: queries, relations and route binding leave the deleted rows out, and `delete()`, `restore()`, `forceDelete()`, `withTrashed()`, `onlyTrashed()`, `firstOrCreate()` and `updateOrCreate()` work; `destroy()` on such a model answers 501 | The same |
| Models with a package trait other than Sanctum's `HasApiTokens` | 501 where the model is used | 501 where the model is used |
| `withCount('comments')` | Yes; a condition, an alias or `orderBy('comments_count')` answers 501 | The same; many-to-many relations answer 501 |
| `create([...])`, `update([...])` with the keys written out | Yes; some cases answer 501 | Yes; more cases answer 501 |
| `create($data)`, `update($data)`, `fill($data)` with a whole array | Yes, for the array `$request->validate([...])` returned, changed or not; 501 for any other array | The same |
| `$post->tags()->sync($ids)`, `attach()`, `detach()`, `syncWithoutDetaching()`, `toggle()` | Yes, with integer ids; attributes for the join table answer 501 | The same |
| `$model->delete()`, `destroy($id)` | Yes; 501 when an observer listens to `deleting`, or its `deleted` can't be translated | The same |
| `->when($value, fn ($query) => $query->where(...))`, `where($column, 'like', ...)` | Yes, for `where()` clauses on the request's own input or a variable; other callbacks answer 501 | The same |
| `paginate()`, `simplePaginate()` in JSON answers | Yes; `cursorPaginate()` and `appends()` answer 501 | The same |
| `{{ $posts->links() }}` and a page in a view | Translated for Laravel's own Tailwind view; not compared with PHP yet | The same |
| API resources (`new PostResource($post)`, `PostResource::collection($posts)`, `whenLoaded()`) | Yes, for a class with one `toArray()` that returns an array; `when()`, `mergeWhen()` and `ResourceCollection` classes answer 501 | The same |
| `redirect()`, `back()`, `to_route()` with `with()`, `withErrors()`, `withInput()`, `onlyInput()` | Yes, in the generated app's own session, or in PHP's when the bridge shares it; computed keys, flashed objects and headers answer 501 | The same |
| Service classes, Blade views, language files | Translated by rules; other constructs answer 501 | Fewer constructs than Rust |
| Blade components (`<x-...>`), component layouts too | Yes, for anonymous components with attributes and a default slot; class components, `<x-dynamic-component>` and `$attributes` answer 501 | The same |
| Jobs | Translated by rules, on the `sync`, `database` and `redis` drivers; another driver answers 501 | The same drivers; [fewer constructs](go.md#queued-jobs) |
| Console commands | Translated by rules | Not yet |
| Policies (`Gate::authorize()`, `$user->can()`, `@can`) | Yes, for the policy Laravel finds by the model's name; `before()`, any other gate and the `can:` middleware answer 501 | The same |
| Laravel's HTTP client | Yes | For single requests; `Http::pool()`, `retry()`, `asForm()` and a query answer 501 |
| Package calls inside a handler | Some, through the bridge | Not yet |
| Package routes (Filament, Livewire, Horizon) | Forwarded to PHP | Forwarded to PHP |
| Rate-limited routes (`throttle`) | 501 | 501 |

## Limits to know first

- The databases are SQLite, PostgreSQL and MySQL 8.4. MariaDB and other MySQL versions stop the generation.
- MySQL has limits of its own. [Some column types, indexes and connection settings](generate.md#mysql-84-base-migrations) stop the generation, and some queries and values answer 501. CI compares both targets with PHP on MySQL 8.4 for small test apps. `cargo cognate diff` can't restore a MySQL database, so it doesn't prove a route there.
- Feature tests, notifications, mail and queued event listeners aren't generated. A listener that runs at once is translated where a translated handler fires its event.
- Queries without a model (`DB::table()`) answer 501. So do most cache calls; on Laravel Rust, `Cache::remember()` in a `return` works on the `database` and `array` stores.
- Dynamic PHP, such as `eval` or a method name computed at run time, is mostly reported and not translated.
- On SQLite the generated app keeps the file's journal mode, as PHP does. Laravel Rust reads it when it starts, so don't change it while the app runs. If the generator can't read the setting in `config/database.php`, [set `DB_JOURNAL_MODE`](generate.md#database-connections-and-transaction-errors).
- The generated app has one database connection, PHP's default one, and a tenant's own. A query on a second connection answers 501.
- The generated app has a session store of its own. Through the bridge its web routes can use PHP's session, which PHP keeps; without the bridge, a user logged in to PHP is a guest there.
- Some answers differ in form: some error pages aren't PHP's, and request body limits are the target framework's.

The full lists: [Rust and shared limits](generate.md#limitations),
[what Go doesn't render yet](go.md#what-the-laravel-go-target-doesnt-render-yet).
