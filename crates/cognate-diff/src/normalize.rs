//! Normalizers: rewrite what legitimately differs between two runs of the same app, before
//! anything is compared.
//!
//! - timestamps: ISO-8601 / SQL datetimes become `YYYY-MM-DDTHH:MM:SSZ` (UTC, fractional
//!   seconds dropped), or `<timestamp>` in `mask` mode;
//! - CSRF tokens (`<meta name="csrf-token">`, `_token` inputs and keys, `XSRF-TOKEN`) and the
//!   session cookie become `<csrf>` / `<session>`;
//! - `Set-Cookie` attributes: three named rules ([`COOKIE_RULES`]), each counted per header it
//!   changes and printed in the run summary: `cookie-attr-case` (attribute names and SameSite's
//!   value without case), `cookie-attr-order` (attributes sorted) and `cookie-clock` (`Expires`
//!   dropped, a live `Max-Age` as `<lifetime>`). Nothing else in a cookie is rewritten;
//! - Laravel encrypted payloads (`eyJpdiI6...`, random IV every time) become `<encrypted>`;
//! - JSON key order: objects are compared as maps, never as text;
//! - morph aliases: a string equal to a morph-mapped class name becomes its alias;
//! - per-target literals: the target's app path, storage path and `127.0.0.1:<port>`;
//! - Laravel's health page (`/up`): the render time it prints ("Response rendered in 12ms.",
//!   `Illuminate/Foundation/resources/health-up.blade.php:38`, `microtime(true) - LARAVEL_START`)
//!   becomes `<ms>`, only in an HTML body that carries that page's own heading and sentence;
//! - user rules: `[[replace]]` regexes from the configuration file.
//!
//! Auto-increment id shifts are handled where rows are paired (`compare::id_map`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use regex::{Captures, Regex};
use serde_json::{Map, Value};

use crate::config::{Config, Timestamps};
use crate::time::{days_from_civil, format_utc};

pub const CSRF: &str = "<csrf>";
pub const SESSION: &str = "<session>";
pub const ENCRYPTED: &str = "<encrypted>";

const CSRF_KEYS: &[&str] = &["_token", "csrf_token", "csrfToken", "csrf", "xsrf_token"];

/// The named rules a `Set-Cookie` header goes through, in the order the summary prints them.
///
/// - `cookie-attr-case`: attribute names, and SameSite's value, compared without case. Browsers
///   match both that way (RFC 6265bis 5.6, 5.6.7). PHP writes `path=/; samesite=lax`, a
///   laravel-rust app `Path=/; SameSite=Lax`.
/// - `cookie-attr-order`: the attributes sorted. Their order carries no meaning for a browser,
///   and laravel-rust writes its own (its `EncryptCookies` parses every `Set-Cookie` and writes
///   it again through the `cookie` crate).
/// - `cookie-clock`: `Expires` dropped and a live `Max-Age` written `<lifetime>`. Both count from
///   the moment of the answer, which differs between two targets (and, with `clock =
///   "recorded"`, a live cookie's `Max-Age` comes out 0). A cookie being deleted keeps
///   `max-age=0`. The served checks with the real clock measure the expiry itself.
///
/// Everything else stays as written: the name, the (masked) value, the values of `Path`,
/// `Domain` and `Max-Age`, and the flags `Secure`, `HttpOnly` and `Partitioned`.
pub const COOKIE_RULES: [&str; 3] = ["cookie-attr-case", "cookie-attr-order", "cookie-clock"];

pub struct Normalizer {
    timestamps: Timestamps,
    /// Times keep the format they are written in (`with_time_forms`).
    time_forms: bool,
    /// FQCN => alias
    morph: BTreeMap<String, String>,
    session_cookie: Option<String>,
    /// The candidate's own session cookie name (`candidate_session_cookie`).
    candidate_session_cookie: Option<String>,
    /// Requests run at the recorded time (`clock = "recorded"`).
    recorded_clock: bool,
    timestamp: Regex,
    encrypted: Regex,
    html_csrf: Vec<Regex>,
    /// The health page's heading (`health-up.blade.php:32`), one of its two markers.
    health_heading: Regex,
    /// The health page's render time (`health-up.blade.php:38`).
    health_timing: Regex,
    tag_gap: Regex,
    spaces: Regex,
    replace: Vec<(Regex, String)>,
    /// `Set-Cookie` headers each of [`COOKIE_RULES`] changed, over every target.
    cookie_rules: [AtomicUsize; 3],
}

/// The other marker of Laravel's health page (`health-up.blade.php:35`).
const HEALTH_RECEIVED: &str = "HTTP request received.";

/// What the health page's render time becomes.
pub const HEALTH_TIMING: &str = "Response rendered in <ms>ms.";

/// What one target writes that another doesn't, and how to spell it the same.
#[derive(Debug, Clone, Default)]
pub struct Literals(pub Vec<(String, String)>);

impl Literals {
    pub fn apply(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for (from, to) in &self.0 {
            if !from.is_empty() && out.contains(from.as_str()) {
                out = out.replace(from.as_str(), to);
            }
        }
        out
    }
}

impl Normalizer {
    pub fn new(
        config: &Config,
        morph_map: &BTreeMap<String, String>,
        session_cookie: Option<String>,
    ) -> Self {
        Normalizer {
            timestamps: config.compare.timestamps,
            time_forms: false,
            morph: morph_map
                .iter()
                .map(|(alias, class)| (class.clone(), alias.clone()))
                .collect(),
            session_cookie,
            candidate_session_cookie: config.compare.candidate_session_cookie.clone(),
            recorded_clock: config.compare.clock == crate::config::Clock::Recorded,
            timestamp: Regex::new(
                r"(\d{4})-(\d{2})-(\d{2})[T ](\d{2}):(\d{2}):(\d{2})(?:[.,](\d{1,9}))?(Z|[+-]\d{2}:?\d{2}|\s?UTC)?",
            )
            .expect("timestamp regex"),
            encrypted: Regex::new(r"eyJpdiI6[A-Za-z0-9+/=%_-]+").expect("encrypted regex"),
            html_csrf: vec![
                Regex::new(r#"(<meta\s+name=["']csrf-token["']\s+content=["'])[^"']*"#).expect("csrf meta"),
                Regex::new(r#"(name=["']_token["'][^>]*?value=["'])[^"']*"#).expect("csrf input"),
                Regex::new(r#"(value=["'])[^"']*(["'][^>]*?name=["']_token["'])"#).expect("csrf input reversed"),
                Regex::new(r#"(["'](?:_token|csrf_?[tT]oken|csrf)["']\s*:\s*["'])[^"']*"#).expect("csrf json"),
            ],
            health_heading: Regex::new(r"<h2[^>]*>\s*Application (?:up|experiencing problems)\s*</h2>")
                .expect("health heading regex"),
            health_timing: Regex::new(r"Response rendered in \d+ms\.").expect("health timing regex"),
            tag_gap: Regex::new(r">\s*<").expect("tag regex"),
            spaces: Regex::new(r"\s+").expect("space regex"),
            replace: config
                .replace
                .iter()
                .filter_map(|r| Regex::new(&r.pattern).ok().map(|re| (re, r.with.clone())))
                .collect(),
            cookie_rules: Default::default(),
        }
    }

    /// The same rules, but a time keeps the format it is written in, with its fraction's digits
    /// as zeros: two times this makes different, and `Timestamps::Canonical` equal, are one moment
    /// (to the second) in two formats.
    pub fn with_time_forms(mut self) -> Self {
        self.time_forms = true;
        self
    }

    /// A string value: literals, user rewrites, encrypted payloads, timestamps, morph aliases.
    pub fn string(&self, text: &str, literals: &Literals) -> String {
        if let Some(alias) = self.morph.get(text) {
            return alias.clone();
        }
        let mut out = literals.apply(text);
        for (re, with) in &self.replace {
            out = re.replace_all(&out, with.as_str()).into_owned();
        }
        out = self.encrypted.replace_all(&out, ENCRYPTED).into_owned();
        out = self.timestamps(&out);
        out
    }

    pub fn timestamps(&self, text: &str) -> String {
        if self.timestamps == Timestamps::Off || !self.timestamp.is_match(text) {
            return text.to_owned();
        }
        self.timestamp
            .replace_all(text, |c: &Captures<'_>| match self.timestamps {
                Timestamps::Mask => "<timestamp>".to_owned(),
                _ if self.time_forms => form(c),
                _ => canonical(c).unwrap_or_else(|| c[0].to_owned()),
            })
            .into_owned()
    }

    /// A JSON value, recursively. Values under CSRF keys become `<csrf>`.
    pub fn value(&self, value: &Value, literals: &Literals) -> Value {
        match value {
            Value::String(s) => Value::String(self.string(s, literals)),
            Value::Array(a) => Value::Array(a.iter().map(|v| self.value(v, literals)).collect()),
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, v)| {
                        let v = if CSRF_KEYS.contains(&k.as_str()) && v.is_string() {
                            Value::String(CSRF.to_owned())
                        } else {
                            self.value(v, literals)
                        };
                        (k.clone(), v)
                    })
                    .collect::<Map<String, Value>>(),
            ),
            other => other.clone(),
        }
    }

    /// An HTML or text body as normalized lines: CSRF tokens masked, one tag per line,
    /// whitespace collapsed, empty lines dropped.
    pub fn text_lines(&self, text: &str, literals: &Literals, html: bool) -> Vec<String> {
        let mut out = text.to_owned();
        for re in &self.html_csrf {
            out = re
                .replace_all(&out, |c: &Captures<'_>| {
                    format!("{}{CSRF}{}", &c[1], c.get(2).map_or("", |m| m.as_str()))
                })
                .into_owned();
        }
        out = self.string(&out, literals);
        if html {
            out = self.health_page(&out);
            out = self.tag_gap.replace_all(&out, ">\n<").into_owned();
        }
        out.lines()
            .map(|l| self.spaces.replace_all(l.trim(), " ").into_owned())
            .filter(|l| !l.is_empty())
            .collect()
    }

    /// Laravel's health page (`/up`) prints how long it took to render
    /// (`Illuminate/Foundation/resources/health-up.blade.php:38`: `round((microtime(true) -
    /// LARAVEL_START) * 1000)`), which differs from run to run. The noise baseline can't be
    /// trusted with it: the route usually has one request, and primary and secondary often render
    /// in the same millisecond. So that sentence becomes [`HEALTH_TIMING`], only in an HTML body
    /// that also carries the page's own heading and its "HTTP request received." line; the same
    /// sentence anywhere else is compared as it is.
    fn health_page(&self, html: &str) -> String {
        if !html.contains(HEALTH_RECEIVED) || !self.health_heading.is_match(html) {
            return html.to_owned();
        }
        self.health_timing
            .replace_all(html, HEALTH_TIMING)
            .into_owned()
    }

    /// How many `Set-Cookie` headers each of [`COOKIE_RULES`] changed so far, over every target.
    pub fn cookie_rule_counts(&self) -> BTreeMap<&'static str, usize> {
        COOKIE_RULES
            .iter()
            .zip(&self.cookie_rules)
            .map(|(rule, n)| (*rule, n.load(Ordering::Relaxed)))
            .collect()
    }

    /// A `Set-Cookie` value as (name, normalized value and attributes). The value of the
    /// session and XSRF cookies, and any encrypted value, is masked; the attributes go through
    /// [`COOKIE_RULES`] and nothing else.
    pub fn set_cookie(&self, header: &str, literals: &Literals) -> (String, String) {
        let mut parts = header.split(';').map(str::trim);
        let first = parts.next().unwrap_or("");
        let (name, value) = first.split_once('=').unwrap_or((first, ""));
        // The candidate's own session cookie is the session cookie.
        let name = match (&self.candidate_session_cookie, &self.session_cookie) {
            (Some(c), Some(s)) if c == name => s.as_str(),
            _ => name,
        };
        let deleted = value.is_empty() || value == "deleted";
        let value = if Some(name) == self.session_cookie.as_deref() {
            SESSION.to_owned()
        } else if name.eq_ignore_ascii_case("XSRF-TOKEN") {
            CSRF.to_owned()
        } else {
            let decoded = percent_decode(value);
            self.string(&decoded, literals)
        };
        let (mut case, mut clock) = (false, false);
        let mut attrs: Vec<String> = Vec::new();
        for part in parts.filter(|a| !a.is_empty()) {
            let (key, val) = match part.split_once('=') {
                Some((k, v)) => (k.trim(), Some(v.trim())),
                None => (part, None),
            };
            // cookie-attr-case: the attribute's name.
            let name_lower = key.to_ascii_lowercase();
            case |= name_lower != key;
            match (name_lower.as_str(), val) {
                // cookie-clock: Expires is a date of the moment of the answer.
                ("expires", Some(_)) => clock = true,
                // cookie-clock: a live Max-Age counts down in real seconds; keep only whether
                // the cookie lives on or is being deleted. At the recorded time PHP computes a
                // live cookie's expiry from its frozen clock, so `Max-Age` (against the real
                // time) comes out 0: only a cookie being deleted (no value, or `deleted`) is a
                // deletion then.
                ("max-age", Some(n))
                    if n.parse::<i64>().is_ok_and(|n| n > 0)
                        || (self.recorded_clock && !deleted && n == "0") =>
                {
                    clock = true;
                    attrs.push("max-age=<lifetime>".to_owned());
                }
                // cookie-attr-case: SameSite's value.
                ("samesite", Some(v)) => {
                    let v_lower = v.to_ascii_lowercase();
                    case |= v_lower != v;
                    attrs.push(format!("samesite={v_lower}"));
                }
                (_, Some(v)) => attrs.push(format!("{name_lower}={v}")),
                (_, None) => attrs.push(name_lower),
            }
        }
        // cookie-attr-order.
        let written = attrs.clone();
        attrs.sort();
        for (n, changed) in self
            .cookie_rules
            .iter()
            .zip([case, attrs != written, clock])
        {
            if changed {
                n.fetch_add(1, Ordering::Relaxed);
            }
        }
        let mut out = value;
        for a in attrs {
            out.push_str("; ");
            out.push_str(&a);
        }
        (name.to_owned(), out)
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A timestamp as it is written, the digits of its fraction as zeros.
fn form(c: &Captures<'_>) -> String {
    let (whole, start) = (&c[0], c.get(0).map_or(0, |m| m.start()));
    match c.get(7) {
        Some(m) => format!(
            "{}{}{}",
            &whole[..m.start() - start],
            "0".repeat(m.len()),
            &whole[m.end() - start..]
        ),
        None => whole.to_owned(),
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ` in UTC; a timestamp without an offset is taken as UTC.
fn canonical(c: &Captures<'_>) -> Option<String> {
    let num = |i: usize| c.get(i).and_then(|m| m.as_str().parse::<i64>().ok());
    let (y, mo, d, h, mi, s) = (num(1)?, num(2)?, num(3)?, num(4)?, num(5)?, num(6)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    let offset = match c.get(8).map(|m| m.as_str().trim()) {
        None | Some("Z") | Some("UTC") => 0,
        Some(o) => {
            let sign = if o.starts_with('-') { -1 } else { 1 };
            let digits: String = o.chars().filter(char::is_ascii_digit).collect();
            let hours: i64 = digits.get(0..2)?.parse().ok()?;
            let minutes: i64 = digits.get(2..4).unwrap_or("00").parse().ok()?;
            sign * (hours * 3600 + minutes * 60)
        }
    };
    let days = days_from_civil(y, mo as u32, d as u32);
    Some(format_utc(days * 86_400 + h * 3600 + mi * 60 + s - offset))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn normalizer(toml: &str) -> Normalizer {
        let config = Config::parse(toml).unwrap();
        let mut morph = BTreeMap::new();
        morph.insert("post".to_owned(), "App\\Models\\Post".to_owned());
        Normalizer::new(&config, &morph, Some("app_session".to_owned()))
    }

    #[test]
    fn canonical_timestamps() {
        let n = normalizer("");
        assert_eq!(
            n.timestamps("2026-12-02T10:00:00.000000Z"),
            "2026-12-02T10:00:00Z"
        );
        assert_eq!(n.timestamps("2026-12-02 10:00:00"), "2026-12-02T10:00:00Z");
        assert_eq!(
            n.timestamps("at 2026-12-02T13:00:00.5+03:00!"),
            "at 2026-12-02T10:00:00Z!"
        );
        assert_eq!(
            n.timestamps("2026-12-31T23:30:00-01:00"),
            "2027-01-01T00:30:00Z"
        );
        assert_eq!(n.timestamps("2026-12-02"), "2026-12-02");
        assert_eq!(n.timestamps("2026-13-02 10:00:00"), "2026-13-02 10:00:00");
        let m = normalizer("[compare]\ntimestamps = \"mask\"\n");
        assert_eq!(m.timestamps("x 2026-12-02 10:00:00.123"), "x <timestamp>");
        let off = normalizer("[compare]\ntimestamps = \"off\"\n");
        assert_eq!(
            off.timestamps("2026-12-02 10:00:00.123"),
            "2026-12-02 10:00:00.123"
        );
    }

    #[test]
    fn a_times_format_shows_beside_its_moment() {
        let (moment, format) = (normalizer(""), normalizer("").with_time_forms());
        for (php, other, formats_differ) in [
            ("2026-12-02T10:00:00.000000Z", "2026-12-02T10:00:00Z", true),
            (
                "2026-12-02T10:00:00.000000Z",
                "2026-12-02T10:00:00.0Z",
                true,
            ),
            ("2026-12-02T10:00:00.000000Z", "2026-12-02 10:00:00", true),
            ("2026-12-02T10:00:00+00:00", "2026-12-02T10:00:00Z", true),
            (
                "2026-12-02T10:00:00+00:00",
                "2026-12-02T13:00:00+03:00",
                true,
            ),
            // Within one second only the fraction's length is the format.
            (
                "2026-12-02T10:00:00.123456Z",
                "2026-12-02T10:00:00.654321Z",
                false,
            ),
        ] {
            assert_eq!(moment.timestamps(php), moment.timestamps(other));
            assert_eq!(
                format.timestamps(php) != format.timestamps(other),
                formats_differ,
                "{php} {other}"
            );
        }
        assert_eq!(
            format.timestamps("at 2026-12-02T10:00:00.123Z!"),
            "at 2026-12-02T10:00:00.000Z!"
        );
    }

    #[test]
    fn json_csrf_morph_literals_and_rules() {
        let n = normalizer("[[replace]]\npattern = \"req_[0-9]+\"\nwith = \"<req>\"\n");
        let lit = Literals(vec![("/tmp/a/app".to_owned(), "<app>".to_owned())]);
        let v = n.value(
            &json!({"_token": "abc", "type": "App\\Models\\Post", "path": "/tmp/a/app/x.php", "id": "req_42", "n": 1, "e": "eyJpdiI6IkFCQyIsInZhbHVlIjoiIn0="}),
            &lit,
        );
        assert_eq!(
            v,
            json!({"_token": "<csrf>", "type": "post", "path": "<app>/x.php", "id": "<req>", "n": 1, "e": "<encrypted>"})
        );
    }

    #[test]
    fn the_health_pages_render_time_only() {
        let n = normalizer("");
        let l = Literals::default();
        let page = |ms: u32| {
            format!(
                "<h2 class=\"text-xl\">Application up</h2><p>\n HTTP request received.\n\n Response rendered in {ms}ms.\n</p>"
            )
        };
        let lines = n.text_lines(&page(7), &l, true);
        assert!(lines.contains(&HEALTH_TIMING.to_owned()), "{lines:?}");
        assert_eq!(lines, n.text_lines(&page(1234), &l, true));
        // Without the page's own markers, or outside HTML, the sentence stays.
        let elsewhere = "<h2>Application up</h2><p>Response rendered in 7ms.</p>";
        assert!(
            n.text_lines(elsewhere, &l, true)
                .contains(&"<p>Response rendered in 7ms.</p>".to_owned())
        );
        assert!(
            n.text_lines(&page(7), &l, false)
                .contains(&"Response rendered in 7ms.".to_owned())
        );
    }

    #[test]
    fn html_lines() {
        let n = normalizer("");
        let html = "<html><head><meta name=\"csrf-token\" content=\"tok1\">\n</head>\n<body>  <form><input type=\"hidden\" name=\"_token\" value=\"tok2\" autocomplete=\"off\"><p>Hi   there</p></form></body></html>";
        let lines = n.text_lines(html, &Literals::default(), true);
        assert!(lines.contains(&"<meta name=\"csrf-token\" content=\"<csrf>\">".to_owned()));
        assert!(
            lines.contains(
                &"<input type=\"hidden\" name=\"_token\" value=\"<csrf>\" autocomplete=\"off\">"
                    .to_owned()
            )
        );
        assert!(lines.contains(&"<p>Hi there</p>".to_owned()));
        assert!(!lines.iter().any(String::is_empty));
    }

    #[test]
    fn cookies() {
        let n = normalizer("");
        let lit = Literals::default();
        assert_eq!(
            n.set_cookie("app_session=eyJpdiI6abc; expires=Wed, 02 Dec 2026 12:00:00 GMT; Max-Age=7200; path=/; httponly; samesite=lax", &lit),
            ("app_session".to_owned(), "<session>; httponly; max-age=<lifetime>; path=/; samesite=lax".to_owned())
        );
        assert_eq!(
            n.set_cookie("XSRF-TOKEN=abc; path=/", &lit).1,
            "<csrf>; path=/"
        );
        assert_eq!(
            n.set_cookie(
                "remember=; expires=Thu, 01 Jan 1970 00:00:01 GMT; Max-Age=0; path=/",
                &lit
            )
            .1,
            "; max-age=0; path=/"
        );
        // At the recorded time a live cookie's Max-Age=0 is the frozen clock's, not a deletion.
        assert_eq!(
            n.set_cookie("theme=dark; Max-Age=0; path=/", &lit).1,
            "dark; max-age=<lifetime>; path=/"
        );
        assert_eq!(
            n.set_cookie("theme=dark%20mode; path=/", &lit).1,
            "dark mode; path=/"
        );
    }

    /// One cookie as two targets write it: equal after the rules, or not.
    fn same_in(toml: &str, a: &str, b: &str) -> bool {
        let n = normalizer(toml);
        let lit = Literals::default();
        n.set_cookie(a, &lit) == n.set_cookie(b, &lit)
    }

    fn same(a: &str, b: &str) -> bool {
        same_in("", a, b)
    }

    #[test]
    fn the_cookie_rules_equal_what_a_browser_reads_the_same() {
        // PHP (Symfony's Cookie::__toString) and laravel-rust (the cookie crate's order and case).
        let php = "XSRF-TOKEN=a%3D; expires=Sun, 06 Dec 2026 04:35:00 GMT; Max-Age=7200; path=/; secure; samesite=lax";
        let rust = "XSRF-TOKEN=b; SameSite=Lax; Secure; Path=/; Max-Age=7199; Expires=Sun, 06 Dec 2026 04:34:59 GMT";
        assert!(same(php, rust));
        assert!(same(
            "app_session=x; path=/; httponly; samesite=strict; partitioned",
            "app_session=y; HttpOnly; SameSite=Strict; Partitioned; Path=/"
        ));
    }

    #[test]
    fn the_cookie_rules_hide_nothing_else() {
        let base =
            "theme=dark; Max-Age=7200; path=/a; domain=example.com; secure; httponly; samesite=lax";
        assert!(same(base, base));
        for other in [
            // SameSite's value is compared, only without case.
            "theme=dark; Max-Age=7200; path=/a; domain=example.com; secure; httponly; samesite=strict",
            // Path's value keeps its case.
            "theme=dark; Max-Age=7200; path=/A; domain=example.com; secure; httponly; samesite=lax",
            // A missing Secure, a missing HttpOnly.
            "theme=dark; Max-Age=7200; path=/a; domain=example.com; httponly; samesite=lax",
            "theme=dark; Max-Age=7200; path=/a; domain=example.com; secure; samesite=lax",
            // A deletion is not a live cookie.
            "theme=; Max-Age=0; path=/a; domain=example.com; secure; httponly; samesite=lax",
            "theme=deleted; Max-Age=0; path=/a; domain=example.com; secure; httponly; samesite=lax",
            // Another Domain, another value under the same name.
            "theme=dark; Max-Age=7200; path=/a; domain=other.example.com; secure; httponly; samesite=lax",
            "theme=light; Max-Age=7200; path=/a; domain=example.com; secure; httponly; samesite=lax",
            // Partitioned, added.
            "theme=dark; Max-Age=7200; path=/a; domain=example.com; secure; httponly; samesite=lax; partitioned",
        ] {
            assert!(!same(base, other), "{other}");
        }
        // With the real clock, Max-Age 0 on a live cookie stays 0, not a lifetime (at the
        // recorded time it is the frozen clock's: `cookies` above).
        let real = "[compare]\nclock = \"real\"\n";
        assert!(same_in(real, base, &base.replace("7200", "7140")));
        assert!(!same_in(real, base, &base.replace("7200", "0")));
    }

    #[test]
    fn each_cookie_rule_counts_the_headers_it_changed() {
        let n = normalizer("");
        let lit = Literals::default();
        // Already lower case, sorted, no clock: no rule changes it.
        n.set_cookie("theme=dark; path=/; samesite=lax", &lit);
        // Only the case.
        n.set_cookie("theme=dark; Path=/; SameSite=lax", &lit);
        // Only SameSite's value, and the order.
        n.set_cookie("theme=dark; samesite=Lax; path=/", &lit);
        // Only the clock.
        n.set_cookie("theme=dark; max-age=60; path=/", &lit);
        let counts = n.cookie_rule_counts();
        assert_eq!(counts["cookie-attr-case"], 2);
        assert_eq!(counts["cookie-attr-order"], 1);
        assert_eq!(counts["cookie-clock"], 1);
        assert_eq!(counts.len(), COOKIE_RULES.len());
    }
}
