//! Cognate for Laravel auditor: reads a Laravel PHP app and reports what a move to Laravel Rust
//! involves. Used by `cargo cognate audit`; see `docs/audit.md` for the report and its rules.
//!
//! The audit only reads the app. It opens `.php` and `.blade.php` files, `composer.json` and
//! `composer.lock` (plus `Modules/*/composer.json`), skips `vendor/`, `node_modules/`,
//! `storage/`, `bootstrap/cache/` and hidden directories, never opens `.env*` files, and
//! doesn't follow symbolic links.

pub mod crates_io;
mod estimate;
pub mod html;
mod inventory;
mod packages;
pub mod php_facts;
pub mod report;
mod scan;
mod seed;
mod time;
mod walk;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::thread;

use crate::estimate::Triggers;
use crate::inventory::Classes;
use crate::report::*;
use crate::scan::{Authorize, Cat, FileFacts};
use crate::walk::{FileKind, SourceFile};

pub use crate::time::rfc3339;

#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self(message)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The Laravel app to audit (its root, where `composer.json` is).
    pub app_dir: PathBuf,
    /// A `cognate.php-facts/1` file to merge into the report.
    pub php_facts: Option<PathBuf>,
    /// Use only the seed table and the crates.io cache.
    pub offline: bool,
    /// The crates.io cache directory; `None` uses the default (`~/.cache/cognate-audit/crates-io`).
    pub crates_cache: Option<PathBuf>,
    /// The audit time as Unix seconds; `None` uses the clock. Tests pin it.
    pub now: Option<u64>,
}

/// Audits the app, looking packages up on crates.io (or in the cache) as needed.
pub fn audit(options: &Options) -> Result<Report> {
    let now = options.now.unwrap_or_else(time::now_unix);
    let cache = options
        .crates_cache
        .clone()
        .or_else(crates_io::default_cache_dir);
    let mut source = crates_io::CratesIo::new(cache, options.offline, now);
    audit_with(options, &mut source)
}

/// Audits the app with a given crates.io source.
pub fn audit_with(options: &Options, source: &mut dyn crates_io::Source) -> Result<Report> {
    let now = options.now.unwrap_or_else(time::now_unix);
    let root = &options.app_dir;
    if !root.is_dir() {
        return Err(Error(format!("{} is not a directory", root.display())));
    }
    let name = fs::canonicalize(root)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| root.display().to_string());
    let mut warnings = Vec::new();

    let files =
        walk::collect(root).map_err(|e| Error(format!("can't list {}: {e}", root.display())))?;
    let scanned = scan_all(files)?;

    let all_classes = scanned
        .iter()
        .filter_map(|s| s.facts.as_ref())
        .flat_map(|f| f.classes.iter());
    let classes = Classes::new(all_classes);

    // Relations the app declares, for the lazy-loading estimate.
    let mut relation_names: HashSet<&str> = HashSet::new();
    let mut eager_by_default: HashSet<&str> = HashSet::new();
    for facts in scanned.iter().filter_map(|s| s.facts.as_ref()) {
        for class in &facts.classes {
            relation_names.extend(class.relations.iter().map(|(name, _)| name.as_str()));
            eager_by_default.extend(class.with.iter().map(String::as_str));
        }
    }

    let mut units = Vec::new();
    let mut findings: BTreeMap<Cat, Vec<Location>> = BTreeMap::new();
    let mut lazy = Vec::new();
    let mut facades = InformationalBuilder::default();
    let mut container = InformationalBuilder::default();
    let mut form_requests = Vec::new();
    let mut parse_errors = Vec::new();
    let mut totals = Totals::default();

    for item in &scanned {
        let classified = inventory::classify(
            &item.file.rel,
            item.file.kind,
            item.facts.as_ref(),
            &classes,
        );
        let mut triggers = Triggers::default();
        // Tests are inventoried but not counted in constructs: they move with their own rules.
        let is_test = classified.layer == "test";
        if let Some(facts) = item.facts.as_ref().filter(|_| !is_test) {
            for finding in &facts.findings {
                findings.entry(finding.cat).or_default().push(Location {
                    file: item.file.rel.clone(),
                    line: finding.line,
                    kind: finding.kind.clone(),
                });
                match finding.cat {
                    Cat::RawSql => triggers.raw_sql += 1,
                    Cat::Process => triggers.process += 1,
                    Cat::Dynamic => triggers.dynamic += 1,
                    Cat::MagicMethod => triggers.magic_methods += 1,
                    Cat::InlineValidation => triggers.inline_validation += 1,
                    Cat::GlobalScope | Cat::SoftDeletes | Cat::Morph => {}
                }
            }
            for read in &facts.property_reads {
                if read.eager_in_scope {
                    continue;
                }
                let is_relation = match read.on_this_class {
                    Some(class) => facts.classes[class]
                        .relations
                        .iter()
                        .any(|(name, _)| *name == read.name),
                    None => {
                        relation_names.contains(read.name.as_str())
                            && !eager_by_default.contains(read.name.as_str())
                    }
                };
                if is_relation {
                    triggers.lazy_loading += 1;
                    lazy.push(LazyLocation {
                        file: item.file.rel.clone(),
                        line: read.line,
                        relation: read.name.clone(),
                        in_loop: read.in_loop,
                    });
                }
            }
            facades.add(&item.file.rel, &facts.facades);
            container.add(&item.file.rel, &facts.container);
            for class in &facts.classes {
                if classes
                    .ancestors(class)
                    .iter()
                    .any(|a| a == "Illuminate\\Foundation\\Http\\FormRequest")
                {
                    form_requests.push(FormRequestEntry {
                        class: class.fqn.clone(),
                        file: item.file.rel.clone(),
                        line: class.line,
                        authorize: match class.authorize {
                            Some(Authorize::ReturnsTrue) => "returns-true",
                            Some(Authorize::Logic) => "logic",
                            None => "missing",
                        }
                        .to_owned(),
                    });
                }
            }
        }
        if let Some(facts) = &item.facts
            && facts.parse_errors > 0
        {
            totals.files_with_parse_errors += 1;
            parse_errors.push(ParseErrorEntry {
                file: item.file.rel.clone(),
                errors: facts.parse_errors,
                first: facts.first_parse_error.clone().unwrap_or_default(),
            });
        }

        totals.files += 1;
        totals.lines += item.lines;
        match item.file.kind {
            FileKind::Php => totals.php_files += 1,
            FileKind::Blade => totals.blade_files += 1,
        }
        if is_test {
            totals.test_files += 1;
            totals.test_lines += item.lines;
        }
        let (bucket, reasons) = match estimate::bucket(classified.layer, triggers) {
            Some((bucket, reasons)) => (Some(bucket.to_owned()), reasons),
            None => (None, Vec::new()),
        };
        units.push(Unit {
            file: item.file.rel.clone(),
            layer: classified.layer.to_owned(),
            module: classified.module,
            class: classified.class,
            lines: item.lines,
            bucket,
            reasons,
        });
    }

    let layers = layer_counts(units.iter());
    let mut module_names: Vec<&str> = units.iter().filter_map(|u| u.module.as_deref()).collect();
    module_names.sort_unstable();
    module_names.dedup();
    let modules = module_names
        .iter()
        .map(|module| {
            let in_module: Vec<&Unit> = units
                .iter()
                .filter(|u| u.module.as_deref() == Some(*module))
                .collect();
            ModuleCount {
                name: (*module).to_owned(),
                files: in_module.len(),
                lines: in_module.iter().map(|u| u.lines).sum(),
                layers: layer_counts(in_module.iter().copied()),
            }
        })
        .collect::<Vec<_>>();

    lazy.sort_by(|a, b| (&a.file, a.line, &a.relation).cmp(&(&b.file, b.line, &b.relation)));
    form_requests.sort_by(|a, b| a.class.cmp(&b.class));
    let mut take = |cat: Cat| category(findings.remove(&cat).unwrap_or_default());
    let constructs = Constructs {
        raw_sql: take(Cat::RawSql),
        process: take(Cat::Process),
        dynamic: take(Cat::Dynamic),
        magic_methods: take(Cat::MagicMethod),
        inline_validation: take(Cat::InlineValidation),
        form_requests: FormRequests {
            count: form_requests.len(),
            authorize_true: form_requests
                .iter()
                .filter(|f| f.authorize == "returns-true")
                .count(),
            authorize_missing: form_requests
                .iter()
                .filter(|f| f.authorize == "missing")
                .count(),
            authorize_logic: form_requests
                .iter()
                .filter(|f| f.authorize == "logic")
                .count(),
            classes: form_requests,
        },
        lazy_loading: LazyLoading {
            estimate: true,
            count: lazy.len(),
            in_loops: lazy.iter().filter(|l| l.in_loop).count(),
            relations_found: relation_names.len(),
            locations: lazy,
        },
        global_scopes: take(Cat::GlobalScope),
        soft_deletes: take(Cat::SoftDeletes),
        morph: take(Cat::Morph),
        facades: facades.build(),
        container: container.build(),
    };

    let (packages, laravel_version, php_constraint) =
        map_packages(root, source, now, &mut warnings)?;

    let php_facts = match &options.php_facts {
        Some(path) => {
            let text = fs::read_to_string(path)
                .map_err(|e| Error(format!("can't read {}: {e}", path.display())))?;
            PhpFacts::Collected(Box::new(php_facts::read(&text, &mut warnings)?))
        }
        None => PhpFacts::NotCollected {
            how_to_collect: php_facts::HOW_TO_COLLECT.to_owned(),
        },
    };

    let estimate = estimate::summarize(&units);
    Ok(Report {
        schema: SCHEMA,
        generator: Generator {
            name: "cognate-audit",
            version: env!("CARGO_PKG_VERSION"),
            parser: "mago-syntax 1.59.0",
        },
        generated_at: time::rfc3339(now),
        app: AppInfo {
            name,
            laravel_version,
            php_constraint,
            modules: !modules.is_empty(),
        },
        inventory: Inventory {
            totals,
            layers,
            modules,
            units,
        },
        constructs,
        packages,
        estimate,
        php_facts,
        parse_errors,
        warnings,
    })
}

fn map_packages(
    root: &Path,
    source: &mut dyn crates_io::Source,
    now: u64,
    warnings: &mut Vec<String>,
) -> Result<(Packages, Option<String>, Option<String>)> {
    let lock = walk::read_manifest(root, "composer.lock")
        .map_err(|e| Error(format!("can't read composer.lock: {e}")))?;
    let composer = walk::read_manifest(root, "composer.json")
        .map_err(|e| Error(format!("can't read composer.json: {e}")))?;
    let mut php_constraint = None;
    let direct = match &composer {
        Some(text) => match packages::direct_requirements(text) {
            Ok((mut names, php)) => {
                php_constraint = php;
                for (module, text) in walk::module_manifests(root).unwrap_or_default() {
                    match packages::direct_requirements(&text) {
                        Ok((module_names, _)) => names.extend(module_names),
                        Err(e) => warnings.push(format!("Modules/{module}/composer.json: {e}")),
                    }
                }
                Some(names)
            }
            Err(e) => {
                warnings.push(e);
                None
            }
        },
        None => {
            warnings.push(
                "no composer.json: every locked package is treated as a direct dependency"
                    .to_owned(),
            );
            None
        }
    };
    let Some(text) = lock else {
        warnings.push("no composer.lock: packages are not mapped".to_owned());
        return Ok((packages::empty(), None, php_constraint));
    };
    match packages::parse_lock(&text) {
        Ok(lock) => {
            let laravel = lock
                .iter()
                .find(|p| p.name == "laravel/framework")
                .map(|p| p.version.clone());
            let mapping = packages::map(&lock, direct.as_ref(), source, now);
            warnings.extend(mapping.warnings);
            Ok((mapping.packages, laravel, php_constraint))
        }
        Err(e) => {
            warnings.push(e);
            Ok((packages::empty(), None, php_constraint))
        }
    }
}

struct Scanned {
    file: SourceFile,
    lines: usize,
    facts: Option<FileFacts>,
}

/// Reads and parses every file on a thread with a large stack: the syntax tree walk is
/// recursive, and generated PHP can nest deeply.
fn scan_all(files: Vec<SourceFile>) -> Result<Vec<Scanned>> {
    let worker = thread::Builder::new().stack_size(256 * 1024 * 1024).spawn(
        move || -> Result<Vec<Scanned>> {
            let mut out = Vec::with_capacity(files.len());
            for file in files {
                let bytes = fs::read(&file.abs)
                    .map_err(|e| Error(format!("can't read {}: {e}", file.rel)))?;
                let (lines, facts) = match file.kind {
                    FileKind::Php => {
                        let facts = scan::scan(&bytes);
                        (facts.lines, Some(facts))
                    }
                    FileKind::Blade => (scan::count_lines(&bytes), None),
                };
                out.push(Scanned { file, lines, facts });
            }
            Ok(out)
        },
    );
    worker
        .map_err(|e| Error(format!("can't start the scanner thread: {e}")))?
        .join()
        .map_err(|_| Error("the scanner thread panicked".to_owned()))?
}

fn layer_counts<'a>(units: impl Iterator<Item = &'a Unit>) -> Vec<LayerCount> {
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    for unit in units {
        let entry = counts.entry(unit.layer.as_str()).or_default();
        entry.0 += 1;
        entry.1 += unit.lines;
    }
    inventory::LAYERS
        .iter()
        .filter_map(|layer| {
            counts.get(layer).map(|(files, lines)| LayerCount {
                layer: (*layer).to_owned(),
                files: *files,
                lines: *lines,
            })
        })
        .collect()
}

fn category(mut locations: Vec<Location>) -> Category {
    locations.sort_by(|a, b| (&a.file, a.line, &a.kind).cmp(&(&b.file, b.line, &b.kind)));
    let mut by_kind = BTreeMap::new();
    for location in &locations {
        *by_kind.entry(location.kind.clone()).or_default() += 1;
    }
    Category {
        count: locations.len(),
        by_kind,
        locations,
    }
}

#[derive(Default)]
struct InformationalBuilder {
    by_name: BTreeMap<String, usize>,
    by_file: Vec<FileCount>,
}

impl InformationalBuilder {
    fn add(&mut self, file: &str, counts: &BTreeMap<String, usize>) {
        let mut total = 0;
        for (name, count) in counts {
            *self.by_name.entry(name.clone()).or_default() += count;
            total += count;
        }
        if total > 0 {
            self.by_file.push(FileCount {
                file: file.to_owned(),
                count: total,
            });
        }
    }

    fn build(mut self) -> Informational {
        self.by_file
            .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.file.cmp(&b.file)));
        self.by_file.truncate(20);
        Informational {
            count: self.by_name.values().sum(),
            by_name: self.by_name,
            top_files: self.by_file,
        }
    }
}

/// The absolute form of a path that may not exist yet: `.` and `..` removed, and the longest
/// existing prefix resolved through the file system (symbolic links included).
fn resolve_prospective(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| Error(format!("can't read the current directory: {e}")))?
            .join(path)
    };
    let mut normal = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            other => normal.push(other),
        }
    }
    let mut existing = normal.as_path();
    let mut rest = Vec::new();
    while !existing.exists() {
        let Some(parent) = existing.parent() else {
            break;
        };
        if let Some(name) = existing.file_name() {
            rest.push(name.to_owned());
        }
        existing = parent;
    }
    let mut resolved = fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf());
    for name in rest.iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
}

/// Writes the report into `out_dir` (created if needed) in the given formats and returns the
/// written paths. Refuses an `out_dir` inside the audited app: the audit never writes there.
pub fn write_outputs(
    report: &Report,
    app_dir: &Path,
    out_dir: &Path,
    json: bool,
    html: bool,
) -> Result<Vec<PathBuf>> {
    let app = fs::canonicalize(app_dir)
        .map_err(|e| Error(format!("can't resolve {}: {e}", app_dir.display())))?;
    let out = resolve_prospective(out_dir)?;
    if out.starts_with(&app) {
        return Err(Error(format!(
            "refusing to write into the audited app ({}); pass --out with a directory outside it",
            out.display()
        )));
    }
    fs::create_dir_all(&out).map_err(|e| Error(format!("can't create {}: {e}", out.display())))?;
    let mut written = Vec::new();
    if json {
        let path = out.join("audit.json");
        let text = serde_json::to_string_pretty(report)
            .map_err(|e| Error(format!("can't serialize the report: {e}")))?;
        fs::write(&path, text + "\n")
            .map_err(|e| Error(format!("can't write {}: {e}", path.display())))?;
        written.push(path);
    }
    if html {
        let path = out.join("audit.html");
        fs::write(&path, html::render(report))
            .map_err(|e| Error(format!("can't write {}: {e}", path.display())))?;
        written.push(path);
    }
    Ok(written)
}
