//! A job on the queue drivers `deferred`, `background` and `failover`
//! (`body::tx::unsent_driver`): the handler that sends it isn't translated, whoever names the
//! connection, and neither is one whose job, or `Queue::route()`, sets its queue options where the
//! generator doesn't read them. Both targets' tests check copies of tx-app.

use std::path::{Path, PathBuf};

use cognate_gen::Generated;
use cognate_gen::report::Status;

use crate::route_middleware::{copy, route_units};
use crate::throttled_routes::replace;

/// The route whose handler sends the job, as the handler's last step before the answer.
pub const BILL: &str = "route:POST api/orders/{order}/bill";

const CONTROLLER: &str = "app/Http/Controllers/OrderController.php";
const JOB: &str = "app/Jobs/IssueInvoice.php";
const QUEUE: &str = "config/queue.php";
const SENT: &str = "IssueInvoice::dispatch($order->id)->onQueue('billing');";
const DEFAULT: &str = "'default' => env('QUEUE_CONNECTION', 'database'),";
const CONSTRUCTOR: &str = "    public function __construct(public int $orderId) {}\n";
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

/// A copy of the app at `app` in `dir`, with `edits` made.
pub fn edited(app: &Path, dir: &Path, edits: &[(&str, &str, &str)]) -> PathBuf {
    let to = dir.join("app");
    copy(app, &to);
    for (file, from, with) in edits {
        replace(&to.join(file), from, with);
    }
    to
}

/// `generate` takes the app's path.
pub fn check(app: &Path, generate: &dyn Fn(PathBuf) -> Generated) {
    for (edits, construct) in CASES {
        let dir = tempfile::tempdir().unwrap();
        let got = generate(edited(app, dir.path(), edits));
        let unit = route_units(&got)[BILL];
        let what = format!("{edits:?}: {:?}", unit.gaps);
        assert_eq!(unit.status, Status::Partial, "{what}");
        let gap = unit.gaps.iter().find(|g| g.construct == *construct);
        let gap = gap.unwrap_or_else(|| panic!("{what}"));
        for name in ["Rust", "rust", "Laravel Go", "laravel-go"] {
            assert!(!gap.evidence.contains(name), "{what}");
        }
    }
}
