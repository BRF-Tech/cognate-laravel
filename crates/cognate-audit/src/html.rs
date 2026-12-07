//! `audit.html`: one self-contained file. No external CSS, fonts or scripts; opens offline;
//! light and dark themes (the system setting, or the switch at the top). Every string that
//! comes from the audited app or from crates.io goes through [`esc`].

use std::fmt::Write as _;

use crate::php_facts::Summary;
use crate::report::{Category, CrateCandidate, Location, Package, PhpFacts, Report};

/// How many locations per category the page lists; `audit.json` has all of them.
const MAX_LOCATIONS: usize = 200;

/// Escapes text for HTML element content and double- or single-quoted attributes.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn num(n: impl Into<u64>) -> String {
    let digits = n.into().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn n(v: usize) -> String {
    num(v as u64)
}

/// Terminal colour codes removed, whitespace collapsed and cut to `max` characters, for
/// long tool output.
fn short(s: &str, max: usize) -> String {
    let mut plain = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // ESC [ parameters final-letter
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if c.is_control() && !c.is_whitespace() {
            continue;
        } else {
            plain.push(c);
        }
    }
    let collapsed = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    match collapsed.char_indices().nth(max) {
        Some((cut, _)) => format!("{}…", &collapsed[..cut]),
        None => collapsed,
    }
}

const DARK_VARS: &str = "color-scheme:dark;--plane:#0b0b0b;--surface:#191919;--ink:#efefef;--ink-2:#9c9c9c;--grid:#303030;--axis:#474747;--ring:rgba(255,255,255,.10);--s1:#338ced;--s2:#e76624;--s3:#00a888;--s4:#d28e05;--s5:#e24d8b;--warn-bg:#2b2410;";

fn css() -> String {
    format!(
        r#"
*{{box-sizing:border-box}}
body{{margin:0}}
.page{{color-scheme:light;--plane:#f9f9f9;--surface:#ffffff;--ink:#191919;--ink-2:#666666;--grid:#e7e7e7;--axis:#c2c2c2;--ring:rgba(11,11,11,.10);--s1:#257de0;--s2:#f47230;--s3:#00b894;--s4:#f2a600;--s5:#ee7fac;--warn-bg:#fff6e0;
 background:var(--plane);color:var(--ink);font:15px/1.5 system-ui,-apple-system,"Segoe UI",sans-serif;min-height:100vh;padding:24px}}
@media (prefers-color-scheme:dark){{.page:not(:has(#theme-light:checked)){{{DARK_VARS}}}}}
.page:has(#theme-dark:checked){{{DARK_VARS}}}
.wrap{{max-width:1120px;margin:0 auto}}
.theme{{float:right;font-size:13px;color:var(--ink-2)}}
.theme input{{position:absolute;opacity:0;pointer-events:none}}
.theme label{{padding:2px 8px;border:1px solid var(--ring);border-radius:6px;cursor:pointer;margin-left:4px}}
.theme input:checked+label{{background:var(--surface);color:var(--ink);border-color:var(--axis)}}
h1{{font-size:26px;margin:0 0 4px}}
h2{{font-size:19px;margin:0 0 12px}}
h3{{font-size:15px;margin:18px 0 8px}}
.meta,.muted{{color:var(--ink-2)}}
.meta{{margin:0 0 20px}}
section{{background:var(--surface);border:1px solid var(--ring);border-radius:10px;padding:20px;margin:0 0 18px}}
.note{{background:var(--warn-bg);border-radius:8px;padding:10px 14px;margin:0 0 18px}}
.tiles{{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:12px;margin:0 0 18px}}
.tile{{background:var(--surface);border:1px solid var(--ring);border-radius:10px;padding:14px 16px}}
.tile b{{display:block;font-size:24px;font-weight:600}}
.tile span{{color:var(--ink-2);font-size:13px}}
table{{border-collapse:collapse;width:100%;font-size:14px}}
th,td{{text-align:left;padding:6px 8px;border-bottom:1px solid var(--grid);vertical-align:top}}
th{{color:var(--ink-2);font-weight:600;font-size:13px}}
td.r,th.r{{text-align:right;font-variant-numeric:tabular-nums;white-space:nowrap}}
code{{font:13px ui-monospace,SFMono-Regular,Consolas,monospace;overflow-wrap:anywhere}}
.bar{{height:10px;background:var(--grid);border-radius:4px;min-width:120px}}
.bar i{{display:block;height:100%;background:var(--s1);border-radius:4px}}
.stack{{display:flex;gap:2px;height:28px;margin:4px 0 10px}}
.stack i{{display:block;height:100%}}
.stack i:first-child{{border-radius:4px 0 0 4px}}
.stack i:last-child{{border-radius:0 4px 4px 0}}
.legend{{display:flex;flex-wrap:wrap;gap:6px 18px;font-size:13px;color:var(--ink-2);margin:0 0 12px}}
.dot{{display:inline-block;width:10px;height:10px;border-radius:3px;margin-right:6px;vertical-align:-1px}}
.c-deterministic,.c-builtin{{background:var(--s1)}}
.c-partial,.c-crate{{background:var(--s2)}}
.c-llm,.c-bridge{{background:var(--s3)}}
.c-no-target,.c-gap{{background:var(--s4)}}
.c-dev-tooling{{background:var(--s5)}}
.badge{{white-space:nowrap}}
details{{margin:6px 0}}
summary{{cursor:pointer;color:var(--ink-2)}}
.cands{{margin:4px 0 0;padding-left:18px;color:var(--ink-2);font-size:13px}}
.cons{{padding:12px 0;border-bottom:1px solid var(--grid)}}
.cons:last-child{{border-bottom:0}}
.cons-head{{display:flex;justify-content:space-between;gap:12px;align-items:baseline}}
.cnt{{font-size:20px;font-weight:600;font-variant-numeric:tabular-nums}}
table.loc td:last-child{{white-space:nowrap;width:1%}}
a{{color:var(--s1)}}
footer{{color:var(--ink-2);font-size:13px;margin:24px 0}}
"#
    )
}

fn bucket_label(bucket: &str) -> &'static str {
    match bucket {
        "deterministic" => "Deterministic",
        "partial" => "Partial (human decision)",
        "llm" => "LLM-assisted",
        "no-target" => "No target yet",
        _ => "Other",
    }
}

fn category_label(category: &str) -> &'static str {
    match category {
        "builtin" => "Built in",
        "crate" => "Community crate",
        "bridge" => "Cognate bridge",
        "gap" => "Gap",
        "dev-tooling" => "Dev tooling",
        _ => "Unknown",
    }
}

/// Renders the whole report as one HTML document.
pub fn render(report: &Report) -> String {
    let mut h = String::with_capacity(64 * 1024);
    let app = esc(&report.app.name);
    let _ = write!(
        h,
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>Cognate audit: {app}</title>\n<style>{}</style>\n</head>\n<body>\n<div class=\"page\">\n",
        css()
    );
    h.push_str(
        "<div class=\"theme\" role=\"radiogroup\" aria-label=\"Theme\"><input type=\"radio\" name=\"theme\" id=\"theme-auto\" checked><label for=\"theme-auto\">Auto</label><input type=\"radio\" name=\"theme\" id=\"theme-light\"><label for=\"theme-light\">Light</label><input type=\"radio\" name=\"theme\" id=\"theme-dark\"><label for=\"theme-dark\">Dark</label></div>\n",
    );
    h.push_str("<div class=\"wrap\">\n");
    let _ = write!(
        h,
        "<h1>Cognate audit: {app}</h1>\n<p class=\"meta\">Generated {} by {} {} (parser: {})",
        esc(&report.generated_at),
        esc(report.generator.name),
        esc(report.generator.version),
        esc(report.generator.parser)
    );
    if let Some(v) = &report.app.laravel_version {
        let _ = write!(h, " · Laravel PHP {}", esc(v));
    }
    if let Some(v) = &report.app.php_constraint {
        let _ = write!(h, " · PHP {}", esc(v));
    }
    h.push_str("</p>\n");
    h.push_str("<p class=\"note\">A first look, not a verdict. The estimate is a rough heuristic, the lazy-loading count is a static guess, and crates.io results are candidates to check. The rules are in <code>docs/audit.md</code> of Cognate; every number below is also in <code>audit.json</code>.</p>\n");

    tiles(&mut h, report);
    estimate(&mut h, report);
    layers(&mut h, report);
    modules(&mut h, report);
    constructs(&mut h, report);
    packages(&mut h, report);
    php_facts(&mut h, report);
    problems(&mut h, report);

    h.push_str("<footer>Cognate for Laravel is an independent open-source project, not affiliated with Laravel Holdings Inc. or the Filament project.</footer>\n");
    h.push_str("</div>\n</div>\n</body>\n</html>\n");
    h
}

fn tiles(h: &mut String, r: &Report) {
    let t = &r.inventory.totals;
    let direct = r.packages.direct.len();
    let items = [
        (n(t.files - t.test_files), "files (without tests)"),
        (n(t.lines - t.test_lines), "lines (without tests)"),
        (n(t.test_files), "test files"),
        (n(r.inventory.modules.len()), "modules"),
        (n(direct), "direct packages"),
        (n(t.files_with_parse_errors), "files with parse errors"),
    ];
    h.push_str("<div class=\"tiles\">");
    for (value, label) in items {
        let _ = write!(
            h,
            "<div class=\"tile\"><b>{value}</b><span>{label}</span></div>"
        );
    }
    h.push_str("</div>\n");
}

fn estimate(h: &mut String, r: &Report) {
    let e = &r.estimate;
    h.push_str("<section id=\"estimate\"><h2>Rough migration estimate</h2>\n");
    let _ = writeln!(
        h,
        "<p class=\"muted\">Each file (unit) goes into one bucket, weighted here by lines. {} units, {} lines; tests are left out. Rough heuristic, rules version {}.</p>",
        n(e.units),
        n(e.lines),
        e.rules_version
    );
    h.push_str("<div class=\"stack\" role=\"img\" aria-label=\"Estimate by lines\">");
    for b in e.buckets.iter().filter(|b| b.lines > 0) {
        let _ = write!(
            h,
            "<i class=\"c-{}\" style=\"flex:{} 1 0\" title=\"{}: {}% of lines\"></i>",
            esc(&b.bucket),
            b.lines,
            bucket_label(&b.bucket),
            b.lines_pct
        );
    }
    h.push_str("</div>\n<div class=\"legend\">");
    for b in &e.buckets {
        let _ = write!(
            h,
            "<span><i class=\"dot c-{}\"></i>{} {}%</span>",
            esc(&b.bucket),
            bucket_label(&b.bucket),
            b.lines_pct
        );
    }
    h.push_str("</div>\n<table><thead><tr><th>Bucket</th><th class=\"r\">Units</th><th class=\"r\">% units</th><th class=\"r\">Lines</th><th class=\"r\">% lines</th><th>Meaning</th></tr></thead><tbody>\n");
    for b in &e.buckets {
        let meaning = match b.bucket.as_str() {
            "deterministic" => {
                "Models, migrations, config, routes, simple controllers: generated by rules."
            }
            "partial" => {
                "Needs a human decision first: who may submit (inline validation), which relations to load."
            }
            "llm" => {
                "Business logic, raw SQL, shell calls, dynamic code: translated with LLM help and verified against PHP."
            }
            "no-target" => {
                "Filament, Livewire, MCP servers, translations: no Laravel Rust target today; stays in PHP."
            }
            _ => "",
        };
        let _ = writeln!(
            h,
            "<tr><td class=\"badge\"><i class=\"dot c-{}\"></i>{}</td><td class=\"r\">{}</td><td class=\"r\">{}%</td><td class=\"r\">{}</td><td class=\"r\">{}%</td><td class=\"muted\">{meaning}</td></tr>",
            esc(&b.bucket),
            bucket_label(&b.bucket),
            n(b.units),
            b.units_pct,
            n(b.lines),
            b.lines_pct
        );
    }
    h.push_str("</tbody></table></section>\n");
}

fn layers(h: &mut String, r: &Report) {
    let total: usize = r.inventory.layers.iter().map(|l| l.lines).sum();
    let max = r
        .inventory
        .layers
        .iter()
        .map(|l| l.lines)
        .max()
        .unwrap_or(1)
        .max(1);
    h.push_str("<section id=\"layers\"><h2>Layers</h2>\n<table><thead><tr><th>Layer</th><th class=\"r\">Files</th><th class=\"r\">Lines</th><th class=\"r\">% lines</th><th>Lines</th></tr></thead><tbody>\n");
    for l in &r.inventory.layers {
        let width = l.lines as f64 * 100.0 / max as f64;
        let _ = writeln!(
            h,
            "<tr><td><code>{}</code></td><td class=\"r\">{}</td><td class=\"r\">{}</td><td class=\"r\">{}%</td><td><div class=\"bar\" title=\"{} lines\"><i style=\"width:{width:.1}%\"></i></div></td></tr>",
            esc(&l.layer),
            n(l.files),
            n(l.lines),
            crate::php_facts::pct(l.lines as u64, total as u64),
            n(l.lines)
        );
    }
    h.push_str("</tbody></table></section>\n");
}

fn modules(h: &mut String, r: &Report) {
    if r.inventory.modules.is_empty() {
        return;
    }
    h.push_str("<section id=\"modules\"><h2>Modules</h2>\n<table><thead><tr><th>Module</th><th class=\"r\">Files</th><th class=\"r\">Lines</th><th>Largest layers</th></tr></thead><tbody>\n");
    let mut modules: Vec<_> = r.inventory.modules.iter().collect();
    modules.sort_by(|a, b| b.lines.cmp(&a.lines).then_with(|| a.name.cmp(&b.name)));
    for m in modules {
        let mut layers: Vec<_> = m.layers.iter().collect();
        layers.sort_by_key(|a| std::cmp::Reverse(a.lines));
        let top: Vec<String> = layers
            .iter()
            .take(4)
            .map(|l| format!("{} {}", esc(&l.layer), n(l.lines)))
            .collect();
        let _ = writeln!(
            h,
            "<tr><td>{}</td><td class=\"r\">{}</td><td class=\"r\">{}</td><td class=\"muted\">{}</td></tr>",
            esc(&m.name),
            n(m.files),
            n(m.lines),
            top.join(" · ")
        );
    }
    h.push_str("</tbody></table></section>\n");
}

fn locations(h: &mut String, locations: &[Location]) {
    if locations.is_empty() {
        return;
    }
    let _ = write!(
        h,
        "<details><summary>{} location(s)</summary><table class=\"loc\"><tbody>",
        n(locations.len())
    );
    for l in locations.iter().take(MAX_LOCATIONS) {
        let _ = write!(
            h,
            "<tr><td><code>{}:{}</code></td><td><code>{}</code></td></tr>",
            esc(&l.file),
            l.line,
            esc(&l.kind)
        );
    }
    if locations.len() > MAX_LOCATIONS {
        let _ = write!(
            h,
            "<tr><td colspan=\"2\" class=\"muted\">{} more in audit.json</td></tr>",
            n(locations.len() - MAX_LOCATIONS)
        );
    }
    h.push_str("</tbody></table></details>");
}

fn category_row(h: &mut String, name: &str, why: &str, c: &Category) {
    let kinds: Vec<String> = c
        .by_kind
        .iter()
        .map(|(k, v)| format!("<code>{}</code> {}", esc(k), n(*v)))
        .collect();
    let _ = write!(
        h,
        "<div class=\"cons\"><div class=\"cons-head\"><b>{name}</b><span class=\"cnt\">{}</span></div><div class=\"muted\">{why}</div><div>{}</div>",
        n(c.count),
        kinds.join(", ")
    );
    locations(h, &c.locations);
    h.push_str("</div>\n");
}

fn constructs(h: &mut String, r: &Report) {
    let c = &r.constructs;
    h.push_str("<section id=\"constructs\"><h2>Constructs that need care</h2>\n<div class=\"cons-list\">\n");
    category_row(
        h,
        "Raw SQL",
        "Becomes bound <code>db::query!</code> SQL; check every interpolation.",
        &c.raw_sql,
    );
    category_row(
        h,
        "Processes and shell",
        "Laravel Rust runs argument lists without a shell; quoting and pipes need rework.",
        &c.process,
    );
    category_row(
        h,
        "Dynamic code",
        "<code>eval</code>, variable variables, dynamic names: no static Rust equivalent.",
        &c.dynamic,
    );
    category_row(
        h,
        "Magic methods",
        "<code>__call</code>, <code>__callStatic</code>, <code>__get</code>, <code>__set</code> declared in app code.",
        &c.magic_methods,
    );
    category_row(
        h,
        "Inline validation",
        "Each needs an authorization decision: <code>#[validate(anyone|authenticated|authorize)]</code>. <code>anyone</code> is never the default.",
        &c.inline_validation,
    );

    let fr = &c.form_requests;
    let _ = write!(
        h,
        "<div class=\"cons\"><div class=\"cons-head\"><b>Form requests</b><span class=\"cnt\">{}</span></div><div class=\"muted\">The authorization decision is explicit here; <code>return true</code> still needs a human look.</div><div>authorize returns true: {} · logic: {} · missing: {}</div>",
        n(fr.count),
        n(fr.authorize_true),
        n(fr.authorize_logic),
        n(fr.authorize_missing)
    );
    if !fr.classes.is_empty() {
        let _ = write!(
            h,
            "<details><summary>{} class(es)</summary><table class=\"loc\"><tbody>",
            n(fr.classes.len())
        );
        for f in fr.classes.iter().take(MAX_LOCATIONS) {
            let _ = write!(
                h,
                "<tr><td><code>{}</code><div class=\"muted\"><code>{}:{}</code></div></td><td><code>{}</code></td></tr>",
                esc(&f.class),
                esc(&f.file),
                f.line,
                esc(&f.authorize)
            );
        }
        h.push_str("</tbody></table></details>");
    }
    h.push_str("</div>\n");

    let lz = &c.lazy_loading;
    let _ = write!(
        h,
        "<div class=\"cons\"><div class=\"cons-head\"><b>Lazy loading (estimate)</b><span class=\"cnt\">{}</span></div><div class=\"muted\">Laravel Rust panics on a relation that wasn't loaded. Static guess: reads of a relation name without <code>with</code>/<code>load</code> in the same method.</div><div>{} in loops · {} relation names declared</div>",
        n(lz.count),
        n(lz.in_loops),
        n(lz.relations_found)
    );
    if !lz.locations.is_empty() {
        let _ = write!(
            h,
            "<details><summary>{} location(s)</summary><table class=\"loc\"><tbody>",
            n(lz.locations.len())
        );
        for l in lz.locations.iter().take(MAX_LOCATIONS) {
            let _ = write!(
                h,
                "<tr><td><code>{}:{}</code></td><td><code>{}</code>{}</td></tr>",
                esc(&l.file),
                l.line,
                esc(&l.relation),
                if l.in_loop { " (in a loop)" } else { "" }
            );
        }
        if lz.locations.len() > MAX_LOCATIONS {
            let _ = write!(
                h,
                "<tr><td colspan=\"2\" class=\"muted\">{} more in audit.json</td></tr>",
                n(lz.locations.len() - MAX_LOCATIONS)
            );
        }
        h.push_str("</tbody></table></details>");
    }
    h.push_str("</div>\n");

    category_row(
        h,
        "Global scopes",
        "No documented Laravel Rust equivalent: every query needs the filter explicitly. A forgotten tenant scope leaks data.",
        &c.global_scopes,
    );
    category_row(
        h,
        "Soft deletes",
        "Laravel Rust has the <code>soft_deletes()</code> column but no query-level soft delete: filter <code>deleted_at</code> explicitly.",
        &c.soft_deletes,
    );
    category_row(
        h,
        "Morph relations and columns",
        "Morph type values must match between the two apps while they share a database.",
        &c.morph,
    );
    h.push_str("</div>\n");

    for (title, info) in [
        ("Facades and aliases (for information)", &c.facades),
        ("Container calls (for information)", &c.container),
    ] {
        let _ = write!(h, "<h3>{title}: {}</h3>", n(info.count));
        if info.by_name.is_empty() {
            h.push_str("<p class=\"muted\">None.</p>");
            continue;
        }
        let mut names: Vec<_> = info.by_name.iter().collect();
        names.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
        let list: Vec<String> = names
            .iter()
            .map(|(k, v)| format!("<code>{}</code> {}", esc(k), n(**v)))
            .collect();
        let _ = write!(h, "<p>{}</p>", list.join(" · "));
    }
    h.push_str("</section>\n");
}

fn candidate(c: &CrateCandidate) -> String {
    let date = c.updated_at.get(0..10).unwrap_or(&c.updated_at);
    format!(
        "<li><a href=\"{}\"><code>{}</code></a> {} · {} downloads · updated {}{}</li>",
        esc(&c.url),
        esc(&c.name),
        esc(&c.version),
        num(c.downloads),
        esc(date),
        c.description
            .as_deref()
            .map(|d| format!(" · {}", esc(d)))
            .unwrap_or_default()
    )
}

fn package_row(h: &mut String, p: &Package) {
    let _ = write!(
        h,
        "<tr><td><code>{}</code>{}</td><td class=\"badge\"><code>{}</code></td><td class=\"badge\"><i class=\"dot c-{}\"></i>{}</td><td>{}",
        esc(&p.name),
        if p.dev {
            " <span class=\"muted\">(dev)</span>"
        } else {
            ""
        },
        esc(&p.version),
        esc(&p.category),
        category_label(&p.category),
        p.note.as_deref().map(esc).unwrap_or_default()
    );
    if !p.crates.is_empty() {
        let crates: Vec<String> = p
            .crates
            .iter()
            .map(|c| format!("<code>{}</code>", esc(c)))
            .collect();
        let _ = write!(
            h,
            "<div class=\"muted\">Crates: {}</div>",
            crates.join(", ")
        );
    }
    if !p.candidates.is_empty() {
        let _ = write!(
            h,
            "<div class=\"muted\">crates.io candidates for “{}”:</div><ul class=\"cands\">",
            esc(p.query.as_deref().unwrap_or(""))
        );
        for c in &p.candidates {
            h.push_str(&candidate(c));
        }
        h.push_str("</ul>");
    }
    if !p.via.is_empty() {
        let via: Vec<String> = p
            .via
            .iter()
            .map(|v| format!("<code>{}</code>", esc(v)))
            .collect();
        let _ = write!(h, "<div class=\"muted\">via {}</div>", via.join(", "));
    }
    h.push_str("</td></tr>\n");
}

fn packages(h: &mut String, r: &Report) {
    let p = &r.packages;
    h.push_str("<section id=\"packages\"><h2>Packages</h2>\n");
    if !p.lock_found {
        h.push_str(
            "<p class=\"muted\">No composer.lock found: packages were not mapped.</p></section>\n",
        );
        return;
    }
    h.push_str("<div class=\"legend\">");
    let order = ["builtin", "crate", "bridge", "gap", "dev-tooling"];
    let mut summary: Vec<(&String, &usize)> = p.summary.iter().collect();
    summary.sort_by_key(|(category, _)| order.iter().position(|o| o == category).unwrap_or(9));
    for (category, count) in summary {
        let _ = write!(
            h,
            "<span><i class=\"dot c-{}\"></i>{}: {}</span>",
            esc(category),
            category_label(category),
            n(*count)
        );
    }
    h.push_str("</div>\n<p class=\"muted\">Direct dependencies (composer.json). The seed table holds only built-in features and certain mappings; everything else comes from crates.io search, as candidates.</p>\n");
    h.push_str("<table><thead><tr><th>Package</th><th>Version</th><th>Category</th><th>Notes</th></tr></thead><tbody>\n");
    let order = ["gap", "bridge", "crate", "builtin", "dev-tooling"];
    let mut direct: Vec<&Package> = p.direct.iter().collect();
    direct.sort_by_key(|p| {
        (
            order.iter().position(|o| *o == p.category).unwrap_or(9),
            p.name.clone(),
        )
    });
    for package in direct {
        package_row(h, package);
    }
    h.push_str("</tbody></table>\n");
    let _ = writeln!(
        h,
        "<details><summary>{} transitive package(s)</summary><table><thead><tr><th>Package</th><th>Version</th><th>Category</th><th>Notes</th></tr></thead><tbody>",
        n(p.transitive_count)
    );
    for package in &p.transitive {
        package_row(h, package);
    }
    h.push_str("</tbody></table></details></section>\n");
}

fn php_facts(h: &mut String, r: &Report) {
    h.push_str("<section id=\"php-facts\"><h2>PHP facts (types, routes, models)</h2>\n");
    let summary: &Summary = match &r.php_facts {
        PhpFacts::NotCollected { how_to_collect } => {
            let _ = writeln!(h, "<p>{}</p></section>", esc(how_to_collect));
            return;
        }
        PhpFacts::Collected(summary) => summary,
    };
    let _ = writeln!(
        h,
        "<p class=\"muted\">From php-facts.json ({}, generated {}).</p>",
        esc(summary.schema.as_deref().unwrap_or("no schema")),
        esc(summary
            .generated_at
            .as_deref()
            .unwrap_or("at an unknown time"))
    );
    match &summary.types {
        Some(t) => {
            let _ = write!(
                h,
                "<h3>Types: {}% <code>mixed</code></h3><p>Parameters {} of {} mixed · returns {} of {} · properties {} of {} · {} functions.</p>",
                t.mixed_pct,
                n(t.params_mixed as usize),
                n(t.params as usize),
                n(t.returns_mixed as usize),
                n(t.returns as usize),
                n(t.properties_mixed as usize),
                n(t.properties as usize),
                n(t.functions as usize)
            );
            if !t.worst_files.is_empty() {
                h.push_str("<table><thead><tr><th>File</th><th class=\"r\">mixed</th><th class=\"r\">of</th><th class=\"r\">%</th></tr></thead><tbody>");
                for f in &t.worst_files {
                    let _ = write!(
                        h,
                        "<tr><td><code>{}</code></td><td class=\"r\">{}</td><td class=\"r\">{}</td><td class=\"r\">{}%</td></tr>",
                        esc(&f.path),
                        n(f.mixed as usize),
                        n(f.total as usize),
                        f.mixed_pct
                    );
                }
                h.push_str("</tbody></table>");
            }
        }
        None => h.push_str("<h3>Types</h3><p class=\"muted\">Not in the file.</p>"),
    }
    match &summary.routes {
        Some(routes) => {
            let _ = write!(
                h,
                "<h3>Routes: {} of {} without authentication middleware</h3><p class=\"muted\">Candidates for <code>anyone</code>: a human decides each one. <code>anyone</code> is never a default.</p>",
                n(routes.without_auth),
                n(routes.total)
            );
            if !routes.anyone_candidates.is_empty() {
                h.push_str("<details><summary>Routes</summary><table><thead><tr><th>Method</th><th>URI</th><th>Name / action</th><th>Middleware</th></tr></thead><tbody>");
                for route in routes.anyone_candidates.iter().take(MAX_LOCATIONS) {
                    let _ = write!(
                        h,
                        "<tr><td><code>{}</code></td><td><code>{}</code></td><td><code>{}</code></td><td><code>{}</code></td></tr>",
                        esc(&route.method),
                        esc(&route.uri),
                        esc(route
                            .name
                            .as_deref()
                            .or(route.action.as_deref())
                            .unwrap_or("")),
                        esc(&route.middleware.join(", "))
                    );
                }
                h.push_str("</tbody></table></details>");
            }
        }
        None => h.push_str("<h3>Routes</h3><p class=\"muted\">Not in the file.</p>"),
    }
    match &summary.models {
        Some(models) => {
            let types: Vec<String> = models
                .relations_by_type
                .iter()
                .map(|(k, v)| format!("<code>{}</code> {}", esc(k), n(*v)))
                .collect();
            let _ = write!(
                h,
                "<h3>Models: {} with {} relations</h3><p>{}</p>",
                n(models.count),
                n(models.relations),
                types.join(" · ")
            );
        }
        None => h.push_str("<h3>Models</h3><p class=\"muted\">Not in the file.</p>"),
    }
    match &summary.lazy_loading {
        Some(lazy) if lazy.recorded => {
            let _ = write!(
                h,
                "<h3>Recorded lazy loading: {} relation(s)</h3>",
                n(lazy.violations.len())
            );
            if !lazy.violations.is_empty() {
                h.push_str("<table><thead><tr><th>Model</th><th>Relation</th><th class=\"r\">Count</th></tr></thead><tbody>");
                for v in &lazy.violations {
                    let _ = write!(
                        h,
                        "<tr><td><code>{}</code></td><td><code>{}</code></td><td class=\"r\">{}</td></tr>",
                        esc(&v.model),
                        esc(&v.relation),
                        n(v.count as usize)
                    );
                }
                h.push_str("</tbody></table>");
            }
        }
        _ => h.push_str("<h3>Recorded lazy loading</h3><p class=\"muted\">Not recorded.</p>"),
    }
    if !summary.errors.is_empty() {
        h.push_str("<h3>Collection errors</h3><ul>");
        for e in &summary.errors {
            let _ = write!(
                h,
                "<li><code>{}</code>: {}</li>",
                esc(&e.stage),
                esc(&short(&e.message, 300))
            );
        }
        h.push_str(
            "</ul><p class=\"muted\">Messages are shortened; php-facts.json has them in full.</p>",
        );
    }
    h.push_str("</section>\n");
}

fn problems(h: &mut String, r: &Report) {
    if r.parse_errors.is_empty() && r.warnings.is_empty() {
        return;
    }
    h.push_str("<section id=\"problems\"><h2>Warnings and parse errors</h2>\n");
    if !r.warnings.is_empty() {
        h.push_str("<ul>");
        for w in &r.warnings {
            let _ = write!(h, "<li>{}</li>", esc(w));
        }
        h.push_str("</ul>");
    }
    if !r.parse_errors.is_empty() {
        let _ = write!(
            h,
            "<details><summary>{} file(s) with parse errors (counted, partly scanned)</summary><table><tbody>",
            n(r.parse_errors.len())
        );
        for e in r.parse_errors.iter().take(MAX_LOCATIONS) {
            let _ = write!(
                h,
                "<tr><td><code>{}</code></td><td class=\"r\">{}</td><td><code>{}</code></td></tr>",
                esc(&e.file),
                n(e.errors),
                esc(&e.first)
            );
        }
        h.push_str("</tbody></table></details>");
    }
    h.push_str("</section>\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup() {
        assert_eq!(
            esc(r#"<a href="x">'&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
        );
    }

    #[test]
    fn shortens_tool_output() {
        assert_eq!(short("a\n   b\tc", 10), "a b c");
        assert_eq!(short("abcdef", 3), "abc…");
        assert_eq!(
            short("\u{1b}[2m+7 vendor frames\u{1b}[22m\n8", 40),
            "+7 vendor frames 8"
        );
    }

    #[test]
    fn formats_numbers() {
        assert_eq!(num(0u64), "0");
        assert_eq!(num(999u64), "999");
        assert_eq!(num(1000u64), "1,000");
        assert_eq!(num(1234567u64), "1,234,567");
    }
}
