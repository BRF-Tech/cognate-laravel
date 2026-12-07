//! Targets: PHP servers the harness starts itself, and any other base URL.
//!
//! A PHP target runs the app's code directory with PHP's built-in server (what
//! `php artisan serve` runs), with its own storage directory, bootstrap caches and database,
//! so two targets can share one code copy. Its environment is built from scratch: the
//! `<env>`/`<server>` entries of the app's phpunit.xml (the same settings the tests ran
//! with), then the configuration's `[env]`, then `--env`, then what the harness controls.

use std::collections::BTreeMap;
use std::fs;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::Value;

use crate::normalize::Literals;
use crate::pg::PgConn;
use crate::{Error, Result, io_error};

/// The replay marker the recorder writes into an app copy.
pub const REPLAY_MARKER: &str = ".cognate-diff-replay";

/// Where a target keeps its database.
#[derive(Debug, Clone)]
pub enum TargetDb {
    /// Not reset and not compared.
    None,
    Sqlite(PathBuf),
    /// Experimental.
    Pg {
        conn: PgConn,
        database: String,
    },
}

pub struct Target {
    pub name: String,
    /// `php` or `url`.
    pub kind: &'static str,
    pub base_url: String,
    pub token: Option<String>,
    pub db: TargetDb,
    pub app: Option<PathBuf>,
    pub literals: Literals,
    pub log: Option<PathBuf>,
    server: Option<Server>,
}

impl Target {
    pub fn url(name: &str, base_url: &str, token: Option<String>, db: TargetDb) -> Self {
        Target {
            name: name.to_owned(),
            kind: "url",
            base_url: base_url.trim_end_matches('/').to_owned(),
            token,
            db,
            app: None,
            literals: Literals::default(),
            log: None,
            server: None,
        }
    }

    /// Whether the PHP server is still running (always true for a URL target).
    pub fn alive(&mut self) -> bool {
        match &mut self.server {
            Some(s) => matches!(s.child.try_wait(), Ok(None)),
            None => true,
        }
    }

    /// The last lines of the server log.
    pub fn log_tail(&self, lines: usize) -> String {
        let Some(log) = &self.log else {
            return String::new();
        };
        let text = fs::read_to_string(log).unwrap_or_default();
        let all: Vec<&str> = text.lines().collect();
        all[all.len().saturating_sub(lines)..].join("\n")
    }

    pub fn stop(&mut self) {
        self.server = None;
    }
}

/// A child PHP server, killed when dropped.
struct Server {
    child: Child,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The token in an app copy's replay marker.
pub fn read_token(app: &Path) -> Result<String> {
    let path = app.join(REPLAY_MARKER);
    let text = fs::read_to_string(&path).map_err(|e| {
        Error::Target(format!(
            "{} can't be read ({e}); only copies made by `cognate-diff record` or `cognate-diff copy` can be replayed",
            path.display()
        ))
    })?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| Error::Target(format!("{}: {e}", path.display())))?;
    value
        .get("token")
        .and_then(Value::as_str)
        .filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_owned)
        .ok_or_else(|| Error::Target(format!("{} holds no valid token", path.display())))
}

/// `<env>` and `<server>` entries of the app's phpunit.xml (or phpunit.xml.dist).
pub fn phpunit_env(app: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(text) = ["phpunit.xml", "phpunit.xml.dist"]
        .iter()
        .find_map(|n| fs::read_to_string(app.join(n)).ok())
    else {
        return out;
    };
    let comments = Regex::new(r"(?s)<!--.*?-->").expect("comment regex");
    let text = comments.replace_all(&text, "");
    let tag = Regex::new(r"<(?:env|server)\b([^>]*)/?>").expect("tag regex");
    let attr = Regex::new(r#"([A-Za-z_:-]+)\s*=\s*"([^"]*)""#).expect("attr regex");
    for t in tag.captures_iter(&text) {
        let attrs: BTreeMap<&str, String> = attr
            .captures_iter(&t[1])
            .map(|a| (a.get(1).map_or("", |m| m.as_str()), unescape_xml(&a[2])))
            .collect();
        if let (Some(name), Some(value)) = (attrs.get("name"), attrs.get("value")) {
            out.insert(name.clone(), value.clone());
        }
    }
    out
}

fn unescape_xml(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn free_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| Error::Target(format!("no free port on 127.0.0.1: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| Error::Target(e.to_string()))?
        .port();
    Ok(port)
}

/// Settings for starting one PHP target.
pub struct PhpTarget<'a> {
    pub name: &'a str,
    pub app: &'a Path,
    /// The target's own directory (storage, caches, database file, log).
    pub dir: &'a Path,
    pub php: &'a str,
    /// The environment without the harness-controlled keys.
    pub env: &'a BTreeMap<String, String>,
    pub db: TargetDb,
    /// The Laravel connection name the tests used (`DB_CONNECTION`).
    pub connection: &'a str,
}

/// Starts PHP's built-in server for an app copy and waits until it accepts connections.
pub fn start_php(t: PhpTarget<'_>) -> Result<Target> {
    let app = fs::canonicalize(t.app).map_err(|e| io_error("can't resolve", t.app, e))?;
    if !app.join("artisan").is_file() || !app.join("public").is_dir() {
        return Err(Error::Target(format!(
            "{} is not a Laravel app (no artisan or public/)",
            app.display()
        )));
    }
    let token = read_token(&app)?;
    let storage = t.dir.join("storage");
    for sub in [
        "app/public",
        "app/private",
        "framework/cache/data",
        "framework/sessions",
        "framework/views",
        "framework/testing",
        "logs",
    ] {
        let d = storage.join(sub);
        fs::create_dir_all(&d).map_err(|e| io_error("can't create", &d, e))?;
    }
    let cache = t.dir.join("cache");
    fs::create_dir_all(&cache).map_err(|e| io_error("can't create", &cache, e))?;

    let router = if app.join("server.php").is_file() {
        app.join("server.php")
    } else {
        app.join("vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php")
    };
    if !router.is_file() {
        return Err(Error::Target(format!(
            "{} not found; is vendor/ installed in the copy?",
            router.display()
        )));
    }

    let port = free_port()?;
    let mut cmd = Command::new(t.php);
    cmd.env_clear();
    for key in [
        "PATH",
        "HOME",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "SYSTEMROOT",
        "TEMP",
        "TMP",
    ] {
        if let Ok(v) = std::env::var(key) {
            cmd.env(key, v);
        }
    }
    let mut env = t.env.clone();
    for key in [
        "DB_URL",
        "DB_CONNECTION",
        "DB_DATABASE",
        "COGNATE_DIFF_RECORD",
        "COGNATE_LAZY_LOADING_LOG",
    ] {
        env.remove(key);
    }
    env.entry("APP_ENV".to_owned())
        .or_insert_with(|| "testing".to_owned());
    let s = |p: &Path| p.to_string_lossy().into_owned();
    env.insert("COGNATE_DIFF_REPLAY".into(), "1".into());
    env.insert("LARAVEL_STORAGE_PATH".into(), s(&storage));
    for (key, file) in [
        ("APP_SERVICES_CACHE", "services.php"),
        ("APP_PACKAGES_CACHE", "packages.php"),
        ("APP_CONFIG_CACHE", "config.php"),
        ("APP_ROUTES_CACHE", "routes.php"),
        ("APP_EVENTS_CACHE", "events.php"),
    ] {
        env.insert(key.into(), s(&cache.join(file)));
    }
    env.insert("DB_URL".into(), String::new());
    match &t.db {
        TargetDb::Sqlite(path) => {
            env.insert("DB_CONNECTION".into(), t.connection.to_owned());
            env.insert("DB_DATABASE".into(), s(path));
        }
        TargetDb::Pg { database, .. } => {
            env.insert("DB_CONNECTION".into(), t.connection.to_owned());
            env.insert("DB_DATABASE".into(), database.clone());
        }
        TargetDb::None => {}
    }
    cmd.envs(&env);

    let log = t.dir.join("server.log");
    let out = fs::File::create(&log).map_err(|e| io_error("can't create", &log, e))?;
    let err = out
        .try_clone()
        .map_err(|e| io_error("can't open", &log, e))?;
    cmd.current_dir(app.join("public"))
        .arg("-S")
        .arg(format!("127.0.0.1:{port}"))
        .arg(&router)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    let child = cmd
        .spawn()
        .map_err(|e| Error::Target(format!("can't start {}: {e}", t.php)))?;

    let base_url = format!("http://127.0.0.1:{port}");
    let mut literals = vec![
        (s(&app), "<app>".to_owned()),
        (s(&storage), "<storage>".to_owned()),
        (format!("127.0.0.1:{port}"), "<host>".to_owned()),
    ];
    if let Some(real) = fs::canonicalize(&storage).ok().map(|p| s(&p))
        && real != s(&storage)
    {
        literals.push((real, "<storage>".to_owned()));
    }
    let mut target = Target {
        name: t.name.to_owned(),
        kind: "php",
        base_url,
        token: Some(token),
        db: t.db,
        app: Some(app),
        literals: Literals(literals),
        log: Some(log),
        server: Some(Server { child }),
    };
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let started = Instant::now();
    loop {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
            return Ok(target);
        }
        if !target.alive() {
            return Err(Error::Target(format!(
                "the {} PHP server exited:\n{}",
                t.name,
                target.log_tail(20)
            )));
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err(Error::Target(format!(
                "the {} PHP server didn't accept connections in 30 s",
                t.name
            )));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_phpunit_env() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("phpunit.xml"),
            r#"<phpunit><php>
                <env name="APP_ENV" value="testing"/>
                <!-- <env name="DB_CONNECTION" value="sqlite"/> -->
                <server name="MAIL_MAILER" value="array" force="true" />
                <env value="a&amp;b" name="X"/>
            </php></phpunit>"#,
        )
        .unwrap();
        let env = phpunit_env(dir.path());
        assert_eq!(env["APP_ENV"], "testing");
        assert_eq!(env["MAIL_MAILER"], "array");
        assert_eq!(env["X"], "a&b");
        assert!(!env.contains_key("DB_CONNECTION"));
    }

    #[test]
    fn refuses_copies_without_marker() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_token(dir.path()).is_err());
        fs::write(dir.path().join(REPLAY_MARKER), r#"{"token": "short"}"#).unwrap();
        assert!(read_token(dir.path()).is_err());
        fs::write(
            dir.path().join(REPLAY_MARKER),
            format!(r#"{{"token": "{}"}}"#, "a".repeat(64)),
        )
        .unwrap();
        assert_eq!(read_token(dir.path()).unwrap().len(), 64);
    }
}
