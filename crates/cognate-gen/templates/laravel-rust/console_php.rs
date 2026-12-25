//! PHP's console output and file system, for the translated commands, jobs and functions
//! (`body_worker.rs` in cognate-gen). Each function follows what PHP prints or does when the
//! output isn't a terminal:
//!
//! - [`Out::line`] is Laravel's `line($text, $style)` (`info()`, `comment()`, `error()`,
//!   `warn()`, `question()`): `<style>text</style>` written to stdout through Symfony 8.1's
//!   `OutputFormatter`, which drops the style tags it knows (`info`, `comment`, `error`,
//!   `question`, `warning` once `warn()` defined it, `fg=..;bg=..;options=..;href=..`, `</>`)
//!   and keeps the others as written; `\<` prints `<`.
//! - [`Out::table`] is Symfony's `Table` in its `default` style (`+`, `-`, `|`), columns as wide
//!   as their widest cell, a multi-line cell on several lines.
//! - [`ProgressBar`] is Symfony's `ProgressBar` from `$this->output->createProgressBar()`: it
//!   writes to stderr (`ProgressBar::__construct` takes `getErrorOutput()`), and without
//!   decoration a new line per redraw with `SymfonyStyle`'s bar characters, redrawn at the last
//!   step and otherwise at most every 1/25 s, on a new tenth of the way or after a second, as
//!   Symfony throttles it (so how many lines it prints depends on the time, there as here).
//! - The file system functions are PHP's `Filesystem`'s (`is_dir`, recursive `mkdir`, `glob`
//!   sorted, `copy`) and Symfony Finder's `directories()` / `allFiles()` / `files()` (dot files
//!   and VCS directories skipped, symlinked directories not followed, sorted by path), with
//!   PHP's warnings raised as Laravel raises them (`ErrorException`).
//!
//! What it doesn't do: Symfony's colours on a terminal (the plain form is printed there too),
//! and its full Unicode width tables (wide East Asian characters count 2, combining marks 0,
//! everything else 1).

#![allow(dead_code)]

use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use laravel::console::Console;

use crate::errors::Exception;

/// PHP's `ErrorException` (a warning under Laravel's handler).
pub const ERROR_EXCEPTION: &[&str] = &["ErrorException", "Exception", "Throwable"];
/// Symfony Finder's `DirectoryNotFoundException`.
pub const DIRECTORY_NOT_FOUND: &[&str] = &[
    "Symfony\\Component\\Finder\\Exception\\DirectoryNotFoundException",
    "InvalidArgumentException",
    "LogicException",
    "Exception",
    "Throwable",
];
/// PHP's `InvalidArgumentException` (a table cell that isn't a scalar).
pub const INVALID_ARGUMENT: &[&str] = &["InvalidArgumentException", "LogicException", "Exception", "Throwable"];

/// Laravel defines the `warning` style the first time a command calls `warn()`.
static WARNING_STYLE: AtomicBool = AtomicBool::new(false);

/// A command's output: the console, or nothing (a command another one runs with
/// `callSilently()`, PHP's `NullOutput`).
pub enum Out<'a> {
    Console(&'a mut Console),
    Silent,
}

impl Out<'_> {
    /// Laravel's `line($text, $style)`.
    pub fn line(&mut self, style: Option<&str>, text: &str) {
        if style == Some("warning") {
            WARNING_STYLE.store(true, Ordering::Relaxed);
        }
        let styled = match style {
            Some(s) => format!("<{s}>{text}</{s}>"),
            None => text.to_owned(),
        };
        self.write_line(&format(&styled));
    }

    fn write_line(&mut self, plain: &str) {
        if let Out::Console(console) = self {
            console.line(plain);
        }
    }

    /// `$this->newLine($count)`: PHP writes `$count` line ends.
    pub fn new_line(&mut self, count: i64) {
        for _ in 0..count.max(0) {
            self.write_line("");
        }
    }

    /// Whether nothing is shown (`-q`, or a silent call): PHP's `VERBOSITY_QUIET`.
    pub fn is_quiet(&self) -> bool {
        match self {
            Out::Console(console) => console.is_quiet(),
            Out::Silent => true,
        }
    }

    /// `$this->table($headers, $rows)`: `rows` is the PHP array of rows.
    pub fn table(&mut self, headers: &[String], rows: &serde_json::Value) -> laravel::Result<()> {
        let mut cells: Vec<Vec<String>> = Vec::new();
        let rows: Vec<&serde_json::Value> = match rows {
            serde_json::Value::Array(list) => list.iter().collect(),
            serde_json::Value::Object(map) => map.values().collect(),
            _ => return Err(invalid_row()),
        };
        for row in rows {
            let values: Vec<(Option<usize>, &serde_json::Value)> = match row {
                serde_json::Value::Array(list) => list.iter().enumerate().map(|(i, v)| (Some(i), v)).collect(),
                serde_json::Value::Object(map) => map.iter().map(|(k, v)| (k.parse::<usize>().ok(), v)).collect(),
                _ => return Err(invalid_row()),
            };
            let mut out = vec![String::new(); values.len()];
            for (index, value) in values {
                if value.is_array() || value.is_object() {
                    return Err(Exception::app(
                        INVALID_ARGUMENT,
                        "A cell must be a TableCell, a scalar or an object implementing \"__toString()\", \"array\" given.",
                        Vec::new(),
                    ));
                }
                if let Some(i) = index
                    && i < out.len()
                {
                    out[i] = crate::php::plain_text(value.clone());
                }
            }
            cells.push(out);
        }
        for line in table_lines(headers, &cells) {
            self.write_line(&line);
        }
        Ok(())
    }
}

fn invalid_row() -> laravel::Error {
    Exception::app(
        &["TypeError", "Error", "Throwable"],
        "Symfony\\Component\\Console\\Helper\\Table::addRow(): Argument #1 ($row) must be of type Symfony\\Component\\Console\\Helper\\TableSeparator|array",
        Vec::new(),
    )
}

/// Symfony's `OutputFormatter::format()` without decoration.
pub fn format(message: &str) -> String {
    let warning = WARNING_STYLE.load(Ordering::Relaxed);
    let bytes = message.as_bytes();
    let mut out = String::new();
    let mut offset = 0;
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] != b'<' {
            at += 1;
            continue;
        }
        let Some((end, close, tag)) = tag_at(message, at) else {
            at += 1;
            continue;
        };
        // An escaped tag (`\<info>`) stays text.
        if at > 0 && bytes[at - 1] == b'\\' {
            at = end;
            continue;
        }
        out.push_str(&message[offset..at]);
        // `</>` closes the current style; a style the formatter knows opens or closes one; any
        // other tag is printed as written.
        let known = (close && tag.is_empty()) || style_known(tag, warning);
        if !known {
            out.push_str(&message[at..end]);
        }
        offset = end;
        at = end;
    }
    out.push_str(&message[offset..]);
    let mut plain = String::with_capacity(out.len());
    let mut chars = out.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\0' => plain.push('\\'),
            '\\' if matches!(chars.peek(), Some('<' | '>')) => {
                if let Some(next) = chars.next() {
                    plain.push(next);
                }
            }
            other => plain.push(other),
        }
    }
    plain
}

/// A tag at `at` (`<` there), as Symfony's regex reads one: `<name ..>` (a letter, then
/// anything but `\`, `<`, `>` or an escaped character) or `</name>` / `</>`. Returns where it
/// ends, whether it closes, and its name.
fn tag_at(message: &str, at: usize) -> Option<(usize, bool, &str)> {
    let bytes = message.as_bytes();
    let mut i = at + 1;
    let close = bytes.get(i) == Some(&b'/');
    if close {
        i += 1;
        let start = i;
        if bytes.get(i) == Some(&b'>') {
            return Some((i + 1, true, ""));
        }
        if !bytes.get(i)?.is_ascii_alphabetic() {
            return None;
        }
        while i < bytes.len() && bytes[i] != b'<' && bytes[i] != b'>' {
            i += 1;
        }
        return (bytes.get(i) == Some(&b'>')).then(|| (i + 1, true, &message[start..i]));
    }
    let start = i;
    if !bytes.get(i)?.is_ascii_alphabetic() {
        return None;
    }
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'>' => return Some((i + 1, false, &message[start..i])),
            b'<' => return None,
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
    None
}

/// `OutputFormatter::createStyleFromString()`: a style the formatter knows.
fn style_known(tag: &str, warning: bool) -> bool {
    if matches!(tag, "error" | "info" | "comment" | "question") || (warning && tag == "warning") {
        return true;
    }
    // `([^=]+)=([^;]+)(;|$)`, every pair `fg`, `bg`, `href` or `options`.
    let mut pairs = 0;
    let mut rest = tag;
    while let Some(eq) = rest.find('=') {
        let key = &rest[..eq];
        let after = &rest[eq + 1..];
        let value_end = after.find(';').unwrap_or(after.len());
        if key.is_empty() || value_end == 0 {
            break;
        }
        if !matches!(key.to_ascii_lowercase().as_str(), "fg" | "bg" | "href" | "options") {
            return false;
        }
        pairs += 1;
        rest = after.get(value_end + 1..).unwrap_or("");
    }
    pairs > 0
}

/// Symfony's `Helper::width()`: columns a text takes on a terminal.
pub fn width(text: &str) -> usize {
    if text.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return text.len();
    }
    let mut total = 0;
    let mut in_control = false;
    for c in text.chars() {
        if c.is_control() {
            // A run of control characters counts once (Symfony counts the removed runs).
            if !in_control {
                total += 1;
            }
            in_control = true;
            continue;
        }
        in_control = false;
        total += char_width(c);
    }
    total
}

fn char_width(c: char) -> usize {
    let u = c as u32;
    let zero = matches!(u,
        0x0300..=0x036f | 0x0483..=0x0489 | 0x0591..=0x05bd | 0x0610..=0x061a | 0x064b..=0x065f
        | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x2064
        | 0x20d0..=0x20ff | 0xfe00..=0xfe0f | 0xfe20..=0xfe2f | 0xfeff);
    if zero {
        return 0;
    }
    let wide = matches!(u,
        0x1100..=0x115f | 0x2e80..=0x303e | 0x3041..=0x33ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff
        | 0xa000..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xff60
        | 0xffe0..=0xffe6 | 0x1f300..=0x1f64f | 0x1f900..=0x1f9ff | 0x20000..=0x2fffd
        | 0x30000..=0x3fffd);
    if wide { 2 } else { 1 }
}

/// Symfony's `Table::render()` in the `default` style, line by line.
pub fn table_lines(headers: &[String], rows: &[Vec<String>]) -> Vec<String> {
    // Each row as its lines (a cell with line breaks spans several), headers first.
    let split = |row: &[String]| -> Vec<Vec<String>> {
        let height = row.iter().map(|c| c.split('\n').count()).max().unwrap_or(1);
        (0..height)
            .map(|k| {
                row.iter()
                    .map(|c| format(c.split('\n').nth(k).unwrap_or("")))
                    .collect()
            })
            .collect()
    };
    let head: Vec<Vec<String>> = if headers.is_empty() { Vec::new() } else { split(headers) };
    let body: Vec<Vec<Vec<String>>> = rows.iter().map(|r| split(r)).collect();
    let columns = std::iter::once(headers.len())
        .chain(rows.iter().map(Vec::len))
        .max()
        .unwrap_or(0);
    if columns == 0 {
        return Vec::new();
    }
    let mut widths = vec![0usize; columns];
    for line in head.iter().chain(body.iter().flatten()) {
        for (i, cell) in line.iter().enumerate() {
            widths[i] = widths[i].max(width(cell));
        }
    }
    let separator = {
        let mut s = String::from("+");
        for w in &widths {
            s.push_str(&"-".repeat(w + 2));
            s.push('+');
        }
        s
    };
    let render = |line: &[String]| {
        let mut s = String::from("|");
        for (i, w) in widths.iter().enumerate() {
            let cell = line.get(i).map(String::as_str).unwrap_or("");
            s.push(' ');
            s.push_str(cell);
            s.push_str(&" ".repeat(w.saturating_sub(width(cell)) + 1));
            s.push('|');
        }
        s
    };
    let mut out = Vec::new();
    if !head.is_empty() {
        out.push(separator.clone());
        for line in &head {
            out.push(render(line));
        }
    }
    for (i, row) in body.iter().enumerate() {
        if i == 0 {
            out.push(separator.clone());
        }
        for line in row {
            out.push(render(line));
        }
    }
    out.push(separator);
    out
}

/// Symfony's `ProgressBar` without decoration (`$this->output->createProgressBar($max)`).
pub struct ProgressBar {
    quiet: bool,
    max: Option<i64>,
    step: i64,
    step_width: usize,
    percent: f64,
    bar_width: i64,
    last_write: Option<Instant>,
    previous: Option<String>,
    write_count: i64,
}

impl ProgressBar {
    /// `new ProgressBar($output, $max)`: nothing is written until it advances or starts.
    pub fn new(out: &Out<'_>, max: i64) -> Self {
        let mut bar = ProgressBar {
            quiet: out.is_quiet(),
            max: None,
            step: 0,
            step_width: 4,
            percent: 0.0,
            bar_width: 28,
            last_write: None,
            previous: None,
            write_count: 0,
        };
        bar.set_max(max);
        bar
    }

    fn set_max(&mut self, max: i64) {
        if max == 0 {
            self.max = None;
            self.step_width = 4;
        } else {
            let max = max.max(0);
            self.max = Some(max);
            self.step_width = max.to_string().len();
        }
    }

    /// `start($max)`.
    pub fn start(&mut self, max: Option<i64>) {
        self.step = 0;
        self.percent = 0.0;
        if let Some(m) = max {
            self.set_max(m);
        }
        self.display();
    }

    /// `advance($step)`.
    pub fn advance(&mut self, step: i64) {
        self.set_progress(self.step.saturating_add(step));
    }

    fn set_progress(&mut self, mut step: i64) {
        if self.max.is_some_and(|m| m != 0 && step > m) {
            self.max = Some(step);
        } else if step < 0 {
            step = 0;
        }
        let freq = self.max.unwrap_or(10) as f64 / 10.0;
        let period = |s: i64| if freq != 0.0 { (s as f64 / freq) as i64 } else { 0 };
        let (prev, curr) = (period(self.step), period(step));
        self.step = step;
        self.percent = match self.max {
            None => 0.0,
            Some(0) => 1.0,
            Some(m) => step as f64 / m as f64,
        };
        let interval = self.last_write.map_or(f64::MAX, |t| t.elapsed().as_secs_f64());
        if self.max == Some(step) {
            self.display();
            return;
        }
        if interval < 1.0 / 25.0 {
            return;
        }
        if prev != curr || interval >= 1.0 {
            self.display();
        }
    }

    /// `finish()`: the last step drawn, unless it was.
    pub fn finish(&mut self) {
        if self.max.is_none() {
            self.max = Some(self.step);
        }
        if self.max != Some(self.step) {
            self.set_progress(self.max.unwrap_or(self.step));
        }
    }

    fn line(&self) -> String {
        let complete = match self.max {
            Some(_) => (self.percent * self.bar_width as f64).floor() as i64,
            None => ((5.0f64.min(self.bar_width as f64 / 15.0) * self.write_count as f64) as i64)
                .rem_euclid(self.bar_width),
        };
        let mut bar = "▓".repeat(complete.max(0) as usize);
        if complete < self.bar_width {
            bar.push_str(&"░".repeat((self.bar_width - complete).max(0) as usize));
        }
        let current = format!("{:>width$}", self.step, width = self.step_width);
        match self.max {
            Some(m) => format!(" {current}/{m} [{bar}] {:>3}%", (self.percent * 100.0).floor() as i64),
            None => format!(" {current} [{bar}]"),
        }
    }

    fn display(&mut self) {
        if self.quiet {
            return;
        }
        let mut line = self.line();
        let terminal = std::env::var("COLUMNS")
            .ok()
            .and_then(|c| c.trim().parse::<i64>().ok())
            .unwrap_or(80);
        let shown = line.chars().count() as i64;
        if shown > terminal {
            self.bar_width = (self.bar_width - shown + terminal).max(1);
            line = self.line();
        }
        if self.previous.as_deref() == Some(line.as_str()) {
            return;
        }
        // A line break before every redraw but the first (Symfony Console 7.4 and 8.2:
        // `null !== $this->previousMessage`), or before every redraw past step 0 (8.1:
        // `$this->step > 0`), as the app's own `vendor/` draws it (`PROGRESS_NEWLINE_BY_STEP`).
        let newline = if PROGRESS_NEWLINE_BY_STEP {
            self.step > 0
        } else {
            self.previous.is_some()
        };
        let written = if newline { format!("\n{line}") } else { line.clone() };
        self.previous = Some(line);
        self.last_write = Some(Instant::now());
        let mut err = std::io::stderr().lock();
        let _ = err.write_all(written.as_bytes());
        let _ = err.flush();
        self.write_count += 1;
    }
}

/// PHP's `(int)` of a string: leading whitespace, a sign, digits, a fraction and an exponent;
/// anything after is ignored; out of range saturates (`zend_dval_to_lval_cap`).
pub fn text_to_int(text: &str) -> i64 {
    let t = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let b = t.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let digits = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut float = false;
    if i < b.len() && b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
        float = true;
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i == digits {
        return 0;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if b.get(j).is_some_and(u8::is_ascii_digit) {
            float = true;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
        }
    }
    let number = &t[..i];
    if !float && let Ok(n) = number.parse::<i64>() {
        return n;
    }
    let f: f64 = number.parse().unwrap_or(0.0);
    if !f.is_finite() {
        0
    } else if f >= 9_223_372_036_854_775_807.0 {
        i64::MAX
    } else if f <= -9_223_372_036_854_775_808.0 {
        i64::MIN
    } else {
        f as i64
    }
}

fn base() -> String {
    let configured = laravel::config().app.base_path.clone();
    std::fs::canonicalize(&configured)
        .unwrap_or(configured)
        .to_string_lossy()
        .into_owned()
}

/// Laravel's `joinPaths()`.
fn join(base: String, path: &str) -> String {
    if path.is_empty() {
        base
    } else {
        format!("{base}/{}", path.trim_start_matches('/'))
    }
}

/// `base_path($path)`: under the Rust app's base path (`APP_BASE_PATH`, made absolute).
pub fn base_path(path: &str) -> String {
    join(base(), path)
}

pub fn public_path(path: &str) -> String {
    join(base_path("public"), path)
}

pub fn storage_path(path: &str) -> String {
    join(base_path("storage"), path)
}

pub fn resource_path(path: &str) -> String {
    join(base_path("resources"), path)
}

pub fn app_path(path: &str) -> String {
    join(base_path("app"), path)
}

pub fn database_path(path: &str) -> String {
    join(base_path("database"), path)
}

pub fn config_path(path: &str) -> String {
    join(base_path("config"), path)
}

pub fn lang_path(path: &str) -> String {
    join(base_path("lang"), path)
}

/// PHP's warning text for a failed file system call.
fn reason(e: &std::io::Error) -> &'static str {
    match e.kind() {
        std::io::ErrorKind::NotFound => "No such file or directory",
        std::io::ErrorKind::PermissionDenied => "Permission denied",
        std::io::ErrorKind::AlreadyExists => "File exists",
        std::io::ErrorKind::NotADirectory => "Not a directory",
        std::io::ErrorKind::IsADirectory => "Is a directory",
        _ => "Operation failed",
    }
}

fn warning(message: String) -> laravel::Error {
    Exception::app(ERROR_EXCEPTION, message, Vec::new())
}

/// `File::isDirectory()` / `is_dir()`.
pub fn is_directory(path: &str) -> bool {
    !path.is_empty() && Path::new(path).is_dir()
}

/// `File::exists()` / `file_exists()`.
pub fn exists(path: &str) -> bool {
    !path.is_empty() && Path::new(path).exists()
}

/// `File::missing()`.
pub fn missing(path: &str) -> bool {
    !exists(path)
}

/// `File::isFile()` / `is_file()`.
pub fn is_file(path: &str) -> bool {
    !path.is_empty() && Path::new(path).is_file()
}

/// `File::ensureDirectoryExists($path)`: `mkdir($path, 0755, true)` unless it is a directory.
pub fn ensure_directory_exists(path: &str) -> laravel::Result<()> {
    if is_directory(path) {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o755);
    }
    builder
        .create(path)
        .map_err(|e| warning(format!("mkdir(): {}", reason(&e))))
}

/// `File::copy($from, $to)`: the file's bytes to `$to`, created or emptied first.
pub fn copy(from: &str, to: &str) -> laravel::Result<bool> {
    let mut source = std::fs::File::open(from)
        .map_err(|e| warning(format!("copy({from}): Failed to open stream: {}", reason(&e))))?;
    let mut target = std::fs::File::create(to)
        .map_err(|e| warning(format!("copy({to}): Failed to open stream: {}", reason(&e))))?;
    std::io::copy(&mut source, &mut target)
        .map_err(|e| warning(format!("copy(): {}", reason(&e))))?;
    Ok(true)
}

/// PHP's `basename($path)`.
pub fn basename(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or("").to_owned()
}

/// PHP's `dirname($path)` (`zend_dirname`).
pub fn dirname(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let b = path.as_bytes();
    let mut end = b.len() as isize - 1;
    while end >= 0 && b[end as usize] == b'/' {
        end -= 1;
    }
    if end < 0 {
        return "/".to_owned();
    }
    while end >= 0 && b[end as usize] != b'/' {
        end -= 1;
    }
    if end < 0 {
        return ".".to_owned();
    }
    while end >= 0 && b[end as usize] == b'/' {
        end -= 1;
    }
    if end < 0 {
        return "/".to_owned();
    }
    path[..=end as usize].to_owned()
}

/// `pathinfo($path, PATHINFO_EXTENSION)` of the last segment: after its last dot.
fn extension_of(name: &str) -> String {
    name.rfind('.').map(|i| name[i + 1..].to_owned()).unwrap_or_default()
}

/// `File::extension($path)`.
pub fn extension(path: &str) -> String {
    extension_of(&basename(path))
}

/// `File::name($path)`: `pathinfo($path, PATHINFO_FILENAME)`.
pub fn name(path: &str) -> String {
    let base = basename(path);
    match base.rfind('.') {
        Some(i) => base[..i].to_owned(),
        None => base,
    }
}

/// PHP's `glob($pattern)` (libc's, without flags): `*`, `?`, `[..]` and `\` escapes in each
/// segment, a leading dot matched only by a dot, results sorted byte-wise.
pub fn glob(pattern: &str) -> Vec<String> {
    let absolute = pattern.starts_with('/');
    let segments: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    let mut found: Vec<String> = vec![if absolute { "/".to_owned() } else { String::new() }];
    for (k, segment) in segments.iter().enumerate() {
        let last = k + 1 == segments.len();
        let mut next = Vec::new();
        for prefix in &found {
            let dir = if prefix.is_empty() { ".".to_owned() } else { prefix.clone() };
            let joined = |name: &str| {
                if prefix.is_empty() {
                    name.to_owned()
                } else if prefix.ends_with('/') {
                    format!("{prefix}{name}")
                } else {
                    format!("{prefix}/{name}")
                }
            };
            if !segment.contains(['*', '?', '[', '\\']) {
                let candidate = joined(segment);
                if last || Path::new(&candidate).is_dir() {
                    next.push(candidate);
                }
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut names: Vec<String> = entries
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| fnmatch(segment.as_bytes(), n.as_bytes()))
                .collect();
            names.sort();
            for n in names {
                let candidate = joined(&n);
                if last || Path::new(&candidate).is_dir() {
                    next.push(candidate);
                }
            }
        }
        found = next;
    }
    let mut out: Vec<String> = found
        .into_iter()
        .filter(|p| !p.is_empty() && std::fs::symlink_metadata(p).is_ok())
        .collect();
    out.sort();
    out
}

/// One segment against a glob pattern (no `/` in either).
fn fnmatch(p: &[u8], name: &[u8]) -> bool {
    if name.first() == Some(&b'.') && p.first() != Some(&b'.') {
        return false;
    }
    fn go(p: &[u8], s: &[u8]) -> bool {
        match p.first() {
            None => s.is_empty(),
            Some(b'*') => (0..=s.len()).any(|i| go(&p[1..], &s[i..])),
            Some(b'?') => !s.is_empty() && go(&p[1..], &s[1..]),
            Some(b'[') => {
                let Some(close) = p.iter().skip(2).position(|&c| c == b']').map(|i| i + 2) else {
                    return s.first() == Some(&b'[') && go(&p[1..], &s[1..]);
                };
                let Some(&c) = s.first() else {
                    return false;
                };
                let mut set = &p[1..close];
                let negate = matches!(set.first(), Some(b'!' | b'^'));
                if negate {
                    set = &set[1..];
                }
                let mut hit = false;
                let mut i = 0;
                while i < set.len() {
                    if i + 2 < set.len() && set[i + 1] == b'-' {
                        hit |= set[i] <= c && c <= set[i + 2];
                        i += 3;
                    } else {
                        hit |= set[i] == c;
                        i += 1;
                    }
                }
                hit != negate && go(&p[close + 1..], &s[1..])
            }
            Some(b'\\') if p.len() > 1 => s.first() == Some(&p[1]) && go(&p[2..], &s[1..]),
            Some(&c) => s.first() == Some(&c) && go(&p[1..], &s[1..]),
        }
    }
    go(p, name)
}

/// Names Symfony Finder's `ignoreVCS(true)` skips.
const VCS: &[&str] = &[".svn", "_svn", "CVS", "_darcs", ".arch-params", ".monotone", ".bzr", ".git", ".hg"];

fn skipped(name: &str) -> bool {
    name.starts_with('.') || VCS.contains(&name)
}

fn finder_root(dir: &str) -> laravel::Result<String> {
    if !Path::new(dir).is_dir() {
        return Err(Exception::app(
            DIRECTORY_NOT_FOUND,
            format!("The \"{dir}\" directory does not exist."),
            Vec::new(),
        ));
    }
    Ok(if dir == "/" { dir.to_owned() } else { dir.trim_end_matches('/').to_owned() })
}

/// One file Symfony Finder found (`SplFileInfo`).
#[derive(Debug, Clone, PartialEq)]
pub struct FileInfo {
    root: String,
    relative_pathname: String,
}

impl FileInfo {
    pub fn pathname(&self) -> String {
        format!("{}/{}", self.root, self.relative_pathname)
    }

    pub fn relative_pathname(&self) -> String {
        self.relative_pathname.clone()
    }

    pub fn relative_path(&self) -> String {
        match self.relative_pathname.rfind('/') {
            Some(i) => self.relative_pathname[..i].to_owned(),
            None => String::new(),
        }
    }

    pub fn filename(&self) -> String {
        basename(&self.relative_pathname)
    }

    pub fn basename(&self) -> String {
        self.filename()
    }

    pub fn extension(&self) -> String {
        extension_of(&self.filename())
    }
}

fn walk(root: &str, relative: &str, depth: Option<usize>, out: &mut Vec<FileInfo>, dirs: bool) {
    let dir = if relative.is_empty() { root.to_owned() } else { format!("{root}/{relative}") };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if skipped(&name) {
            continue;
        }
        let rel = if relative.is_empty() { name.clone() } else { format!("{relative}/{name}") };
        let path = entry.path();
        let is_link = entry.file_type().is_ok_and(|t| t.is_symlink());
        if path.is_dir() {
            if dirs {
                out.push(FileInfo { root: root.to_owned(), relative_pathname: rel.clone() });
            }
            if depth.is_none() && !is_link {
                walk(root, &rel, depth, out, dirs);
            }
        } else if path.is_file() && !dirs {
            out.push(FileInfo { root: root.to_owned(), relative_pathname: rel });
        }
    }
}

/// `File::directories($dir)`: the directories right under it, as paths.
pub fn directories(dir: &str) -> laravel::Result<Vec<String>> {
    let root = finder_root(dir)?;
    let mut found = Vec::new();
    walk(&root, "", Some(0), &mut found, true);
    let mut paths: Vec<String> = found.iter().map(FileInfo::pathname).collect();
    paths.sort();
    Ok(paths)
}

/// `File::allFiles($dir)`: every file under it, sorted by path.
pub fn all_files(dir: &str) -> laravel::Result<Vec<FileInfo>> {
    let root = finder_root(dir)?;
    let mut found = Vec::new();
    walk(&root, "", None, &mut found, false);
    found.sort_by_key(FileInfo::pathname);
    Ok(found)
}

/// `File::files($dir)`: the files right under it, sorted by path.
pub fn files(dir: &str) -> laravel::Result<Vec<FileInfo>> {
    let root = finder_root(dir)?;
    let mut found = Vec::new();
    walk(&root, "", Some(0), &mut found, false);
    found.sort_by_key(FileInfo::pathname);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_formatter_drops_known_styles_and_keeps_others() {
        assert_eq!(format("<info>Saved</info>"), "Saved");
        assert_eq!(format("<comment>a</comment> <b>bold?</b>"), "a <b>bold?</b>");
        assert_eq!(format("<fg=red;options=bold>x</>"), "x");
        assert_eq!(format("\\<info>literal\\</info>"), "<info>literal</info>");
        assert_eq!(format("a < b > c"), "a < b > c");
        assert_eq!(format("<warning>w</warning>").contains("<warning>"), !WARNING_STYLE.load(Ordering::Relaxed));
    }

    #[test]
    fn a_table_looks_like_symfonys_default_style() {
        let lines = table_lines(
            &["Code".to_owned(), "Name".to_owned()],
            &[vec!["a1".to_owned(), "Ünal".to_owned()], vec!["b".to_owned(), "x\ny".to_owned()]],
        );
        assert_eq!(
            lines,
            [
                "+------+------+",
                "| Code | Name |",
                "+------+------+",
                "| a1   | Ünal |",
                "| b    | x    |",
                "|      | y    |",
                "+------+------+",
            ]
        );
        assert!(table_lines(&[], &[]).is_empty());
    }

    /// PHP's own answers (Symfony Console 8.1.6 from a Laravel 13 app's `vendor/`, PHP 8.4), for
    /// the same inputs.
    #[test]
    fn the_same_answers_as_php() {
        for (input, php) in [
            ("<fg=red;foo>y</>", "y"),
            ("<a=b>z</a=b>", "<a=b>z</a=b>"),
            ("<info>Ünal</info> <INFO>up</INFO>", "Ünal <INFO>up</INFO>"),
            ("<error>e</error></>tail", "etail"),
            ("<href=https://x.test>link</>", "link"),
            ("trailing\\", "trailing\\"),
        ] {
            assert_eq!(format(input), php, "{input}");
        }
        let table = |h: &[&str], rows: &[&[&str]]| {
            let h: Vec<String> = h.iter().map(|s| (*s).to_owned()).collect();
            let rows: Vec<Vec<String>> = rows
                .iter()
                .map(|r| r.iter().map(|s| (*s).to_owned()).collect())
                .collect();
            table_lines(&h, &rows).iter().map(|l| format!("{l}\n")).collect::<String>()
        };
        assert_eq!(table(&["Only"], &[]), "+------+\n| Only |\n+------+\n");
        assert_eq!(table(&[], &[&["x", "y"]]), "+---+---+\n| x | y |\n+---+---+\n");
        assert_eq!(
            table(&["日本", "b"], &[&["語", "ccc"]]),
            "+------+-----+\n| 日本 | b   |\n+------+-----+\n| 語   | ccc |\n+------+-----+\n"
        );
        assert_eq!(
            table(&["H"], &[&["<info>i</info>", "extra"]]),
            "+---+-------+\n| H |       |\n+---+-------+\n| i | extra |\n+---+-------+\n"
        );
        for (path, dir, base) in [
            ("/a/b/", "/a", "b"),
            ("file", ".", "file"),
            ("/file", "/", "file"),
            ("//", "/", ""),
            ("", "", ""),
            ("a/b", "a", "b"),
            ("/a//b//", "/a", "b"),
            (".", ".", "."),
            ("..", ".", ".."),
        ] {
            assert_eq!(dirname(path), dir, "dirname({path:?})");
            assert_eq!(basename(path), base, "basename({path:?})");
        }
        for (text, n) in [
            (" 42abc", 42),
            ("1e3", 1000),
            ("x", 0),
            ("99999999999999999999", i64::MAX),
            ("-7", -7),
            ("3.9", 3),
            (" -2.5e1z", -25),
            ("", 0),
            ("+5", 5),
            ("\t\n12", 12),
        ] {
            assert_eq!(text_to_int(text), n, "(int) {text:?}");
        }
        for (path, ext, file) in [
            ("x/.htaccess", "htaccess", ""),
            ("a/report.tar.gz", "gz", "report.tar"),
            ("noext", "", "noext"),
            ("a.", "", "a"),
        ] {
            assert_eq!(extension(path), ext, "{path}");
            assert_eq!(name(path), file, "{path}");
        }
    }

    #[test]
    fn glob_sorts_and_skips_dot_files_as_php() {
        let root = std::env::temp_dir().join(format!("cognate-glob-{}", std::process::id()));
        let root = root.to_string_lossy().into_owned();
        std::fs::create_dir_all(format!("{root}/icons/sub")).unwrap();
        for name in ["b.png", "a.png", ".hidden.png", "c.jpg", "sub/d.png", "A1.png"] {
            std::fs::write(format!("{root}/icons/{name}"), "x").unwrap();
        }
        let rel = |pattern: &str| -> Vec<String> {
            glob(&format!("{root}{pattern}"))
                .into_iter()
                .map(|p| p[root.len()..].to_owned())
                .collect()
        };
        assert_eq!(rel("/icons/*.png"), ["/icons/A1.png", "/icons/a.png", "/icons/b.png"]);
        assert_eq!(rel("/icons/[ab].png"), ["/icons/a.png", "/icons/b.png"]);
        assert_eq!(rel("/icons/?.png"), ["/icons/a.png", "/icons/b.png"]);
        assert_eq!(rel("/icons/*/*.png"), ["/icons/sub/d.png"]);
        assert_eq!(rel("/icons/.*.png"), ["/icons/.hidden.png"]);
        assert!(rel("/nope/*").is_empty());
        for name in ["sub/d.png", "b.png", "a.png", ".hidden.png", "c.jpg", "A1.png"] {
            std::fs::remove_file(format!("{root}/icons/{name}")).unwrap();
        }
        std::fs::remove_dir(format!("{root}/icons/sub")).unwrap();
        std::fs::remove_dir(format!("{root}/icons")).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }

    #[test]
    fn paths_and_ints_follow_php() {
        assert_eq!(dirname("/a/b/"), "/a");
        assert_eq!(dirname("file"), ".");
        assert_eq!(dirname("/file"), "/");
        assert_eq!(dirname("//"), "/");
        assert_eq!(basename("/a/b.png/"), "b.png");
        assert_eq!(extension("x/.htaccess"), "htaccess");
        assert_eq!(name("a/report.tar.gz"), "report.tar");
        assert_eq!(text_to_int(" 42abc"), 42);
        assert_eq!(text_to_int("1e3"), 1000);
        assert_eq!(text_to_int("x"), 0);
        assert_eq!(text_to_int("99999999999999999999"), i64::MAX);
        assert!(fnmatch(b"*.png", b"a.png"));
        assert!(!fnmatch(b"*.png", b".a.png"));
        assert!(fnmatch(b"[a-c]?.txt", b"b1.txt"));
        assert!(!fnmatch(b"[!a-c]?.txt", b"b1.txt"));
    }
}
