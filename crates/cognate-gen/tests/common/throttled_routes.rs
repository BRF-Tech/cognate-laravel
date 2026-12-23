//! A route that runs Laravel's rate limiter answers 501: neither target framework counts requests
//! as PHP does. Both targets' tests check each case as `route_middleware.rs` does.

use std::path::{Path, PathBuf};

use cognate_gen::Generated;
use cognate_gen::report::{Kind, Status};

use crate::route_middleware::{Case, ROUTE, Then, copy, push, route_units};

const CLASS: &str = "Illuminate\\Routing\\Middleware\\ThrottleRequests";
const REDIS: &str = "Illuminate\\Routing\\Middleware\\ThrottleRequestsWithRedis";

pub const CASES: &[Case] = &[
    Case {
        what: "a limit on one route",
        change: |_, route| {
            push(&mut route["middleware"], "throttle:60,1");
            push(&mut route["middleware_expanded"], &format!("{CLASS}:60,1"));
        },
        all: false,
        then: Then::Refused("throttle:60,1"),
    },
    Case {
        what: "a named limiter on one route",
        change: |_, route| {
            push(&mut route["middleware"], "throttle:uploads");
            push(
                &mut route["middleware_expanded"],
                &format!("{CLASS}:uploads"),
            );
        },
        all: false,
        then: Then::Refused("throttle:uploads"),
    },
    Case {
        what: "throttleWithRedis(), which gives the alias another class",
        change: |http, route| {
            http["aliases"]["throttle"] = REDIS.into();
            push(&mut route["middleware"], "throttle:60");
            push(&mut route["middleware_expanded"], &format!("{REDIS}:60"));
        },
        all: false,
        then: Then::Refused("Illuminate\\Routing\\Middleware\\ThrottleRequestsWithRedis:60"),
    },
    Case {
        what: "throttleApi()",
        change: |http, _| push(&mut http["groups"]["api"], "throttle:api"),
        all: true,
        then: Then::Refused("Illuminate\\Routing\\Middleware\\ThrottleRequests:api"),
    },
    Case {
        what: "a global limiter",
        change: |http, _| push(&mut http["global"], &format!("{CLASS}:120,1")),
        all: true,
        then: Then::Refused("Illuminate\\Routing\\Middleware\\ThrottleRequests:120,1"),
    },
    Case {
        what: "a limiter in a group the routes don't have",
        change: |http, _| push(&mut http["groups"]["web"], "throttle:pages"),
        all: true,
        then: Then::Applied(&[]),
    },
];

/// The report gives one reason on both targets, which names neither.
pub fn one_reason(case: &Case, got: &Generated) {
    let what = case.what;
    let reasons: Vec<&str> = got
        .report
        .units
        .iter()
        .filter(|u| u.kind == Kind::Middleware && u.id.to_lowercase().contains("throttle"))
        .flat_map(|u| u.gaps.iter().map(|g| g.evidence.as_str()))
        .collect();
    if let Then::Applied(_) = case.then {
        assert!(reasons.is_empty(), "{what}: {reasons:?}");
        return;
    }
    assert_eq!(reasons.len(), 1, "{what}: {reasons:?}");
    let reason = reasons[0];
    assert!(reason.contains("fixed window"), "{what}: {reason}");
    assert!(reason.contains("token bucket"), "{what}: {reason}");
    for name in ["Rust", "rust", "Laravel Go", "laravel-go"] {
        assert!(!reason.contains(name), "{what}: {reason}");
    }
}

/// The app with a handler that counts attempts itself, as a login form does.
pub fn write_attempts(app: &Path, dir: &Path) -> PathBuf {
    let to = dir.join("app");
    copy(app, &to);
    replace(
        &to.join("app/Http/Controllers/OrderController.php"),
        "        return response()->json(['connection' => config('queue.default')]);\n",
        "        if (\\Illuminate\\Support\\Facades\\RateLimiter::tooManyAttempts('queue', 5)) {\n            abort(429);\n        }\n\n        return response()->json(['connection' => config('queue.default')]);\n",
    );
    to
}

/// The handler isn't translated past the count, and its route isn't counted complete.
pub fn check_attempts(got: &Generated) {
    assert_eq!(route_units(got)[ROUTE].status, Status::Partial);
    let handler = got
        .report
        .units
        .iter()
        .find(|u| u.id.starts_with("handler:") && u.id.ends_with("OrderController@queue"))
        .unwrap();
    assert_ne!(handler.status, Status::Generated);
    let text = serde_json::to_string(handler).unwrap();
    assert!(text.contains("RateLimiter"), "{text}");
}

pub fn replace(file: &Path, from: &str, to: &str) {
    let text = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
    assert_eq!(text.matches(from).count(), 1, "{}", file.display());
    std::fs::write(file, text.replace(from, to)).unwrap();
}
