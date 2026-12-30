//! Served disks: Laravel's `storage/{path}` routes.
//!
//! For each local disk with `'serve' => true`, `FilesystemServiceProvider::serveFiles()`
//! registers `GET {uri}/{path}` (`storage.<disk>`, `ServeFile`) and `PUT {uri}/{path}`
//! (`storage.<disk>.upload`, `ReceiveFile`), with `where('path', '.*')`, where `{uri}` is the
//! path of the disk's `url` or `/storage`. `route:list` shows them as closures in that provider.
//! laravel-rust 0.1.4 serves a disk only from a mount, with its own signature scheme and headers,
//! so the target writes handlers that follow `ServeFile` and `ReceiveFile` instead
//! (`templates/laravel-rust/storage.rs`). The disk's root and visibility come from
//! `config/filesystems.php`, or from Laravel's own copy when the app doesn't configure the disk
//! (Laravel merges `filesystems.disks` by disk name).

use std::collections::BTreeMap;

use crate::facts::{Facts, PhpRoute};
use crate::ir::{RouteTarget, ServedDisk};
use crate::names;
use crate::php::{ArrayItem, Expr};
use crate::report::{Gap, GapClass, Kind, Status, Unit};
use crate::uri::{PhpUri, RustUri};

/// Where `route:list` says the served-disk routes come from.
pub const PROVIDER: &str =
    "vendor/laravel/framework/src/Illuminate/Filesystem/FilesystemServiceProvider.php";

#[derive(Debug, Default)]
pub struct Served {
    pub disks: Vec<ServedDisk>,
    /// Route label -> its handler.
    targets: BTreeMap<String, RouteTarget>,
    /// Handler units (one per route), and gaps for disks that can't be served.
    pub units: Vec<Unit>,
}

impl Served {
    /// The handler of a served-disk route, when the disk could be resolved.
    pub fn target(&self, label: &str) -> Option<RouteTarget> {
        self.targets.get(label).cloned()
    }

    /// A route's Laravel Rust URI. A served-disk route's `{path}` is `where('path', '.*')`
    /// (`serveFiles()` says so; php-facts doesn't always record it): the wildcard `{*path}`,
    /// with no check left, since `.*` accepts whatever the wildcard holds. The GET and PUT
    /// routes are then registered on the same pattern without a dispatcher.
    pub fn rust_uri(&self, r: &PhpRoute, php: &PhpUri) -> Result<RustUri, String> {
        if !self.targets.contains_key(&r.label()) {
            return php.to_rust(&r.wheres);
        }
        let mut wheres = r.wheres.clone();
        wheres.insert("path".to_owned(), ".*".to_owned());
        let mut uri = php.to_rust(&wheres)?;
        uri.checks.clear();
        Ok(uri)
    }
}

/// A served-disk route: `(disk, upload)`.
fn disk_route(r: &PhpRoute) -> Option<(String, bool)> {
    if r.action != "Closure" || !r.path.as_deref().is_some_and(|p| p.starts_with(PROVIDER)) {
        return None;
    }
    if !r.uri.ends_with("/{path}") && r.uri != "{path}" {
        return None;
    }
    let name = r.name.as_deref()?.strip_prefix("storage.")?;
    match name.strip_suffix(".upload") {
        Some(disk) if r.methods == ["PUT"] => Some((disk.to_owned(), true)),
        _ if r.methods.iter().any(|m| m == "GET") => Some((name.to_owned(), false)),
        _ => None,
    }
}

pub fn analyze(facts: &Facts) -> Served {
    let mut served = Served::default();
    let mut by_disk: BTreeMap<String, Vec<(&PhpRoute, bool)>> = BTreeMap::new();
    for r in &facts.routes {
        if let Some((disk, upload)) = disk_route(r) {
            by_disk.entry(disk).or_default().push((r, upload));
        }
    }
    let rules = Rules::read(facts);
    for (name, routes) in by_disk {
        let uri = format!(
            "/{}",
            routes[0]
                .0
                .uri
                .strip_suffix("{path}")
                .unwrap_or("")
                .trim_matches('/')
        );
        let uri = if uri == "/" { String::new() } else { uri };
        let source = routes[0].0.path.clone();
        let config = disk_config(facts, &name);
        let resolved = config.and_then(|(file, items)| {
            let root = root(get(&items, "root")).map_err(|why| (file.clone(), why))?;
            let public = match get(&items, "visibility") {
                None => false,
                Some(Expr::Str(v)) => v == "public",
                Some(_) => {
                    return Err((
                        file.clone(),
                        "the disk's `visibility` is computed at run time".to_owned(),
                    ));
                }
            };
            Ok((root, public, file))
        });
        let module = names::ident(&name);
        match resolved {
            Ok((root, public, file)) => {
                let mut labels = Vec::new();
                for (r, upload) in &routes {
                    let function = if *upload {
                        format!("receive_{module}")
                    } else {
                        format!("serve_{module}")
                    };
                    labels.push(r.label());
                    served.targets.insert(
                        r.label(),
                        RouteTarget::Handler {
                            module: "storage".to_owned(),
                            function: function.clone(),
                        },
                    );
                    let what = if *upload { "ReceiveFile" } else { "ServeFile" };
                    served.units.push(
                        Unit::new(
                            Kind::Handler,
                            format!("handler:{what} (storage.{name}{})", if *upload { ".upload" } else { "" }),
                            Status::Generated,
                        )
                        .file("src/http/handlers/storage.rs")
                        .source(r.path.clone())
                        .reason(format!(
                            "Laravel's local disk `{name}` (root `{root}`{}, from {file}) uses the signature, status, path and header rules of `Illuminate\\Filesystem\\{what}`. {}",
                            if public { ", visibility public" } else { "" },
                            rules.evidence
                        ))
                        .detail("disk", &name)
                        .detail("function", &function),
                    );
                }
                served.disks.push(ServedDisk {
                    name: name.clone(),
                    root,
                    mount: uri,
                    routes: labels,
                    public,
                    upload_from_input: rules.upload_from_input,
                    expires_fallback: rules.expires_fallback,
                    signature_must_be_text: rules.signature_must_be_text,
                    expires_must_be_text: rules.expires_must_be_text,
                    expires_once: rules.expires_once,
                });
            }
            Err((file, why)) => {
                for (r, _) in &routes {
                    let mut unit = Unit::new(
                        Kind::Handler,
                        format!("handler:storage.{name} ({})", r.label()),
                        Status::KeptInPhp,
                    )
                    .source(source.clone());
                    unit.gaps.push(Gap {
                        class: GapClass::NotYet,
                        construct: "served disk whose config isn't read".to_owned(),
                        location: Some(file.clone()),
                        evidence: format!("disk `{name}`: {why}"),
                        bridge: None,
                    });
                    served.units.push(unit);
                }
            }
        }
    }
    served
}

/// A local disk an app's code writes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalDisk {
    /// As [`ServedDisk::root`].
    pub root: String,
    /// `visibility`: whether files are public; `None` leaves them to the process.
    pub public: Option<bool>,
}

/// The disk `name`, if it is a local one whose settings are all known here.
pub fn local(facts: &Facts, name: &str) -> Result<LocalDisk, String> {
    let (_, items) = disk_config(facts, name).map_err(|(_, why)| why)?;
    let key = |i: &ArrayItem| i.key.as_ref().and_then(Expr::as_str).map(str::to_owned);
    for item in &items {
        match key(item).as_deref() {
            Some("driver") if item.value == Expr::Str("local".to_owned()) => {}
            Some("root" | "url" | "visibility" | "serve" | "throw" | "report") => {}
            Some(other) => return Err(format!("its `{other}` isn't read here")),
            None => return Err("a setting without a name".to_owned()),
        }
    }
    let public = match get(&items, "visibility") {
        None => None,
        Some(Expr::Str(v)) if v == "public" => Some(true),
        Some(Expr::Str(v)) if v == "private" => Some(false),
        Some(_) => return Err("its `visibility` isn't read here".to_owned()),
    };
    Ok(LocalDisk {
        root: root(get(&items, "root"))?,
        public,
    })
}

/// The disk's entry: the app's `config/filesystems.php`, else Laravel's own config file, else
/// Laravel 11-13's default `local` disk.
#[allow(clippy::type_complexity)]
fn disk_config(facts: &Facts, disk: &str) -> Result<(String, Vec<ArrayItem>), (String, String)> {
    for file in [
        "config/filesystems.php",
        "vendor/laravel/framework/config/filesystems.php",
    ] {
        let Some(parsed) = facts.parse(file) else {
            continue;
        };
        let Some(Expr::Array(top)) = parsed.returned() else {
            continue;
        };
        let Some(Expr::Array(disks)) = get(top, "disks") else {
            continue;
        };
        if let Some(Expr::Array(items)) = get(disks, disk) {
            return Ok((file.to_owned(), items.clone()));
        }
    }
    if disk == "local" {
        return Ok((
            "Laravel's default `local` disk".to_owned(),
            vec![ArrayItem {
                key: Some(Expr::Str("root".to_owned())),
                value: Expr::Call(
                    "storage_path".to_owned(),
                    vec![crate::php::Arg {
                        name: None,
                        value: Expr::Str("app/private".to_owned()),
                        spread: false,
                    }],
                ),
                spread: false,
            }],
        ));
    }
    Err((
        "config/filesystems.php".to_owned(),
        format!("the disk `{disk}` isn't in config/filesystems.php"),
    ))
}

fn get<'a>(items: &'a [ArrayItem], key: &str) -> Option<&'a Expr> {
    items
        .iter()
        .rev()
        .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == key))
        .map(|i| &i.value)
}

/// The root, relative to the app's base path (or absolute), from `storage_path()`,
/// `base_path()`, `public_path()` or an absolute literal.
fn root(value: Option<&Expr>) -> Result<String, String> {
    let join = |base: &str, arg: Option<&Expr>| -> Result<String, String> {
        match arg {
            None => Ok(base.to_owned()),
            Some(Expr::Str(s)) => {
                let s = s.trim_start_matches('/');
                Ok(if base.is_empty() {
                    s.to_owned()
                } else if s.is_empty() {
                    base.to_owned()
                } else {
                    format!("{base}/{s}")
                })
            }
            Some(_) => Err("the disk's root is computed at run time".to_owned()),
        }
    };
    match value {
        Some(Expr::Call(f, args)) if args.len() <= 1 => {
            let arg = Expr::positional(args, 0);
            match f.as_str() {
                "storage_path" => join("storage", arg),
                "base_path" => join("", arg).map(|p| if p.is_empty() { ".".to_owned() } else { p }),
                "public_path" => join("public", arg),
                _ => Err(format!("the disk's root comes from `{f}()`")),
            }
        }
        Some(Expr::Str(s)) if s.starts_with('/') => Ok(s.clone()),
        Some(Expr::Str(_)) => Err(
            "the disk's root is a relative path, which PHP resolves against its working directory"
                .to_owned(),
        ),
        None => Err("the disk has no `root`".to_owned()),
        Some(_) => Err("the disk's root is computed at run time".to_owned()),
    }
}

/// The rules that changed between Laravel 13 releases, read from the app's `vendor/`.
struct Rules {
    /// `$request->boolean('upload')` (the input: JSON or form body, then the query), before
    /// `filter_var($request->query('upload', false), FILTER_VALIDATE_BOOLEAN)` (the query only).
    upload_from_input: bool,
    /// `signatureHasNotExpired()` reads `expires` from the raw query string when the cleaned
    /// query has none.
    expires_fallback: bool,
    /// `hasCorrectSignature()` refuses a `signature` that isn't a string, instead of casting it.
    signature_must_be_text: bool,
    /// `signatureHasNotExpired()` refuses an `expires` that isn't a string.
    expires_must_be_text: bool,
    /// `signatureHasNotExpired()` takes one `expires` of digits alone.
    expires_once: bool,
    evidence: String,
}

impl Rules {
    /// The rules in `ServeFile.php` and `UrlGenerator.php`.
    fn of(serve: &str, url: &str) -> Self {
        let upload_from_input = serve.contains("$request->boolean('upload')");
        let expires_fallback = url.contains("HeaderUtils::parseQuery");
        let expires_once = url.contains("ctype_digit($expirations[0])");
        Self {
            upload_from_input,
            expires_fallback,
            signature_must_be_text: url.contains("! is_string($signature)"),
            expires_must_be_text: url.contains("! is_string($expires)"),
            expires_once,
            evidence: format!(
                "the app's vendor/laravel/framework reads `upload` from {} and {} `expires` in the raw query string",
                if upload_from_input {
                    "the input (`$request->boolean()`)"
                } else {
                    "the query string"
                },
                if expires_once {
                    "takes only one"
                } else if expires_fallback {
                    "falls back to"
                } else {
                    "doesn't fall back to"
                }
            ),
        }
    }

    fn read(facts: &Facts) -> Self {
        let read = |rel: &str| std::fs::read_to_string(facts.app_dir.join(rel)).ok();
        let serve = read("vendor/laravel/framework/src/Illuminate/Filesystem/ServeFile.php");
        let url = read("vendor/laravel/framework/src/Illuminate/Routing/UrlGenerator.php");
        match (serve, url) {
            (Some(serve), Some(url)) => Self::of(&serve, &url),
            _ => Self {
                upload_from_input: false,
                expires_fallback: true,
                signature_must_be_text: true,
                expires_must_be_text: true,
                expires_once: crate::laravel_rules::read(facts.laravel_version.as_deref()).0.expires_once,
                evidence: "no vendor/laravel/framework to read: Laravel 13.45's rules (`upload` from the query string, `expires` falling back to the raw query string)".to_owned(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Rules;

    #[test]
    fn expires_is_read_as_the_apps_laravel_reads_it() {
        // Laravel 13.49 and 13.50.
        for (url, once) in [
            (
                "HeaderUtils::parseQuery($parameter); if ($expires !== null && ! is_string($expires)) {",
                false,
            ),
            (
                "if (count($expirations) > 1 || ! is_string($expirations[0]) || ! ctype_digit($expirations[0])) {",
                true,
            ),
        ] {
            let rules = Rules::of("", url);
            assert_eq!((rules.expires_once, rules.expires_fallback), (once, !once));
            assert_eq!(rules.evidence.contains("takes only one"), once);
        }
    }

    #[test]
    fn an_array_in_a_signed_url_is_read_as_the_apps_laravel_reads_it() {
        // Laravel 13.6, 12.68 and 13.7.
        for (signature, expires) in [(false, false), (true, false), (true, true)] {
            let mut url = String::new();
            if signature {
                url.push_str("if (! is_string($signature)) { return false; }\n");
            }
            if expires {
                url.push_str("if ($expires !== null && ! is_string($expires)) { return false; }\n");
            }
            let rules = Rules::of("$request->boolean('upload')", &url);
            assert_eq!(
                (rules.signature_must_be_text, rules.expires_must_be_text),
                (signature, expires)
            );
        }
    }
}
