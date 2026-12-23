//! Laravel's health route (`/up`, `withRouting(health: '/up')`): the page PHP renders.
//!
//! Laravel renders `Illuminate/Foundation/resources/health-up.blade.php` with `$exception = null`
//! when the `DiagnosingHealth` event passes. Laravel Rust's own `.health(..)` answers the same
//! status with a different page, so the differential test fails on it. The generator renders
//! the app's own template (or, without a `vendor/` directory, the copy of Laravel 11 to 13's in
//! `templates/laravel/`, MIT, from laravel/framework) by Blade's rules, into text and the two
//! values PHP computes per request: the app's name and the time the response took.
//!
//! Blade's rules that matter here: `{{ }}` escapes like `htmlspecialchars`; a directive such as
//! `@if (...)` compiles to `<?php ... ?>`, and PHP drops the newline right after `?>`; an echo
//! keeps its newline (Blade doubles it); `@@` is a literal `@`.

use crate::facts::Facts;
use crate::ir::{Health, HealthPart};

/// The template, inside the app.
pub const TEMPLATE: &str =
    "vendor/laravel/framework/src/Illuminate/Foundation/resources/health-up.blade.php";

const BUNDLED: &str = include_str!("../templates/laravel/health-up.blade.php");

/// Where the page comes from, for the report.
pub fn source(facts: &Facts) -> String {
    if facts.app_dir.join(TEMPLATE).is_file() {
        format!("the app's `{TEMPLATE}`")
    } else {
        "Laravel 11-13's `health-up.blade.php` (no vendor/ directory to read the app's)".to_owned()
    }
}

/// The page, or why it can't be rendered by rules.
pub fn page(facts: &Facts, json: bool) -> Result<Health, String> {
    let template = std::fs::read_to_string(facts.app_dir.join(TEMPLATE))
        .unwrap_or_else(|_| BUNDLED.to_owned())
        .replace("\r\n", "\n");
    if let Some(file) = listens_to_diagnosing_health(facts) {
        return Err(format!(
            "`{file}` listens to `DiagnosingHealth`: the page depends on what the listener does"
        ));
    }
    if !app_name_is_default(facts) {
        return Err(
            "The health page requires `config/app.php` to read `name` from `env('APP_NAME', 'Laravel')`."
                .to_owned(),
        );
    }
    Ok(Health {
        function: "up".to_owned(),
        json,
        parts: render(&template)?,
    })
}

/// Renders the template by Blade's rules, with `$exception = null` and `LARAVEL_START` defined.
pub fn render(template: &str) -> Result<Vec<HealthPart>, String> {
    let mut parts: Vec<HealthPart> = Vec::new();
    let mut text = String::new();
    let mut rest = template;
    let mut in_timing = false;
    let flush = |text: &mut String, parts: &mut Vec<HealthPart>| {
        if !text.is_empty() {
            parts.push(HealthPart::Text(std::mem::take(text)));
        }
    };
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("@@") {
            text.push('@');
            rest = r;
        } else if let Some(r) = rest.strip_prefix("{{") {
            let Some(end) = r.find("}}") else {
                return Err("an unclosed `{{`".to_owned());
            };
            let inner = r[..end].trim();
            rest = &r[end + 2..];
            match inner {
                "config('app.name', 'Laravel')" => {
                    flush(&mut text, &mut parts);
                    parts.push(HealthPart::AppName);
                }
                "round((microtime(true) - LARAVEL_START) * 1000)" if in_timing => {
                    flush(&mut text, &mut parts);
                    parts.push(HealthPart::ElapsedMs);
                }
                other => match exception_ternary(other) {
                    Some(value) => text.push_str(&php_escape(&value)),
                    None => {
                        return Err(format!(
                            "`{{{{ {other} }}}}` isn't a value the generator renders"
                        ));
                    }
                },
            }
        } else if let Some(r) = rest.strip_prefix("@if (defined('LARAVEL_START'))") {
            in_timing = true;
            rest = r.strip_prefix('\n').unwrap_or(r);
        } else if let Some(r) = rest.strip_prefix("@endif") {
            if !in_timing {
                return Err("an `@endif` without its `@if`".to_owned());
            }
            in_timing = false;
            rest = r.strip_prefix('\n').unwrap_or(r);
        } else if rest.starts_with('@')
            && !text.ends_with(|c: char| c.is_alphanumeric() || c == '_')
            && crate::blade::is_directive(
                &rest[1..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect::<String>(),
            )
        {
            let word: String = rest[1..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            return Err(format!("the Blade directive `@{word}`"));
        } else {
            let c = rest.chars().next().unwrap_or_default();
            text.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    flush(&mut text, &mut parts);
    Ok(parts)
}

/// `$exception ? 'a' : 'b'` (or `: null`) with `$exception = null`: the second value.
fn exception_ternary(expr: &str) -> Option<String> {
    let rest = expr.strip_prefix("$exception ?")?;
    let (_, otherwise) = rest.split_once(':')?;
    let otherwise = otherwise.trim();
    if otherwise == "null" {
        return Some(String::new());
    }
    let quoted = otherwise.strip_prefix('\'')?.strip_suffix('\'')?;
    (!quoted.contains('\'')).then(|| quoted.to_owned())
}

/// PHP's `htmlspecialchars($s, ENT_QUOTES | ENT_SUBSTITUTE, 'UTF-8', true)`, Blade's `e()`.
pub fn php_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            c => out.push(c),
        }
    }
    out
}

fn listens_to_diagnosing_health(facts: &Facts) -> Option<String> {
    for dir in ["app", "bootstrap", "routes", "Modules"] {
        for file in facts.php_files_in(dir) {
            if let Ok(text) = std::fs::read_to_string(facts.app_dir.join(&file))
                && text.contains("DiagnosingHealth")
            {
                return Some(file);
            }
        }
    }
    None
}

fn app_name_is_default(facts: &Facts) -> bool {
    match std::fs::read_to_string(facts.app_dir.join("config/app.php")) {
        Ok(text) => {
            let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            compact.contains("'name'=>env('APP_NAME','Laravel')")
                || compact.contains("\"name\"=>env(\"APP_NAME\",\"Laravel\")")
        }
        // Laravel's own config/app.php is used.
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_laravels_health_page_like_php() {
        let parts = render(BUNDLED).expect("renders");
        let mut page = String::new();
        for p in &parts {
            match p {
                HealthPart::Text(t) => page.push_str(t),
                HealthPart::AppName => page.push_str("Laravel"),
                HealthPart::ElapsedMs => page.push('7'),
            }
        }
        assert!(page.contains("<title>Laravel</title>"));
        assert!(page.contains("<div class=\"relative flex h-3 w-3 group \">"));
        assert!(page.contains("Application up</h2>"));
        assert!(page.contains("        @theme {"));
        // The `@if` line keeps its indentation and loses its newline; so does `@endif`.
        assert!(page.contains(
            "HTTP request received.\n\n                                            Response rendered in 7ms.\n                                    </p>"
        ));
    }

    #[test]
    fn without_laravel_start_php_renders_the_same_frame() {
        // The page PHP recorded in a test, where LARAVEL_START isn't defined, is the rendered
        // page without the timing block's content.
        let parts = render(BUNDLED).expect("renders");
        let mut page = String::new();
        let mut skip = false;
        for p in &parts {
            match p {
                HealthPart::Text(t) if skip => {
                    // The block's text ends at the `@endif` indentation.
                    if let Some(i) = t.find("ms.\n") {
                        page.push_str(&t[i + 4 + 20..]);
                        skip = false;
                    }
                }
                HealthPart::Text(t) => {
                    if let Some(i) = t.find("Response rendered in ") {
                        page.push_str(&t[..i - 24]);
                        skip = true;
                    } else {
                        page.push_str(t);
                    }
                }
                HealthPart::AppName => page.push_str("Laravel"),
                HealthPart::ElapsedMs => {}
            }
        }
        assert!(
            page.contains("HTTP request received.\n\n                                    </p>")
        );
    }
}
