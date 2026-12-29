//! The PHP versions an app declares it runs on, and what PHP changed between minor versions.
//!
//! The generated code does one thing where PHP's behaviour changed between minor versions:
//! PDO's type for a PostgreSQL float column without a cast (text on 8.3, a float from 8.4) and
//! `mb_strtolower()`'s word-final sigma (from 8.3). Such a use is generated only when every
//! released PHP minor the app's declared range admits behaves the same there and the generated
//! code does what they do ([`Range::gap`]). The range is the root composer.json's `require.php`
//! ([`read`]), never the PHP the facts were taken with: the app runs on whatever version its
//! servers have.

use std::path::Path;

use serde_json::Value;

/// A PHP minor version: (major, minor).
pub type Minor = (u32, u32);

/// The day [`RELEASED_MINORS`] was last checked against php.net's releases.
pub const RELEASED_MINORS_CHECKED: &str = "2026-12-11";

/// Every PHP minor released by [`RELEASED_MINORS_CHECKED`], oldest first (php.net's releases:
/// 8.6.0 came out on 19 November 2026). A minor released since is missing until it is added
/// here, and a range that admits it can't name it: [`read`] catches facts taken with one.
pub const RELEASED_MINORS: &[Minor] = &[
    (5, 0),
    (5, 1),
    (5, 2),
    (5, 3),
    (5, 4),
    (5, 5),
    (5, 6),
    (7, 0),
    (7, 1),
    (7, 2),
    (7, 3),
    (7, 4),
    (8, 0),
    (8, 1),
    (8, 2),
    (8, 3),
    (8, 4),
    (8, 5),
    (8, 6),
];

/// How a site's behaviour on a PHP minor is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Measured on PHP itself: the exact versions.
    Measured(&'static str),
    /// PHP's own documentation of the change (UPGRADING or NEWS, by version).
    Documented(&'static str),
}

/// A behaviour PHP changed between minor versions, at the generator's uses of it.
#[derive(Debug)]
pub struct Site {
    /// What PHP does, as the subject of the evidence's sentence ("PHP fetches it").
    pub does: &'static str,
    /// Each released minor whose behaviour is known: (minor, behaviour, how it's known), in
    /// [`RELEASED_MINORS`] order. A minor without a row isn't measured.
    pub minors: &'static [(Minor, &'static str, Source)],
    /// The behaviour the generated code has: one of the rows'.
    pub generated: &'static str,
    /// What the generated code does, as the evidence says it.
    pub generated_does: &'static str,
}

/// A PostgreSQL `double precision` (float8) column without a cast, as PDO fetches it: text on
/// PHP 8.3, a float from 8.4 (measured: the exact patch versions below; PHP 8.4 UPGRADING,
/// PDO_PGSQL: "If the column is of FLOAT4OID/FLOAT8OID type, query returns it as a float
/// instead of a string"). The generated model holds a float.
pub const FLOAT8_FETCH: Site = Site {
    does: "PHP fetches it",
    minors: &[
        ((8, 3), "as text", Source::Measured("PHP 8.3.37")),
        ((8, 4), "as a float", Source::Measured("PHP 8.4.28")),
    ],
    generated: "as a float",
    generated_does: "the generated model holds a float",
};

/// A PostgreSQL `real` (float4) column without a cast, as PDO fetches it: [`FLOAT8_FETCH`]'s
/// change, as PHP documents it.
pub const FLOAT4_FETCH: Site = Site {
    does: "PHP fetches it",
    minors: &[
        (
            (8, 3),
            "as text",
            Source::Documented("PHP 8.4 UPGRADING, PDO_PGSQL"),
        ),
        (
            (8, 4),
            "as a float",
            Source::Documented("PHP 8.4 UPGRADING, PDO_PGSQL"),
        ),
    ],
    generated: "as a float",
    generated_does: "the generated model holds a float",
};

/// `mb_strtolower()` of a capital sigma preceded by a cased letter and not followed by one:
/// final sigma from PHP 8.3 (PHP 8.3 UPGRADING, mbstring: "mb_strtolower and mb_convert_case
/// implement conditional casing rules for the Greek letter sigma"; nothing in 8.4's, 8.5's or
/// 8.6's changes it), a plain sigma from 7.3, when mbstring's full case mapping began (PHP 7.3
/// UPGRADING), to 8.2. Both targets lower it to final sigma.
pub const FINAL_SIGMA: Site = Site {
    does: "PHP lowercases a word-final Σ",
    minors: &[
        (
            (7, 3),
            "to σ",
            Source::Documented("PHP 8.3 UPGRADING, mbstring"),
        ),
        (
            (7, 4),
            "to σ",
            Source::Documented("PHP 8.3 UPGRADING, mbstring"),
        ),
        (
            (8, 0),
            "to σ",
            Source::Documented("PHP 8.3 UPGRADING, mbstring"),
        ),
        (
            (8, 1),
            "to σ",
            Source::Documented("PHP 8.3 UPGRADING, mbstring"),
        ),
        (
            (8, 2),
            "to σ",
            Source::Documented("PHP 8.3 UPGRADING, mbstring"),
        ),
        (
            (8, 3),
            "to ς",
            Source::Documented("PHP 8.3 UPGRADING, mbstring"),
        ),
        (
            (8, 4),
            "to ς",
            Source::Documented("PHP 8.3 UPGRADING, mbstring"),
        ),
        (
            (8, 5),
            "to ς",
            Source::Documented("PHP 8.3 UPGRADING, mbstring"),
        ),
        (
            (8, 6),
            "to ς",
            Source::Documented("PHP 8.3 UPGRADING, mbstring"),
        ),
    ],
    generated: "to ς",
    generated_does: "the generated code lowercases it to ς",
};

const WITH_PRE_ROUNDING: &str = "after a first rounding to 15 digits";
const WITHOUT_PRE_ROUNDING: &str = "in one step";

/// `round()` and `number_format()` of a float: PHP 8.4 dropped the first rounding to 15 digits
/// ("pre-rounding"), and with it answers some values differently (`round(57.49999999999999)` is 58
/// on 8.3, 57 from 8.4). 8.4, 8.5 and 8.6 answered tests' round-answers.txt alike. The generated runtime has both rules ([`Range::rounding`]).
pub const ROUNDING: Site = Site {
    does: "PHP rounds a float",
    minors: &[
        ((8, 3), WITH_PRE_ROUNDING, Source::Measured("PHP 8.3.37")),
        ((8, 4), WITHOUT_PRE_ROUNDING, Source::Measured("PHP 8.4.28")),
        ((8, 5), WITHOUT_PRE_ROUNDING, Source::Measured("PHP 8.5.14")),
        ((8, 6), WITHOUT_PRE_ROUNDING, Source::Measured("PHP 8.6.1")),
    ],
    generated: WITHOUT_PRE_ROUNDING,
    generated_does: "the generated code has both rules",
};

/// How the app's PHP versions round ([`ROUNDING`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rounding {
    /// Every version the range admits rounds as 8.3.
    Php83,
    /// Every version the range admits rounds as 8.4.
    Php84,
    /// It admits both: the generated code answers where the two agree and stops the request with
    /// this reason where they don't.
    Both(String),
}

/// The PHP minors the runtime's `php_version` has the rules of (`src/php_version.rs`,
/// `php/versions.go`), measured on PHP 8.3.37, 8.4.28, 8.5.14 and 8.6.1.
pub const RUNTIME_MINORS: &[Minor] = &[(8, 3), (8, 4), (8, 5), (8, 6)];

/// The PHP versions the runtime answers for ([`Range::versions`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Versions {
    /// Some of [`RUNTIME_MINORS`], in its order; never empty.
    pub minors: Vec<Minor>,
    /// Why an answer they don't all give alike isn't given.
    pub why: String,
}

/// An app whose range nobody read.
impl Default for Versions {
    fn default() -> Self {
        Range::Missing("nothing read it".to_owned()).versions()
    }
}

/// The PHP versions an app declares it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Range {
    /// The root composer.json's `require.php`, and the released minors it admits.
    Declared { text: String, minors: Vec<Minor> },
    /// No range: why (no composer.json, not JSON, no `require.php`, not a string).
    Missing(String),
    /// A `require.php` this reader can't read: its text, and why.
    Unreadable { text: String, why: String },
    /// The facts were taken with a PHP minor newer than every one in [`RELEASED_MINORS`]: its
    /// version. The list is out of date, so what the range admits isn't known.
    Unlisted { php: String },
}

/// The app's declared PHP range: the root composer.json's `require.php`. `Modules/*`'s
/// composer.json, `require-dev`, `config.platform.php` (a resolution override) and the locked
/// packages' own constraints (which can only narrow it) are not read. With a warning when the
/// facts were taken with a PHP minor [`RELEASED_MINORS`] doesn't list.
pub fn read(app_dir: &Path, facts_php: Option<&str>) -> (Range, Option<String>) {
    // The one read of the PHP the facts were taken with (php-facts' `generator.php`): a minor
    // newer than every one in RELEASED_MINORS means the list is out of date, and then nothing
    // version-keyed is generated. It never selects a behaviour: the app runs on whatever PHP
    // its servers have, which the facts' PHP doesn't tell.
    if let Some(php) = facts_php
        && let Some(minor) = minor_of(php)
        && RELEASED_MINORS.last().is_some_and(|newest| minor > *newest)
    {
        let newest = RELEASED_MINORS.last().copied().unwrap_or_default();
        let warning = format!(
            "the facts were taken with PHP {php}, newer than every PHP minor the generator lists ({}.{}, last checked {RELEASED_MINORS_CHECKED}): every use of behaviour PHP changed between minor versions answers 501 until the list names it",
            newest.0, newest.1
        );
        return (
            Range::Unlisted {
                php: php.to_owned(),
            },
            Some(warning),
        );
    }
    (declared(app_dir), None)
}

fn declared(app_dir: &Path) -> Range {
    let Ok(text) = std::fs::read_to_string(app_dir.join("composer.json")) else {
        return Range::Missing("there is no composer.json".to_owned());
    };
    let Ok(json) = serde_json::from_str::<Value>(&text) else {
        return Range::Missing("composer.json isn't JSON".to_owned());
    };
    match &json["require"]["php"] {
        Value::Null => Range::Missing("composer.json has no `require.php`".to_owned()),
        Value::String(text) => match admitted(text) {
            Ok(minors) => Range::Declared {
                text: text.clone(),
                minors,
            },
            Err(why) => Range::Unreadable {
                text: text.clone(),
                why,
            },
        },
        _ => Range::Missing("composer.json's `require.php` isn't a string".to_owned()),
    }
}

/// `8.4.22` -> (8, 4).
fn minor_of(version: &str) -> Option<Minor> {
    let mut parts = version.trim().split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts
        .next()?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()?;
    Some((major, minor))
}

/// `--php`'s value: one of [`RUNTIME_MINORS`].
///
/// # Errors
///
/// Any other text.
pub fn from_option(value: &str) -> Result<Minor, String> {
    let found = RUNTIME_MINORS
        .iter()
        .find(|(major, minor)| value == format!("{major}.{minor}"));
    found.copied().ok_or_else(|| {
        format!(
            "--php takes the PHP version the app runs, {}, not `{value}`",
            list(RUNTIME_MINORS)
        )
    })
}

impl Range {
    /// The range of an app that runs `minor`, as the command was told.
    ///
    /// # Errors
    ///
    /// The app's own range doesn't admit it.
    pub fn settled(&self, minor: Minor) -> crate::Result<Range> {
        match self {
            Range::Declared { text, minors } if !minors.contains(&minor) => {
                Err(crate::Error::new(format!(
                    "--php={}.{}: the app's composer.json has `{text}` as `require.php`, which doesn't admit it",
                    minor.0, minor.1
                )))
            }
            _ => Ok(Range::Declared {
                text: format!("{}.{}, as `--php` says,", minor.0, minor.1),
                minors: vec![minor],
            }),
        }
    }

    /// The versions the runtime's `php_version` answers for: the ones the range admits. A range
    /// that isn't known, or one that admits a version nobody measured, stands for every measured
    /// one: then only what they all answer alike is answered.
    pub fn versions(&self) -> Versions {
        let known = |m: &Minor| RUNTIME_MINORS.contains(m);
        let differ = |minors: &[Minor]| format!("PHP {} don't all answer that alike", list(minors));
        let (minors, range) = match self {
            Range::Declared { text, minors } if !minors.is_empty() => {
                let measured = if minors.iter().all(known) {
                    minors.as_slice()
                } else {
                    RUNTIME_MINORS
                };
                (
                    measured,
                    format!(
                        "the app's PHP range `{text}` (composer.json require.php) admits PHP {}",
                        list(minors)
                    ),
                )
            }
            Range::Declared { text, .. } => (
                RUNTIME_MINORS,
                format!(
                    "the app's PHP range `{text}` (composer.json require.php) admits no PHP version released by {RELEASED_MINORS_CHECKED}"
                ),
            ),
            Range::Missing(why) => (
                RUNTIME_MINORS,
                format!("the app declares no PHP range: {why}"),
            ),
            Range::Unreadable { text, why } => (
                RUNTIME_MINORS,
                format!(
                    "the app's PHP range `{text}` (composer.json require.php) can't be read: {why}"
                ),
            ),
            Range::Unlisted { php } => (
                RUNTIME_MINORS,
                format!(
                    "the facts were taken with PHP {php}, newer than every PHP minor the generator lists (last checked {RELEASED_MINORS_CHECKED})"
                ),
            ),
        };
        Versions {
            minors: minors.to_vec(),
            why: format!("{}, and {range}", differ(minors)),
        }
    }

    /// Which rule of [`ROUNDING`] the app's PHP versions follow, or why that isn't known, as a
    /// gap's evidence.
    pub fn rounding(&self) -> Result<Rounding, String> {
        let unknown = || Err(self.gap(&ROUNDING).unwrap_or_default());
        let Range::Declared { text, minors } = self else {
            return unknown();
        };
        let mut rules: Vec<&str> = Vec::new();
        for m in minors {
            match ROUNDING.minors.iter().find(|(v, _, _)| v == m) {
                Some((_, rule, _)) => rules.push(rule),
                None => return unknown(),
            }
        }
        match (
            rules.contains(&WITH_PRE_ROUNDING),
            rules.contains(&WITHOUT_PRE_ROUNDING),
        ) {
            (true, false) => Ok(Rounding::Php83),
            (false, true) => Ok(Rounding::Php84),
            (true, true) => Ok(Rounding::Both(format!(
                "PHP 8.3 and PHP 8.4 round this number differently, and the app's PHP range `{text}` (composer.json require.php) admits both; `~8.3.0` or `^8.4` settles it, or {TOLD} and the version the app runs ({})",
                list(minors)
            ))),
            (false, false) => unknown(),
        }
    }

    /// `None` when every released minor the range admits has a row in `site`, all of them the
    /// generated code's behaviour; otherwise why not, as a gap's evidence.
    pub fn gap(&self, site: &Site) -> Option<String> {
        let range =
            |text: &str| format!("the app's PHP range `{text}` (composer.json require.php)");
        let (text, minors) = match self {
            Range::Missing(why) => {
                return Some(format!(
                    "the app declares no PHP range: {why}; {}",
                    known(site)
                ));
            }
            Range::Unreadable { text, why } => {
                return Some(format!(
                    "{} can't be read: {why}; {}",
                    range(text),
                    known(site)
                ));
            }
            Range::Unlisted { php } => {
                return Some(format!(
                    "the facts were taken with PHP {php}, newer than every PHP minor the generator lists (last checked {RELEASED_MINORS_CHECKED}), so what the app's PHP range admits isn't known; {}",
                    known(site)
                ));
            }
            Range::Declared { text, minors } => (text, minors),
        };
        if minors.is_empty() {
            return Some(format!(
                "{} admits no PHP version released by {RELEASED_MINORS_CHECKED}",
                range(text)
            ));
        }
        let mut groups: Vec<(&str, Vec<Minor>)> = Vec::new();
        let mut unmeasured: Vec<Minor> = Vec::new();
        for m in minors {
            match site.minors.iter().find(|(v, _, _)| v == m) {
                Some((_, does, _)) => match groups.iter_mut().find(|(d, _)| d == does) {
                    Some((_, ms)) => ms.push(*m),
                    None => groups.push((does, vec![*m])),
                },
                None => unmeasured.push(*m),
            }
        }
        if groups.len() > 1 {
            let mut out = format!(
                "{} {}; {} admits {}",
                site.does,
                behaviours(&groups),
                range(text),
                if groups.len() == 2 { "both" } else { "each" }
            );
            if !unmeasured.is_empty() {
                out.push_str(&format!(
                    ", and PHP {} too, where this isn't measured",
                    list(&unmeasured)
                ));
            }
            return Some(out);
        }
        if !unmeasured.is_empty() {
            return Some(format!(
                "{} admits PHP {}, where this isn't measured: {}",
                range(text),
                list(&unmeasured),
                known(site)
            ));
        }
        let (does, _) = groups[0];
        (does != site.generated).then(|| {
            format!(
                "{} {does} on every version {} admits; {}",
                site.does,
                range(text),
                site.generated_does
            )
        })
    }
}

/// What a reason says that naming the app's PHP version removes ([`Rounding::Both`]).
pub const TOLD: &str = "generate with `--php=`";

/// The reason in the runtime templates of an app whose range isn't known (`php_round.rs`,
/// `phprt/round.go`): [`Rounding::Both`]'s takes its place.
pub const ROUNDING_GAP: &str =
    "a value PHP 8.3 and PHP 8.4 round differently isn't translated: the app admits both";

/// Every behaviour `site` knows, on the minors it knows it on.
fn known(site: &Site) -> String {
    let mut groups: Vec<(&str, Vec<Minor>)> = Vec::new();
    for (m, does, _) in site.minors {
        match groups.iter_mut().find(|(d, _)| d == does) {
            Some((_, ms)) => ms.push(*m),
            None => groups.push((does, vec![*m])),
        }
    }
    format!("{} {}", site.does, behaviours(&groups))
}

/// "as text on 8.3, as a float on 8.4".
fn behaviours(groups: &[(&str, Vec<Minor>)]) -> String {
    groups
        .iter()
        .map(|(does, ms)| format!("{does} on {}", list(ms)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Minors in [`RELEASED_MINORS`] order: a run of three or more released ones in a row as
/// "8.3 to 8.6", the rest one by one.
fn list(minors: &[Minor]) -> String {
    let index = |m: &Minor| RELEASED_MINORS.iter().position(|r| r == m);
    let mut runs: Vec<Vec<Minor>> = Vec::new();
    for m in minors {
        match runs.last_mut() {
            Some(run)
                if index(m).is_some() && index(run.last().unwrap()).map(|i| i + 1) == index(m) =>
            {
                run.push(*m)
            }
            _ => runs.push(vec![*m]),
        }
    }
    let name = |m: &Minor| format!("{}.{}", m.0, m.1);
    runs.iter()
        .map(|run| {
            if run.len() >= 3 {
                format!("{} to {}", name(&run[0]), name(run.last().unwrap()))
            } else {
                run.iter().map(name).collect::<Vec<_>>().join(", ")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A version of up to four numeric parts, the missing ones zero.
type Version = [u64; 4];

/// One end of an interval: the version, and whether it is in.
type End = (Version, bool);

/// An interval of versions; `None` = unbounded on that side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Interval {
    low: Option<End>,
    high: Option<End>,
}

const ANY: Interval = Interval {
    low: None,
    high: None,
};

/// The released minors a Composer version constraint admits, or why it can't be read. A minor
/// is admitted when the constraint admits any version of it (`>8.3` and `<=8.4` include their
/// edge minor, `!=8.4.0` removes none): more minors can only mean more 501s. Composer's syntax:
/// `||` (or `|`) between alternatives; `,` or spaces between constraints all of which must
/// hold; `>=`, `>`, `<=`, `<`, `=`, `==`, `!=`, `<>` and a bare version (exact); `^` and `~`;
/// `*`, `x` and `X` wildcards; hyphen ranges (`8.2 - 8.4`); a `v` before a version. Anything
/// else (a stability flag or suffix, `^` or `~` on major 0, an alias) can't be read.
pub fn admitted(text: &str) -> Result<Vec<Minor>, String> {
    let alternatives = parse(text)?;
    Ok(RELEASED_MINORS
        .iter()
        .copied()
        .filter(|m| alternatives.iter().any(|i| admits(i, *m)))
        .collect())
}

fn parse(text: &str) -> Result<Vec<Interval>, String> {
    if text.trim().is_empty() {
        return Err("it is empty".to_owned());
    }
    let mut out = Vec::new();
    for alternative in text.replace("||", "|").split('|') {
        let alternative = alternative.trim();
        if alternative.is_empty() {
            return Err("an alternative of it is empty".to_owned());
        }
        out.push(conjunction(alternative)?);
    }
    Ok(out)
}

/// Constraints that must all hold (`,` or spaces between them), or a hyphen range.
fn conjunction(text: &str) -> Result<Interval, String> {
    let words: Vec<&str> = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() == 3 && words[1] == "-" && !text.contains(',') {
        return hyphen(words[0], words[2]);
    }
    // An operator followed by spaces stays with its version (`>= 8.3`).
    let mut constraints: Vec<String> = Vec::new();
    let mut pending: Option<&str> = None;
    for w in words {
        if let Some(op) = pending.take() {
            constraints.push(format!("{op}{w}"));
        } else if matches!(
            w,
            ">=" | ">" | "<=" | "<" | "=" | "==" | "!=" | "<>" | "^" | "~"
        ) {
            pending = Some(w);
        } else {
            constraints.push(w.to_owned());
        }
    }
    if let Some(op) = pending {
        return Err(format!("`{op}` has no version after it"));
    }
    let mut out = ANY;
    for c in constraints {
        out = intersect(out, single(&c)?);
    }
    Ok(out)
}

/// `8.2 - 8.4`: from the first version, to the second; a second version without its patch part
/// is a wildcard (`8.4` = `8.4.*`).
fn hyphen(from: &str, to: &str) -> Result<Interval, String> {
    let (low, _) = version(from)?;
    let (high, parts) = version(to)?;
    let high = if parts >= 3 {
        (high, true)
    } else {
        (bump(high, parts), false)
    };
    Ok(Interval {
        low: Some((low, true)),
        high: Some(high),
    })
}

/// One constraint.
fn single(c: &str) -> Result<Interval, String> {
    if c.contains('@') {
        return Err(format!("`{c}` has a stability flag"));
    }
    if c == "as" {
        return Err("an alias (`as`) isn't a PHP range".to_owned());
    }
    if let Some(v) = c.strip_prefix('^') {
        let (low, _) = version(v)?;
        if low[0] == 0 {
            return Err(format!("`{c}` is a caret range on major 0"));
        }
        return Ok(Interval {
            low: Some((low, true)),
            high: Some((bump(low, 1), false)),
        });
    }
    if let Some(v) = c.strip_prefix("~>").or_else(|| c.strip_prefix('~')) {
        let (low, parts) = version(v)?;
        if low[0] == 0 {
            return Err(format!("`{c}` is a tilde range on major 0"));
        }
        return Ok(Interval {
            low: Some((low, true)),
            high: Some((bump(low, parts.saturating_sub(1).max(1)), false)),
        });
    }
    for op in [">=", "<=", "<>", "!=", "==", ">", "<", "="] {
        if let Some(v) = c.strip_prefix(op) {
            let (v, _) = version(v)?;
            return Ok(match op {
                ">=" => Interval {
                    low: Some((v, true)),
                    high: None,
                },
                ">" => Interval {
                    low: Some((v, false)),
                    high: None,
                },
                "<=" => Interval {
                    low: None,
                    high: Some((v, true)),
                },
                "<" => Interval {
                    low: None,
                    high: Some((v, false)),
                },
                "<>" | "!=" => ANY,
                _ => Interval {
                    low: Some((v, true)),
                    high: Some((v, true)),
                },
            });
        }
    }
    if let Some(i) = wildcard(c)? {
        return Ok(i);
    }
    let (v, _) = version(c)?;
    Ok(Interval {
        low: Some((v, true)),
        high: Some((v, true)),
    })
}

/// `*`, `8.*`, `8.4.*`, `8.x.*`: `None` when `c` has no wildcard part.
fn wildcard(c: &str) -> Result<Option<Interval>, String> {
    let body = c.strip_prefix('v').unwrap_or(c);
    let parts: Vec<&str> = body.split('.').collect();
    let wild = |p: &str| matches!(p, "*" | "x" | "X");
    let Some(first) = parts.iter().position(|p| wild(p)) else {
        return Ok(None);
    };
    if parts.len() > 4 || !parts[first..].iter().all(|p| wild(p)) {
        return Err(format!("`{c}` isn't a version constraint"));
    }
    if first == 0 {
        return Ok(Some(ANY));
    }
    let (low, _) = version(&parts[..first].join("."))?;
    Ok(Some(Interval {
        low: Some((low, true)),
        high: Some((bump(low, first), false)),
    }))
}

/// A version of one to four numeric parts after an optional `v`, and how many parts it has.
fn version(text: &str) -> Result<(Version, usize), String> {
    let body = text.trim();
    let body = body.strip_prefix('v').unwrap_or(body);
    let parts: Vec<&str> = body.split('.').collect();
    if body.is_empty() || parts.len() > 4 {
        return Err(format!("`{text}` isn't a version"));
    }
    let mut out = [0u64; 4];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("`{text}` isn't a version"));
        }
        out[i] = p.parse().map_err(|_| format!("`{text}` isn't a version"))?;
    }
    Ok((out, parts.len()))
}

/// `v` with part `position` (1 = major) one higher and every part after it zero.
fn bump(v: Version, position: usize) -> Version {
    let mut out = [0u64; 4];
    out[..position].copy_from_slice(&v[..position]);
    out[position - 1] += 1;
    out
}

fn intersect(a: Interval, b: Interval) -> Interval {
    let low = match (a.low, b.low) {
        (Some(x), Some(y)) => Some(if x.0 > y.0 || (x.0 == y.0 && !x.1) {
            x
        } else {
            y
        }),
        (x, None) => x,
        (None, y) => y,
    };
    let high = match (a.high, b.high) {
        (Some(x), Some(y)) => Some(if x.0 < y.0 || (x.0 == y.0 && !x.1) {
            x
        } else {
            y
        }),
        (x, None) => x,
        (None, y) => y,
    };
    Interval { low, high }
}

/// Whether interval `i` holds any version of minor `m` (from `m.0` up to, not including, the
/// next minor's `.0`).
fn admits(i: &Interval, m: Minor) -> bool {
    let minor = Interval {
        low: Some(([u64::from(m.0), u64::from(m.1), 0, 0], true)),
        high: Some(([u64::from(m.0), u64::from(m.1) + 1, 0, 0], false)),
    };
    let both = intersect(*i, minor);
    match (both.low, both.high) {
        (Some(low), Some(high)) => low.0 < high.0 || (low.0 == high.0 && low.1 && high.1),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minors(text: &str) -> Vec<String> {
        admitted(text)
            .unwrap_or_else(|e| panic!("`{text}`: {e}"))
            .iter()
            .map(|m| format!("{}.{}", m.0, m.1))
            .collect()
    }

    #[test]
    fn a_range_settles_how_a_float_is_rounded_or_says_why_not() {
        let declared = |text: &str| Range::Declared {
            text: text.to_owned(),
            minors: admitted(text).unwrap(),
        };
        assert_eq!(declared("~8.3.0").rounding(), Ok(Rounding::Php83));
        assert_eq!(declared("^8.4").rounding(), Ok(Rounding::Php84));
        assert!(
            matches!(declared("^8.3").rounding(), Ok(Rounding::Both(why)) if why.contains("`^8.3`"))
        );
        // It names the versions the range admits, for `--php`.
        for (text, runs) in [("^8.3", "(8.3 to 8.6)"), ("~8.3.0 || ~8.4.0", "(8.3, 8.4)")] {
            assert!(
                matches!(declared(text).rounding(), Ok(Rounding::Both(why)) if why.contains("`--php=`") && why.contains(runs)),
                "{text}"
            );
        }
        for text in ["^8.2", "~8.2.0", ">=9"] {
            let why = declared(text).rounding().unwrap_err();
            assert!(why.contains(text), "{text}: {why}");
        }
        let missing = Range::Missing("there is no composer.json".to_owned());
        assert!(!missing.rounding().unwrap_err().is_empty());
    }

    #[test]
    fn the_runtime_has_the_versions_a_range_admits_or_every_measured_one() {
        let of = |text: &str| {
            Range::Declared {
                text: text.to_owned(),
                minors: admitted(text).unwrap(),
            }
            .versions()
        };
        assert_eq!(of("~8.3.0").minors, [(8, 3)]);
        assert_eq!(of("^8.4").minors, [(8, 4), (8, 5), (8, 6)]);
        for text in ["^8.3", "^8.2", "~8.2.0", ">=9"] {
            assert_eq!(of(text).minors, RUNTIME_MINORS, "{text}");
            assert!(of(text).why.contains(text), "{text}");
        }
        let missing = Range::Missing("there is no composer.json".to_owned()).versions();
        assert_eq!(missing.minors, RUNTIME_MINORS);
        assert!(missing.why.contains("there is no composer.json"));
    }

    #[test]
    fn composer_constraints_admit_the_released_minors_they_reach() {
        for (text, want) in [
            ("^8.3", "8.3 8.4 8.5 8.6"),
            ("^8.2", "8.2 8.3 8.4 8.5 8.6"),
            ("^8.4.1", "8.4 8.5 8.6"),
            ("^8", "8.0 8.1 8.2 8.3 8.4 8.5 8.6"),
            ("^7.4 || ^8.0", "7.4 8.0 8.1 8.2 8.3 8.4 8.5 8.6"),
            ("^7.4|^8.0", "7.4 8.0 8.1 8.2 8.3 8.4 8.5 8.6"),
            ("~8.2.0", "8.2"),
            ("~8.4.0", "8.4"),
            ("~8.3", "8.3 8.4 8.5 8.6"),
            ("~8", "8.0 8.1 8.2 8.3 8.4 8.5 8.6"),
            ("~>8.4.0", "8.4"),
            ("8.3.*", "8.3"),
            ("8.4.*", "8.4"),
            ("8.4.x", "8.4"),
            ("8.*", "8.0 8.1 8.2 8.3 8.4 8.5 8.6"),
            ("8.x.x", "8.0 8.1 8.2 8.3 8.4 8.5 8.6"),
            (
                "*",
                "5.0 5.1 5.2 5.3 5.4 5.5 5.6 7.0 7.1 7.2 7.3 7.4 8.0 8.1 8.2 8.3 8.4 8.5 8.6",
            ),
            (">=8.4.0 <8.5.0", "8.4"),
            (">=8.4,<8.5", "8.4"),
            (">= 8.3 < 8.5", "8.3 8.4"),
            (">=8.3", "8.3 8.4 8.5 8.6"),
            (">8.3", "8.3 8.4 8.5 8.6"),
            (">8.3.99", "8.3 8.4 8.5 8.6"),
            (
                "<=8.4",
                "5.0 5.1 5.2 5.3 5.4 5.5 5.6 7.0 7.1 7.2 7.3 7.4 8.0 8.1 8.2 8.3 8.4",
            ),
            (">=8.2 <8.4", "8.2 8.3"),
            (">=8.2 <=8.4", "8.2 8.3 8.4"),
            ("8.4", "8.4"),
            ("8.4.3", "8.4"),
            ("=8.4.3", "8.4"),
            ("==8.4.3", "8.4"),
            ("v8.4.3", "8.4"),
            (">=v8.4", "8.4 8.5 8.6"),
            (
                "!=8.4.0",
                "5.0 5.1 5.2 5.3 5.4 5.5 5.6 7.0 7.1 7.2 7.3 7.4 8.0 8.1 8.2 8.3 8.4 8.5 8.6",
            ),
            (">=8.3 !=8.4.1", "8.3 8.4 8.5 8.6"),
            ("8.2 - 8.4", "8.2 8.3 8.4"),
            ("8.2 - 8", "8.2 8.3 8.4 8.5 8.6"),
            ("8.2.1 - 8.4.0", "8.2 8.3 8.4"),
            ("~8.4.0 || ~8.3.0", "8.3 8.4"),
            (">=9.0", ""),
            (">=8.4 <8.4", ""),
        ] {
            assert_eq!(minors(text).join(" "), want, "`{text}`");
        }
    }

    #[test]
    fn what_composer_allows_beyond_this_reader_is_unreadable() {
        for text in [
            "",
            "8.3 or later",
            "^8.3@dev",
            "8.4.0-RC1",
            "8.4-dev",
            "^0.3",
            "~0.3",
            "8.3 ||",
            ">=",
            "8.a",
            "8.4.0.1.2",
            "8.*.4",
            "dev-main",
            "8.3 as 8.4",
        ] {
            assert!(admitted(text).is_err(), "`{text}`: {:?}", admitted(text));
        }
    }

    #[test]
    fn a_site_is_generated_only_where_every_admitted_minor_does_what_the_code_does() {
        let declared = |text: &str| Range::Declared {
            text: text.to_owned(),
            minors: admitted(text).unwrap(),
        };
        assert_eq!(declared("~8.4.0").gap(&FLOAT8_FETCH), None);
        assert_eq!(declared("^8.3").gap(&FINAL_SIGMA), None);
        let gap = |r: Range, s: &Site| r.gap(s).unwrap();
        assert_eq!(
            gap(declared("^8.3"), &FLOAT8_FETCH),
            "PHP fetches it as text on 8.3, as a float on 8.4; the app's PHP range `^8.3` (composer.json require.php) admits both, and PHP 8.5, 8.6 too, where this isn't measured"
        );
        assert_eq!(
            gap(declared("^8.4"), &FLOAT4_FETCH),
            "the app's PHP range `^8.4` (composer.json require.php) admits PHP 8.5, 8.6, where this isn't measured: PHP fetches it as text on 8.3, as a float on 8.4"
        );
        assert_eq!(
            gap(declared("8.3.*"), &FLOAT8_FETCH),
            "PHP fetches it as text on every version the app's PHP range `8.3.*` (composer.json require.php) admits; the generated model holds a float"
        );
        assert_eq!(
            gap(declared("^8.2"), &FINAL_SIGMA),
            "PHP lowercases a word-final Σ to σ on 8.2, to ς on 8.3 to 8.6; the app's PHP range `^8.2` (composer.json require.php) admits both"
        );
        assert_eq!(
            gap(declared(">=9.0"), &FINAL_SIGMA),
            format!(
                "the app's PHP range `>=9.0` (composer.json require.php) admits no PHP version released by {RELEASED_MINORS_CHECKED}"
            )
        );
        assert_eq!(
            gap(
                Range::Missing("composer.json has no `require.php`".to_owned()),
                &FINAL_SIGMA
            ),
            "the app declares no PHP range: composer.json has no `require.php`; PHP lowercases a word-final Σ to σ on 7.3 to 8.2, to ς on 8.3 to 8.6"
        );
    }

    #[test]
    fn facts_taken_with_an_unlisted_php_minor_key_nothing() {
        let dir = std::env::temp_dir();
        let (range, warning) = read(&dir, Some("8.7.0"));
        assert_eq!(
            range,
            Range::Unlisted {
                php: "8.7.0".to_owned()
            }
        );
        assert!(warning.unwrap().contains(
            "PHP 8.7.0, newer than every PHP minor the generator lists (8.6, last checked"
        ));
        assert!(range.gap(&FINAL_SIGMA).is_some());
        // A listed PHP selects nothing: the declared range does.
        let (range, warning) = read(Path::new("/nonexistent-app-dir"), Some("8.3.0"));
        assert_eq!(
            range,
            Range::Missing("there is no composer.json".to_owned())
        );
        assert_eq!(warning, None);
    }

    #[test]
    fn released_minors_are_in_order_and_every_site_row_is_one() {
        assert!(RELEASED_MINORS.windows(2).all(|w| w[0] < w[1]));
        for site in [&FLOAT8_FETCH, &FLOAT4_FETCH, &FINAL_SIGMA] {
            assert!(
                site.minors
                    .iter()
                    .all(|(m, _, _)| RELEASED_MINORS.contains(m))
            );
            assert!(site.minors.windows(2).all(|w| w[0].0 < w[1].0));
            assert!(
                site.minors
                    .iter()
                    .any(|(_, does, _)| *does == site.generated)
            );
        }
    }
}
