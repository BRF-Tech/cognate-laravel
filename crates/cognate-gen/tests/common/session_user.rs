//! The user of PHP's session on the generated `web` routes. Both targets' tests check it on diff-app,
//! asked for PHP's session.

use std::path::Path;

use cognate_gen::report::Status;
use cognate_gen::{Generated, Options};
use serde_json::{Value, json};

use crate::route_middleware::{copy, push, route_units};

const PAGE: &str = "notes/create";
const AUTHENTICATE_SESSION: &str = "Illuminate\\Session\\Middleware\\AuthenticateSession";
const VERIFIED: &str = "Illuminate\\Auth\\Middleware\\EnsureEmailIsVerified";
const BINDINGS: &str = "Illuminate\\Routing\\Middleware\\SubstituteBindings";

/// The page's route in php-facts.
fn page(laravel: &mut Value) -> &mut Value {
    let mut routes = laravel["routes"].as_array_mut().unwrap().iter_mut();
    routes.find(|r| r["uri"] == PAGE).unwrap()
}

/// What a target writes.
pub struct Target {
    pub generate: fn(&Options) -> Generated,
    /// The file with the `web` routes, and how the page's registration starts in it.
    pub routes: &'static str,
    pub page: &'static str,
    /// The page's `auth` and `verified` middleware there.
    pub auth: &'static str,
    pub verified: &'static str,
    /// What the app asks: the file, that it finds the user, and that it checks its password.
    pub app: &'static str,
    pub finds: &'static str,
    pub checks: &'static str,
}

impl Target {
    fn line<'a>(&self, g: &'a Generated) -> &'a str {
        let file = g.files.iter().find(|f| f.path == self.routes).unwrap();
        let (_, rest) = file.contents.split_once(self.page).unwrap();
        rest.split("//").next().unwrap()
    }

    fn has(&self, g: &Generated, text: &str) -> bool {
        let mut files = g.files.iter();
        files.any(|f| f.path == self.app && f.contents.contains(text))
    }

    pub fn check(&self, options: &dyn Fn() -> Options) {
        let dir = tempfile::tempdir().unwrap();
        let run = |php: bool, app: Option<&Path>, change: &dyn Fn(&mut Value)| {
            let mut opts = options();
            opts.php_session = php;
            if let Some(app) = app {
                opts.app_dir = app.to_owned();
            }
            let text = std::fs::read_to_string(&opts.php_facts).unwrap();
            let mut facts: Value = serde_json::from_str(&text).unwrap();
            change(&mut facts["laravel"]);
            opts.php_facts = dir.path().join("php-facts.json");
            std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
            (self.generate)(&opts)
        };
        // Laravel's priority list puts AuthenticateSession before the bindings.
        let before_bindings = |route: &mut Value| {
            let order = route["middleware_expanded"].as_array_mut().unwrap();
            let at = order.iter().position(|m| m == BINDINGS).unwrap();
            order.insert(at, AUTHENTICATE_SESSION.into());
        };
        let status = |g: &Generated, id: &str| route_units(g)[id].status;
        let read = format!("route:GET|HEAD {PAGE}");
        // The app doesn't need PHP: without being asked it keeps its own session and login.
        let own = run(false, None, &|_| {});
        assert_eq!(own.report.session, Some("own"));
        assert!(!self.has(&own, self.finds));

        // Asked for PHP's session: the page finds its user, and so does the write.
        let php = run(true, None, &|_| {});
        assert_eq!(php.report.session, Some("php"));
        assert_eq!(status(&php, &read), status(&own, &read));
        assert!(self.line(&php).contains(self.auth), "{}", self.line(&php));
        assert!(self.has(&php, self.finds) && !self.has(&php, self.checks));
        let write = "route:POST notes";
        assert_eq!(status(&php, write), status(&own, write));
        let gaps = &php.report.routes.route_gaps;
        assert!(
            gaps.iter()
                .all(|g| !g.gap.contains("which holds the login"))
        );

        // The `web` group's AuthenticateSession runs with the session's user.
        let group = |l: &mut Value| {
            push(
                &mut l["http_middleware"]["groups"]["web"],
                AUTHENTICATE_SESSION,
            );
            for route in l["routes"].as_array_mut().unwrap() {
                if route["middleware"][0] == "web" {
                    before_bindings(route);
                }
            }
        };
        let checked = run(true, None, &group);
        assert_eq!(status(&checked, &read), status(&own, &read));
        assert!(self.has(&checked, self.finds) && self.has(&checked, self.checks));

        // On one route, or left out of one, it stays PHP's; an own session doesn't check it.
        let single = run(true, None, &|l| {
            let route = page(l);
            push(&mut route["middleware"], AUTHENTICATE_SESSION);
            before_bindings(route);
        });
        assert!(!self.has(&single, self.checks));
        let left_out = run(true, None, &|l| {
            group(l);
            let route = page(l);
            route["excluded_middleware"] = json!([AUTHENTICATE_SESSION]);
            let order = route["middleware_expanded"].as_array_mut().unwrap();
            order.retain(|m| m != AUTHENTICATE_SESSION);
        });
        for (g, what) in [(single, "one route"), (left_out, "left out")] {
            let units = route_units(&g);
            let unit = units[read.as_str()];
            assert_eq!(unit.status, Status::Partial, "{what}");
            let named = unit
                .reasons
                .iter()
                .any(|r| r.contains("AuthenticateSession"));
            assert!(named, "{what}: {:?}", unit.reasons);
        }

        // `verified`: a user model that must verify its email needs the check, which only the
        // user of PHP's session has.
        let verified = |l: &mut Value| {
            let route = page(l);
            push(&mut route["middleware"], "verified");
            push(&mut route["middleware_expanded"], VERIFIED);
        };
        let plain = run(true, None, &verified);
        assert!(
            self.line(&plain).contains(self.verified),
            "{}",
            self.line(&plain)
        );
        let app = dir.path().join("app");
        copy(&options().app_dir, &app);
        let model = app.join("app/Models/User.php");
        let text = std::fs::read_to_string(&model).unwrap();
        let must = text.replace(
            "extends Authenticatable",
            "extends Authenticatable implements \\Illuminate\\Contracts\\Auth\\MustVerifyEmail",
        );
        assert_ne!(text, must);
        std::fs::write(&model, &must).unwrap();
        let g = run(true, Some(&app), &verified);
        assert!(self.line(&g).contains(self.verified), "{}", self.line(&g));
        let g = run(false, Some(&app), &verified);
        assert_eq!(status(&g, &read), Status::Partial);
        assert!(!self.line(&g).contains(self.verified));
        let own_check = must.trim_end().trim_end_matches('}').to_owned()
            + "\n    public function hasVerifiedEmail()\n    {\n        return true;\n    }\n}\n";
        std::fs::write(&model, own_check).unwrap();
        let g = run(true, Some(&app), &verified);
        assert_eq!(status(&g, &read), Status::Partial);
        assert!(!self.line(&g).contains(self.verified));
    }
}
