//! Go source text: literals, identifiers, and the column alignment `gofmt` gives struct fields.
//! The generated files must already be `gofmt`-clean (`gofmt -l` prints nothing), since the
//! golden tests check them and nothing reformats them after generation.

use std::collections::BTreeSet;

/// A Go interpreted string literal: `"` `\` and control characters escaped, the rest as is.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            '\u{feff}' => out.push_str("\\ufeff"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Go's keywords and predeclared names, which a generated identifier must not take.
const RESERVED: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
    "any",
    "append",
    "bool",
    "byte",
    "cap",
    "clear",
    "close",
    "complex",
    "copy",
    "delete",
    "error",
    "false",
    "float32",
    "float64",
    "imag",
    "int",
    "int8",
    "int16",
    "int32",
    "int64",
    "iota",
    "len",
    "make",
    "max",
    "min",
    "new",
    "nil",
    "panic",
    "print",
    "println",
    "real",
    "recover",
    "rune",
    "string",
    "true",
    "uint",
    "uint8",
    "uint16",
    "uint32",
    "uint64",
    "uintptr",
];

/// Names the generated handler code uses itself: its parameters, error variable and the
/// packages it imports. A PHP variable with one of these names gets a trailing `_`.
const TAKEN: &[&str] = &[
    "r",
    "params",
    "err",
    "php",
    "models",
    "inputs",
    "web",
    "model",
    "db",
    "auth",
    "http",
    "time",
    "context",
    "strings",
    "strconv",
    "fmt",
    "routing",
    "config",
    "laravel",
    "next",
    "bridgeapp",
    // The request a translated service function runs for (phprt.Rt), first in its parameters.
    "rt",
];

/// Cognate's `names::snake` (its Rust identifiers' form): `apiKey` and `api_key` are the same
/// name.
pub fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_alphanumeric() {
            if c.is_uppercase() {
                let prev = i.checked_sub(1).map(|p| chars[p]);
                let next = chars.get(i + 1).copied();
                let boundary = match prev {
                    Some(p) if p.is_lowercase() || p.is_ascii_digit() => true,
                    Some(p) if p.is_uppercase() => next.is_some_and(char::is_lowercase),
                    _ => false,
                };
                if boundary && !out.is_empty() && !out.ends_with('_') {
                    out.push('_');
                }
                out.extend(c.to_lowercase());
            } else {
                out.push(c);
            }
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// A Go identifier for a PHP or Rust local variable name.
pub fn local(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, 'v');
    }
    if s.starts_with("r#") {
        s = s[2..].to_owned();
    }
    if RESERVED.contains(&s.as_str()) || TAKEN.contains(&s.as_str()) {
        s.push('_');
    }
    s
}

/// `user_id` -> `UserId`, `notes` -> `Notes`: an exported Go name from a snake_case one.
pub fn pascal(name: &str) -> String {
    let mut out = String::new();
    for part in name.split(['_', '-', '.', ' ']) {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.extend(first.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    let out: String = out.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        format!("X{out}")
    } else {
        out
    }
}

/// Makes `name` unique among `taken` by a numeric suffix, and records it.
pub fn unique(name: String, taken: &mut BTreeSet<String>) -> String {
    if taken.insert(name.clone()) {
        return name;
    }
    for n in 2.. {
        let candidate = format!("{name}{n}");
        if taken.insert(candidate.clone()) {
            return candidate;
        }
    }
    unreachable!()
}

/// Lines of cells aligned as gofmt aligns them (go/printer through text/tabwriter, padding 1):
/// a cell that isn't its line's last is padded to the widest cell of its column among the
/// consecutive lines that have that column as a non-last cell. `indent` goes before each line.
pub fn align(rows: &[Vec<String>], indent: &str) -> String {
    let width = |s: &str| s.chars().count();
    let max_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths: Vec<Vec<usize>> = rows.iter().map(|r| vec![0; r.len()]).collect();
    for c in 0..max_cols {
        let mut i = 0;
        while i < rows.len() {
            if rows[i].len() <= c + 1 {
                i += 1;
                continue;
            }
            let start = i;
            let mut w = 0;
            while i < rows.len() && rows[i].len() > c + 1 {
                w = w.max(width(&rows[i][c]));
                i += 1;
            }
            for row in widths.iter_mut().take(i).skip(start) {
                row[c] = w;
            }
        }
    }
    let mut out = String::new();
    for (row, w) in rows.iter().zip(&widths) {
        out.push_str(indent);
        for (c, cell) in row.iter().enumerate() {
            out.push_str(cell);
            if c + 1 < row.len() {
                let pad = w[c] + 1 - width(cell);
                out.push_str(&" ".repeat(pad));
            }
        }
        out.push('\n');
    }
    out
}

/// A `// ...` comment block, each line wrapped in `//`.
pub fn comment(text: &str, indent: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        if line.is_empty() {
            out.push_str(indent);
            out.push_str("//\n");
        } else {
            out.push_str(indent);
            out.push_str("// ");
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// An import block, gofmt's way: the standard library first, a blank line, then the rest,
/// each group sorted.
pub fn imports(paths: &BTreeSet<String>) -> String {
    if paths.is_empty() {
        return String::new();
    }
    let (std, other): (Vec<&String>, Vec<&String>) = paths
        .iter()
        .partition(|p| !p.split('/').next().unwrap_or("").contains('.') && !p.starts_with("app"));
    let mut out = String::from("import (\n");
    for p in &std {
        out.push_str(&format!("\t{}\n", import_line(p)));
    }
    if !std.is_empty() && !other.is_empty() {
        out.push('\n');
    }
    for p in &other {
        out.push_str(&format!("\t{}\n", import_line(p)));
    }
    out.push_str(")\n");
    out
}

fn import_line(path: &str) -> String {
    if path == "go.laravel.com" {
        return format!("laravel {}", quote(path));
    }
    quote(path)
}
