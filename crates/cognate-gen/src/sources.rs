//! Whether the app is still the one its php-facts were taken from.
//!
//! The facts say which middleware a route runs, which action it calls and which table a model has.
//! Nothing in the source is asked again for most of that, so facts older than the source would give
//! an app that answers a route without the login it has had since. `cognate-facts` writes the
//! SHA-256 of the files it read (`sources`, php/src/Audit/Facts/Sources.php) and the generators
//! stop when one of them has changed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::facts::read_facts;
use crate::{Error, Result};

/// Written by the generators, and copied into the app after its facts were taken
/// (`Sources::OWN`).
const OWN: &str = "config/cognate-bridge.php";

/// Where Laravel starts the app from (`Sources::STARTED`).
const STARTED: [&str; 3] = ["bootstrap", "config", "routes"];

/// How many files a message names.
const NAMED: usize = 5;

/// What a command says of facts that don't have `sources`.
pub const UNKNOWN: &str = "the php-facts are from a version that didn't write down which files it read, so a route, middleware or model changed since goes unnoticed: run php-facts again";

/// `sources` of the php-facts: the hashes of the app's files, by path.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// The directories of the app's own code.
    roots: Vec<String>,
    /// The files the facts say something of that nothing else checks.
    read: BTreeMap<String, String>,
    /// The app's other PHP files, which the generators read themselves.
    other: BTreeMap<String, String>,
}

/// The files that aren't as the facts saw them, each with what happened to it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changed {
    pub read: Vec<String>,
    pub other: Vec<String>,
}

impl Sources {
    /// `None`: the facts are from before they had `sources`.
    pub fn of(facts: &Value) -> Option<Self> {
        let sources = facts["sources"].as_object()?;
        let list = |name: &str| {
            let files = sources.get(name).and_then(Value::as_object);
            let files = files.into_iter().flatten();
            files
                .filter_map(|(path, hash)| Some((path.clone(), hash.as_str()?.to_owned())))
                .collect::<BTreeMap<_, _>>()
        };
        let roots = sources.get("roots").and_then(Value::as_array);
        let sources = Self {
            roots: roots
                .into_iter()
                .flatten()
                .filter_map(|r| Some(r.as_str()?.to_owned()))
                .collect(),
            read: list("read"),
            other: list("other"),
        };
        (!sources.read.is_empty()).then_some(sources)
    }

    /// Looks at the app in `app_dir`.
    pub fn changed(&self, app_dir: &Path) -> Changed {
        let look = |files: &BTreeMap<String, String>| -> Vec<String> {
            let mut out = Vec::new();
            for (path, hash) in files {
                match std::fs::read(app_dir.join(path)) {
                    Ok(bytes) if hash_of(&bytes) == *hash => {}
                    Ok(_) => out.push(format!("{path} changed")),
                    Err(_) => out.push(format!("{path} is gone")),
                }
            }
            out
        };
        let mut changed = Changed {
            read: look(&self.read),
            other: look(&self.other),
        };
        // A new file next to one the facts were taken from may be a listener Laravel finds, a
        // configuration or a routes file: what it does, only the booted app says.
        let beside = directories(&self.read);
        let mut found = BTreeSet::new();
        for directory in &beside {
            php_files(app_dir, directory, false, &mut found);
        }
        for root in STARTED
            .iter()
            .copied()
            .chain(self.roots.iter().map(String::as_str))
        {
            php_files(app_dir, root, true, &mut found);
        }
        for path in found {
            if self.read.contains_key(&path) || self.other.contains_key(&path) || path == OWN {
                continue;
            }
            let directory = path.rsplit_once('/').map_or("", |(d, _)| d);
            let list = if beside.contains(directory) || directory.split('/').any(is_found_by_name) {
                &mut changed.read
            } else {
                &mut changed.other
            };
            list.push(format!("{path} is new"));
        }
        changed
    }

    /// One hash for the files the facts say something of: facts taken twice from the same source
    /// have the same.
    pub fn digest(&self) -> String {
        let mut text = String::new();
        for (path, hash) in &self.read {
            text.push_str(&format!("{hash} {path}\n"));
        }
        hash_of(text.as_bytes())
    }
}

/// Refuses facts of another state of the app. The warning, if any, is about files the generators
/// read themselves.
///
/// # Errors
///
/// A file the facts were taken from has changed, is gone, or has a new one beside it.
pub fn check(facts: &Value, app_dir: &Path) -> Result<Option<String>> {
    let Some(sources) = Sources::of(facts) else {
        return Ok(None);
    };
    let changed = sources.changed(app_dir);
    if !changed.read.is_empty() {
        return Err(Error::new(format!(
            "the php-facts are older than the app: {}. What they say of its routes, middleware and models may not be so any more: run php-facts again, then this command",
            named(&changed.read)
        )));
    }
    Ok((!changed.other.is_empty()).then(|| {
        format!(
            "the app has changed since its php-facts were taken, in files the generator reads itself: {}",
            named(&changed.other)
        )
    }))
}

/// What a command says of a php-facts file without `sources`, which it can't check.
///
/// # Errors
///
/// The file can't be read.
pub fn unknown(php_facts: &Path) -> Result<Option<&'static str>> {
    let facts = read_facts(php_facts)?;
    Ok(Sources::of(&facts).is_none().then_some(UNKNOWN))
}

/// php-facts read by a command that doesn't read the app itself.
pub struct Stated {
    /// [`Sources::digest`], to compare with the generated apps' reports.
    pub digest: Option<String>,
    /// What to tell the person who runs the command.
    pub notes: Vec<String>,
}

/// [`check`] for a command without an app directory: against `app_dir` if given, else against the
/// directory the facts were taken from, when it is on this machine.
///
/// # Errors
///
/// [`check`]'s, and a file that can't be read.
pub fn stated(php_facts: &Path, app_dir: Option<&Path>) -> Result<Stated> {
    let facts = read_facts(php_facts)?;
    let Some(sources) = Sources::of(&facts) else {
        return Ok(Stated {
            digest: None,
            notes: vec![UNKNOWN.to_owned()],
        });
    };
    let app = app_dir.map(Path::to_path_buf).or_else(|| {
        let root = PathBuf::from(facts["app_root"].as_str()?);
        root.join("artisan").is_file().then_some(root)
    });
    let notes = match app {
        Some(app) => check(&facts, &app)?.into_iter().collect(),
        None => Vec::new(),
    };
    Ok(Stated {
        digest: Some(sources.digest()),
        notes,
    })
}

fn named(files: &[String]) -> String {
    let mut text = files[..files.len().min(NAMED)].join(", ");
    if files.len() > NAMED {
        text.push_str(&format!(" and {} more", files.len() - NAMED));
    }
    text
}

/// SHA-256 in hex, CRLF taken as LF: Git may check a file out with either.
fn hash_of(bytes: &[u8]) -> String {
    let mut text = Vec::with_capacity(bytes.len());
    for (i, b) in bytes.iter().enumerate() {
        if *b != b'\r' || bytes.get(i + 1) != Some(&b'\n') {
            text.push(*b);
        }
    }
    Sha256::digest(&text)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn directories(files: &BTreeMap<String, String>) -> BTreeSet<String> {
    files
        .keys()
        .filter_map(|path| Some(path.rsplit_once('/')?.0.to_owned()))
        .collect()
}

/// A directory whose files take part without another file naming them.
fn is_found_by_name(directory: &str) -> bool {
    ["bootstrap", "config", "routes", "providers", "listeners"]
        .iter()
        .any(|name| directory.eq_ignore_ascii_case(name))
}

/// The PHP files of a directory of the app, no templates: with `deep` those below it too, but for
/// the directories `Sources::files` leaves out.
fn php_files(app_dir: &Path, directory: &str, deep: bool, out: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(app_dir.join(directory)) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = if directory == "." {
            name.clone()
        } else {
            format!("{directory}/{name}")
        };
        let file = app_dir.join(&path);
        if file.is_dir() {
            if deep && !entry.file_type().is_ok_and(|t| t.is_symlink()) && !left_out(&path, &name) {
                php_files(app_dir, &path, true, out);
            }
        } else if name.ends_with(".php") && !name.ends_with(".blade.php") {
            out.insert(path);
        }
    }
}

fn left_out(path: &str, name: &str) -> bool {
    [
        "vendor",
        "storage",
        "node_modules",
        "database",
        "bootstrap/cache",
    ]
    .contains(&path)
        || ["tests", "test", "Tests", "Test"].contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn app() -> (tempfile::TempDir, Value) {
        let dir = tempfile::tempdir().unwrap();
        let mut read = serde_json::Map::new();
        let mut other = serde_json::Map::new();
        for (path, facts) in [
            ("composer.lock", true),
            ("routes/api.php", true),
            ("config/app.php", true),
            ("app/Models/Note.php", true),
            ("app/Services/Rates.php", false),
        ] {
            let text = format!("<?php\n\n// {path}\n");
            write(dir.path(), path, &text);
            let list = if facts { &mut read } else { &mut other };
            list.insert(path.to_owned(), json!(hash_of(text.as_bytes())));
        }
        (
            dir,
            json!({"sources": {"roots": ["app"], "read": read, "other": other}}),
        )
    }

    fn write(app: &Path, path: &str, text: &str) {
        let file = app.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    #[test]
    fn the_same_source_passes_wherever_and_however_it_is_checked_out() {
        let (dir, facts) = app();
        assert_eq!(check(&facts, dir.path()).unwrap(), None);
        for path in ["routes/api.php", "app/Services/Rates.php"] {
            let text = std::fs::read_to_string(dir.path().join(path)).unwrap();
            write(dir.path(), path, &text.replace('\n', "\r\n"));
        }
        // What the guide has written into the app after the facts, and what isn't PHP.
        write(dir.path(), OWN, "<?php return [];");
        write(dir.path(), "config/.env.php", "<?php");
        write(dir.path(), "routes/notes.txt", "x");
        write(dir.path(), "bootstrap/cache/services.php", "<?php");
        write(dir.path(), "app/Models/Tests/NoteTest.php", "<?php");
        assert_eq!(check(&facts, dir.path()).unwrap(), None);
        let elsewhere = tempfile::tempdir().unwrap();
        for path in [
            "composer.lock",
            "routes/api.php",
            "config/app.php",
            "app/Models/Note.php",
            "app/Services/Rates.php",
        ] {
            let text = std::fs::read_to_string(dir.path().join(path)).unwrap();
            write(elsewhere.path(), path, &text);
        }
        assert_eq!(check(&facts, elsewhere.path()).unwrap(), None);
    }

    #[test]
    fn a_change_of_what_the_facts_say_stops_and_is_named() {
        for (path, says) in [
            ("composer.lock", "composer.lock changed"),
            ("routes/api.php", "routes/api.php changed"),
            ("app/Models/Note.php", "app/Models/Note.php changed"),
            ("config/other.php", "config/other.php is new"),
            ("config/own/other.php", "config/own/other.php is new"),
            ("app/Listeners/Tell.php", "app/Listeners/Tell.php is new"),
        ] {
            let (dir, facts) = app();
            write(dir.path(), path, "<?php // new");
            let said = check(&facts, dir.path()).unwrap_err().to_string();
            assert!(
                said.contains(says) && said.contains("run php-facts again"),
                "{said}"
            );
        }
        let (dir, facts) = app();
        std::fs::remove_file(dir.path().join("app/Models/Note.php")).unwrap();
        for n in 0..7 {
            write(dir.path(), &format!("routes/r{n}.php"), "<?php");
        }
        let said = check(&facts, dir.path()).unwrap_err().to_string();
        assert!(said.contains("app/Models/Note.php is gone"), "{said}");
        assert!(said.contains(" and 3 more"), "{said}");
    }

    #[test]
    fn a_change_the_generator_reads_itself_is_a_warning_and_old_facts_pass() {
        let (dir, facts) = app();
        write(dir.path(), "app/Services/Rates.php", "<?php // new");
        write(dir.path(), "app/Services/New/More.php", "<?php // new");
        let said = check(&facts, dir.path()).unwrap().unwrap();
        assert!(
            said.contains("Rates.php changed") && said.contains("More.php is new"),
            "{said}"
        );
        assert_eq!(check(&json!({}), dir.path()).unwrap(), None);
        assert!(Sources::of(&json!({"sources": {"read": {}, "other": {}}})).is_none());
    }

    #[test]
    fn the_digest_is_of_the_source_alone() {
        let (_dir, mut facts) = app();
        let digest = |facts: &Value| Sources::of(facts).unwrap().digest();
        let one = digest(&facts);
        facts["generated_at"] = json!("later");
        assert_eq!(digest(&facts), one);
        facts["sources"]["read"]["routes/api.php"] = json!("0");
        assert_ne!(digest(&facts), one);
    }
}
