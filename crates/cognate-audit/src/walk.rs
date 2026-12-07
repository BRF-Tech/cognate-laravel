//! Finds the files to audit. Read-only, and deliberately narrow about what it opens.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Directory names skipped wherever they appear. Hidden directories (`.git`, `.idea`,
/// `.claude`, ...) are skipped too: agent worktrees there hold whole copies of the app.
const SKIP_DIRS: &[&str] = &["vendor", "node_modules", "storage"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Php,
    Blade,
}

#[derive(Debug, Clone)]
pub struct SourceFile {
    /// Relative to the app root, `/`-separated.
    pub rel: String,
    pub abs: PathBuf,
    pub kind: FileKind,
}

/// `.env`, `.env.production`, `.env.php`, ...: never opened, whatever the extension.
pub fn is_env_file(name: &str) -> bool {
    name.starts_with(".env")
}

/// Lists the `.php` and `.blade.php` files under `root`, sorted by relative path.
///
/// Symbolic links are not followed, so the walk stays inside the app.
pub fn collect(root: &Path) -> io::Result<Vec<SourceFile>> {
    let mut out = Vec::new();
    visit(root, "", &mut out)?;
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

fn visit(dir: &Path, rel: &str, out: &mut Vec<SourceFile>) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let child_rel = if rel.is_empty() {
            name.to_owned()
        } else {
            format!("{rel}/{name}")
        };
        if file_type.is_dir() {
            if name.starts_with('.') || SKIP_DIRS.contains(&name) || is_bootstrap_cache(&child_rel)
            {
                continue;
            }
            visit(&entry.path(), &child_rel, out)?;
        } else if file_type.is_file() {
            if is_env_file(name) {
                continue;
            }
            let kind = if name.ends_with(".blade.php") {
                FileKind::Blade
            } else if name.ends_with(".php") {
                FileKind::Php
            } else {
                continue;
            };
            out.push(SourceFile {
                rel: child_rel,
                abs: entry.path(),
                kind,
            });
        }
    }
    Ok(())
}

fn is_bootstrap_cache(rel: &str) -> bool {
    rel == "bootstrap/cache" || rel.ends_with("/bootstrap/cache")
}

/// Reads a manifest (`composer.json`, `composer.lock`) next to the app root, if it exists.
pub fn read_manifest(root: &Path, name: &str) -> io::Result<Option<String>> {
    debug_assert!(!is_env_file(name));
    match fs::read_to_string(root.join(name)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The `composer.json` files of nwidart modules (`Modules/<Name>/composer.json`), sorted.
pub fn module_manifests(root: &Path) -> io::Result<Vec<(String, String)>> {
    let modules = root.join("Modules");
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(&modules) else {
        return Ok(out);
    };
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if let Ok(text) = fs::read_to_string(entry.path().join("composer.json")) {
            out.push((name, text));
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_files_are_recognised() {
        for name in [".env", ".env.production", ".env.php", ".env.example"] {
            assert!(is_env_file(name), "{name}");
        }
        assert!(!is_env_file("env.php"));
        assert!(!is_env_file("config.php"));
    }

    #[test]
    fn walk_skips_env_vendor_storage_hidden_and_cache() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let write = |rel: &str| {
            let path = root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "<?php exec('x');\n").unwrap();
        };
        write("app/Keep.php");
        write("resources/views/home.blade.php");
        write(".env.php");
        write("config/.env.local.php");
        write("vendor/acme/Skip.php");
        write("Modules/Blog/vendor/Skip.php");
        write("node_modules/x/Skip.php");
        write("storage/framework/views/Skip.php");
        write("bootstrap/cache/services.php");
        write("bootstrap/app.php");
        write(".claude/worktrees/copy/app/Skip.php");
        write("README.md");

        let files: Vec<String> = collect(root).unwrap().into_iter().map(|f| f.rel).collect();
        assert_eq!(
            files,
            [
                "app/Keep.php",
                "bootstrap/app.php",
                "resources/views/home.blade.php"
            ]
        );
    }
}
