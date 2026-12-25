//! A job on a queue connection the generated app can't use (`body::tx::unsent_gap`): the route that
//! sends it isn't `generated`, whoever names the connection, and neither is one whose job, or
//! `Queue::route()`, sets its queue options where the generator doesn't read them, or whose job isn't
//! generated. Both targets' tests check copies of tx-app.

use std::path::{Path, PathBuf};

use cognate_gen::Generated;
use cognate_gen::report::{Gap, Status};

use crate::route_middleware::{copy, route_units};
use crate::throttled_routes::replace;

/// The route whose handler sends the job, as the handler's last step before the answer.
const BILL: &str = "route:POST api/orders/{order}/bill";

const CONTROLLER: &str = "app/Http/Controllers/OrderController.php";
const JOB: &str = "app/Jobs/IssueInvoice.php";
const QUEUE: &str = "config/queue.php";
const SENT: &str = "IssueInvoice::dispatch($order->id)->onQueue('billing');";
const DEFAULT: &str = "'default' => env('QUEUE_CONNECTION', 'database'),";
const CONSTRUCTOR: &str = "    public function __construct(public int $orderId) {}\n";
const HANDLE: &str =
    "        $issued = Invoice::query()->where('order_id', $this->orderId)->count();\n";
const ON_REDIS: &str = "IssueInvoice::dispatch($order->id)->onConnection('redis');";
const REDIS_QUEUE: &str = "'queue' => env('REDIS_QUEUE', 'default'),";
const COMPUTED: &str = "'queue' => strtolower('Default'),";
const CLASS: &str = "class IssueInvoice implements ShouldQueue\n";

/// What changes in tx-app (file, text, its replacement), and what the report then says.
type Case = (
    &'static [(&'static str, &'static str, &'static str)],
    &'static str,
);

const CASES: &[Case] = &[
    (
        &[(
            CONTROLLER,
            SENT,
            "IssueInvoice::dispatch($order->id)->onConnection('deferred');",
        )],
        "job on the queue driver `deferred`",
    ),
    (
        &[(
            CONTROLLER,
            SENT,
            "dispatch(new IssueInvoice($order->id))->onConnection('background');",
        )],
        "job on the queue driver `background`",
    ),
    (
        &[(
            CONTROLLER,
            SENT,
            "IssueInvoice::dispatch($order->id)->onConnection('failover');",
        )],
        "job on the queue driver `failover`",
    ),
    // The driver decides, not the connection's name.
    (
        &[
            (
                CONTROLLER,
                SENT,
                "IssueInvoice::dispatch($order->id)->onConnection('database');",
            ),
            (QUEUE, "'driver' => 'database'", "'driver' => 'deferred'"),
        ],
        "job on the queue driver `deferred`",
    ),
    (
        &[
            (CONTROLLER, SENT, "IssueInvoice::dispatchSync($order->id);"),
            (QUEUE, "'driver' => 'sync'", "'driver' => 'background'"),
        ],
        "job on the queue driver `background`",
    ),
    (
        &[
            (CONTROLLER, SENT, ON_REDIS),
            (QUEUE, "'driver' => 'redis'", "'driver' => 'sqs'"),
        ],
        "job on the queue driver `sqs`",
    ),
    (
        &[(QUEUE, DEFAULT, "'default' => env('QUEUE_CONNECTION'),")],
        "job on the queue driver `null`",
    ),
    (
        &[
            (CONTROLLER, SENT, ON_REDIS),
            (QUEUE, "'driver' => 'redis'", "'driver' => 'database'"),
        ],
        "job on a queue connection of another name than `database`",
    ),
    (
        &[(CONTROLLER, SENT, ON_REDIS), (QUEUE, REDIS_QUEUE, COMPUTED)],
        "job on a Redis connection that isn't read",
    ),
    (
        &[
            (
                QUEUE,
                DEFAULT,
                "'default' => env('QUEUE_CONNECTION', 'redis'),",
            ),
            (QUEUE, REDIS_QUEUE, COMPUTED),
        ],
        "job on a Redis connection that isn't read",
    ),
    // The job runs in the request, and sends one itself.
    (
        &[
            (CONTROLLER, SENT, "IssueInvoice::dispatchSync($order->id);"),
            (
                JOB,
                HANDLE,
                "        NotifyWarehouse::dispatch($this->orderId);\n        $issued = 0;\n",
            ),
            (
                QUEUE,
                DEFAULT,
                "'default' => env('QUEUE_CONNECTION', 'redis'),",
            ),
            (QUEUE, "'driver' => 'redis'", "'driver' => 'sqs'"),
        ],
        "job on the queue driver `sqs`",
    ),
    (
        &[(JOB, HANDLE, "        $issued = eval('return 0;');\n")],
        "dispatch of `IssueInvoice`, whose job isn't generated",
    ),
    (
        &[(QUEUE, DEFAULT, "'default' => 'deferred',")],
        "job on the queue driver `deferred`",
    ),
    (
        &[(
            JOB,
            CONSTRUCTOR,
            "    public $connection = 'deferred';\n\n    public function __construct(public int $orderId) {}\n",
        )],
        "job on the queue driver `deferred`",
    ),
    (
        &[(
            JOB,
            CONSTRUCTOR,
            "    public function __construct(public int $orderId)\n    {\n        $this->onQueue('billing')->onConnection('deferred');\n    }\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    (
        &[(
            JOB,
            CONSTRUCTOR,
            "    private const LATER = 'deferred';\n\n    public $connection = self::LATER;\n\n    public function __construct(public int $orderId) {}\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    (
        &[(
            JOB,
            CLASS,
            "#[\\Illuminate\\Queue\\Attributes\\Connection('deferred')]\nclass IssueInvoice implements ShouldQueue\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    (
        &[(
            JOB,
            CONSTRUCTOR,
            "    public function __construct(public int $orderId)\n    {\n        $this->onQueue('billing');\n    }\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    (
        &[(
            JOB,
            CONSTRUCTOR,
            "    public function __construct(public int $orderId)\n    {\n        $this->delay(60);\n    }\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    (
        &[(
            JOB,
            CONSTRUCTOR,
            "    public function __construct(public int $orderId)\n    {\n        $this->afterCommit = true;\n    }\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    (
        &[(
            JOB,
            CONSTRUCTOR,
            "    public $delay = 60;\n\n    public function __construct(public int $orderId) {}\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    (
        &[(
            JOB,
            CONSTRUCTOR,
            "    public $queue = PHP_OS;\n\n    public function __construct(public int $orderId) {}\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    (
        &[(
            CONTROLLER,
            "    public function queue(): JsonResponse\n    {\n",
            "    public function queue(): JsonResponse\n    {\n        \\Illuminate\\Support\\Facades\\Queue::route(IssueInvoice::class, 'billing', 'deferred');\n",
        )],
        "dispatch of `IssueInvoice`",
    ),
    (
        &[(
            CONTROLLER,
            "    public function queue(): JsonResponse\n    {\n",
            "    public function queue(): JsonResponse\n    {\n        \\Illuminate\\Support\\Facades\\Queue::forward('billing', 'later');\n",
        )],
        "dispatch of `IssueInvoice`",
    ),
    (
        &[(
            JOB,
            CLASS,
            "class IssueInvoice implements ShouldQueue, \\Illuminate\\Contracts\\Queue\\ShouldBeUnique\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    (
        &[(
            JOB,
            CLASS,
            "class IssueInvoice implements ShouldQueue, \\Illuminate\\Contracts\\Queue\\ShouldBeUniqueUntilProcessing\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    (
        &[(
            JOB,
            CLASS,
            "class IssueInvoice implements ShouldQueue, \\Illuminate\\Contracts\\Queue\\ShouldBeEncrypted\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
    // `NotifyWarehouse` is a `ShouldQueueAfterCommit`.
    (
        &[(
            JOB,
            CLASS,
            "class IssueInvoice extends NotifyWarehouse implements ShouldQueue\n",
        )],
        "dispatch of `IssueInvoice`, whose queue options aren't read",
    ),
];

/// The jobs' database connection where the generator doesn't read it: whether a job sent in a
/// transaction is part of it isn't known, so only that path answers 501. The app's own `env()` is
/// read, and has no gap.
pub fn check_inside(app: &Path, generate: &dyn Fn(PathBuf) -> Generated) {
    const FROM: &str = "'connection' => env('DB_QUEUE_CONNECTION'),";
    type Edits<'a> = &'a [(&'a str, &'a str, &'a str)];
    let cases: [(Edits, bool); 4] = [
        (&[], true),
        (&[(QUEUE, FROM, "'connection' => 'main',")], true),
        (
            &[(QUEUE, FROM, "'connection' => strtolower('Main'),")],
            false,
        ),
        // Redis isn't part of a transaction.
        (
            &[
                (QUEUE, FROM, "'connection' => strtolower('Main'),"),
                (QUEUE, DEFAULT, "'default' => 'redis',"),
            ],
            true,
        ),
    ];
    for (edits, read) in cases {
        let dir = tempfile::tempdir().unwrap();
        let got = generate(edited(app, dir.path(), edits));
        let handler = "handler:App\\Http\\Controllers\\OrderController@store";
        let handler = got.report.units.iter().find(|u| u.id == handler).unwrap();
        let inside = |g: &Gap| g.construct == "job pushed to a queue inside a transaction";
        assert_eq!(
            handler.gaps.iter().any(inside),
            !read,
            "{edits:?}: {:?}",
            handler.gaps
        );
        assert_eq!(
            handler.status == Status::Generated,
            read,
            "{edits:?}: {:?}",
            handler.gaps
        );
    }
}

/// A copy of the app at `app` in `dir`, with `edits` made.
pub fn edited(app: &Path, dir: &Path, edits: &[(&str, &str, &str)]) -> PathBuf {
    let to = dir.join("app");
    copy(app, &to);
    for (file, from, with) in edits {
        replace(&to.join(file), from, with);
    }
    to
}

/// The status of the route `BILL`, and the gaps of its handler, which the report has them on.
pub fn bill(got: &Generated) -> (Status, Vec<Gap>) {
    let handler = "handler:App\\Http\\Controllers\\OrderController@bill";
    let handler = got.report.units.iter().find(|u| u.id == handler).unwrap();
    (route_units(got)[BILL].status, handler.gaps.clone())
}

/// `generate` takes the app's path.
pub fn check(app: &Path, generate: &dyn Fn(PathBuf) -> Generated) {
    let mut wrong = Vec::new();
    for (edits, construct) in CASES {
        let dir = tempfile::tempdir().unwrap();
        let (status, gaps) = bill(&generate(edited(app, dir.path(), edits)));
        let gap = gaps.iter().find(|g| g.construct == *construct);
        let named = ["Rust", "rust", "Laravel Go", "laravel-go"];
        if status != Status::Partial
            || gap.is_none_or(|gap| named.iter().any(|name| gap.evidence.contains(name)))
        {
            wrong.push(format!("{edits:?}: {status:?} {gaps:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
