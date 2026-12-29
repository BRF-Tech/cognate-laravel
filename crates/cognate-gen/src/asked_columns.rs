//! The columns any PHP code of the app may compare or sort by (`untraced.rs`). PHP and this app
//! work on the same rows at the same time: a command or a job that asks for the rows used since an
//! hour ago meets a time PHP alone would not have written yet.
//!
//! The source's own words are read, not what the generator translates: a place that isn't known to
//! only write the column, cast it or show it counts, and so does a query whose column or SQL is
//! computed. Another program's queries aren't seen, nor a package's.

use crate::facts::Facts;

/// A word of PHP source.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Word {
    /// A name, a keyword or a number.
    Name(String),
    /// `$name`.
    Var(String),
    /// A string's text, and whether PHP puts values in it.
    Text(String, bool),
    /// Anything else, one operator each.
    Mark(&'static str),
}

/// The operators the rules below tell apart. Longer ones first.
const MARKS: [&str; 15] = [
    "?->", "=>", "->", "::", "#[", "(", ")", "[", "]", "{", "}", ",", ";", ":", "=",
];

/// The words of a PHP file, without its comments.
fn words(source: &str) -> Vec<Word> {
    let mut out = Vec::new();
    let mut rest = source;
    let name = |s: &str| {
        s.find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(s.len())
    };
    while let Some(c) = rest.chars().next() {
        if c.is_whitespace() {
            rest = &rest[c.len_utf8()..];
        } else if rest.starts_with("//") || rest.starts_with('#') && !rest.starts_with("#[") {
            rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
        } else if rest.starts_with("/*") {
            rest = &rest[rest.find("*/").map_or(rest.len(), |at| at + 2)..];
        } else if let Some(after) = rest.strip_prefix("<<<") {
            let after = after.trim_start_matches([' ', '\t']);
            let raw = after.starts_with('\'');
            let label = after.trim_start_matches(['\'', '"']);
            let label = &label[..name(label)];
            let body = after.find('\n').map_or("", |at| &after[at..]);
            let end = body
                .match_indices(label)
                .find(|(at, _)| {
                    let line = body[..*at].rfind('\n').map_or(0, |n| n + 1);
                    body[line..*at].trim().is_empty() && name(&body[*at..]) == label.len()
                })
                .map(|(at, _)| at)
                .filter(|_| !label.is_empty());
            let text = &body[..end.unwrap_or(body.len())];
            out.push(Word::Text(text.to_owned(), !raw && text.contains('$')));
            rest = end.map_or("", |at| &body[at + label.len()..]);
        } else if matches!(c, '\'' | '"' | '`') {
            let mut end = rest.len();
            let mut skip = false;
            for (at, d) in rest.char_indices().skip(1) {
                if skip {
                    skip = false;
                } else if d == '\\' {
                    skip = true;
                } else if d == c {
                    end = at;
                    break;
                }
            }
            let text = &rest[1..end];
            out.push(Word::Text(text.to_owned(), c != '\'' && text.contains('$')));
            rest = rest.get(end + 1..).unwrap_or_default();
        } else if c == '$' && name(&rest[1..]) > 0 {
            let end = 1 + name(&rest[1..]);
            out.push(Word::Var(rest[1..end].to_owned()));
            rest = &rest[end..];
        } else if name(rest) > 0 {
            let end = name(rest);
            out.push(Word::Name(rest[..end].to_owned()));
            rest = &rest[end..];
        } else if let Some(mark) = MARKS.iter().find(|m| rest.starts_with(**m)) {
            out.push(Word::Mark(mark));
            rest = &rest[mark.len()..];
        } else {
            out.push(Word::Mark(""));
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// The app's PHP, to ask of its columns.
pub(crate) struct Source {
    files: Vec<Vec<Word>>,
    /// The text of each Blade view.
    views: Vec<String>,
    /// A query somewhere compares or sorts by a column, or runs SQL, that isn't in the source.
    computed: bool,
    /// Every column of a Filament table may have been made sortable at once.
    columns_configured: bool,
}

impl Source {
    pub(crate) fn of(facts: &Facts) -> Self {
        let mut names = facts.app_php_files();
        let config = std::fs::read_dir(facts.app_dir.join("config"));
        for entry in config.into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".php") {
                names.push(format!("config/{name}"));
            }
        }
        let mut files = Vec::new();
        let mut views = Vec::new();
        let mut unread = false;
        for name in names {
            match std::fs::read(facts.app_dir.join(&name)) {
                Ok(text) => {
                    let text = String::from_utf8_lossy(&text).into_owned();
                    if name.ends_with(".blade.php") {
                        views.push(text);
                    } else {
                        files.push(words(&text));
                    }
                }
                Err(_) => unread = true,
            }
        }
        Self::new(files, views, unread)
    }

    fn new(files: Vec<Vec<Word>>, views: Vec<String>, unread: bool) -> Self {
        let computed = unread || files.iter().any(|f| computed(f));
        let columns_configured = files
            .iter()
            .flatten()
            .any(|w| matches!(w, Word::Name(n) if n == "configureUsing"));
        Self {
            files,
            views,
            computed,
            columns_configured,
        }
    }

    /// Whether any of the code may compare or sort by `column`.
    pub(crate) fn asks(&self, column: &str) -> bool {
        self.computed
            || self.files.iter().any(|f| self.asked_in(f, column))
            || self.views.iter().any(|v| asked_in_view(v, column))
    }

    fn asked_in(&self, words: &[Word], column: &str) -> bool {
        // `whereSeenAt()`, `getSeenAtAttribute()`, `$appends = ['seenAt']`.
        let joined: String = column.split('_').collect();
        let own_const = column == "updated_at";
        words.iter().enumerate().any(|(at, w)| match w {
            Word::Name(n) if own_const && n == "UPDATED_AT" => {
                before(words, at) == Some(&Word::Mark("::"))
            }
            Word::Name(n) => {
                if n == column {
                    let member = matches!(before(words, at), Some(Word::Mark("->" | "?->")));
                    !(member && shown(words, at))
                } else {
                    column.contains('_') && n.to_lowercase().contains(&joined)
                }
            }
            Word::Text(t, _) if t == column => !self.harmless(words, at),
            Word::Text(t, _) => {
                has_word(t, column) && !translation(words, at)
                    || column.contains('_') && t.to_lowercase() == joined
            }
            _ => false,
        })
    }

    /// Whether the column's name at `at` is only where it is written, cast, listed or shown.
    fn harmless(&self, words: &[Word], at: usize) -> bool {
        if matches!(words.get(at + 1), Some(Word::Mark("=>"))) {
            return held(words, at);
        }
        let Some(open) = opener(words, at) else {
            return false;
        };
        if words[open] == Word::Mark("[") {
            return property(words, open).is_some_and(|p| {
                ["fillable", "hidden", "visible", "guarded", "dates"].contains(&p)
            });
        }
        let made = matches!(
            words.get(open.wrapping_sub(3)..open),
            Some([Word::Name(class), Word::Mark("::"), Word::Name(make)])
                if make == "make" && (class == "TextColumn" || class == "TextEntry")
        );
        made && at == open + 1 && !self.columns_configured && only_shown(words, open)
    }
}

fn before(words: &[Word], at: usize) -> Option<&Word> {
    words.get(at.checked_sub(1)?)
}

/// The bracket `at` is directly inside.
fn opener(words: &[Word], at: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for i in (0..at).rev() {
        match words[i] {
            Word::Mark(")" | "]" | "}") => depth += 1,
            Word::Mark("(" | "[" | "{" | "#[") if depth > 0 => depth -= 1,
            Word::Mark("(" | "[") => return Some(i),
            Word::Mark("{" | "#[") => return None,
            _ => {}
        }
    }
    None
}

/// The bracket that ends the one at `open`.
fn closer(words: &[Word], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (i, w) in words.iter().enumerate().skip(open) {
        match w {
            Word::Mark("(" | "[" | "{" | "#[") => depth += 1,
            Word::Mark(")" | "]" | "}") => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The property or variable the array at `open` is given to.
fn property(words: &[Word], open: usize) -> Option<&str> {
    match words.get(open.checked_sub(2)?..open)? {
        [Word::Var(name), Word::Mark("=")] => Some(name.as_str()),
        _ => None,
    }
}

/// Whether the array the key or the value at `at` is in only writes, casts or answers what it holds.
fn held(words: &[Word], at: usize) -> bool {
    let mut at = at;
    loop {
        let Some(open) = opener(words, at).filter(|&o| words[o] == Word::Mark("[")) else {
            return false;
        };
        match before(words, open) {
            // An array in an array.
            Some(Word::Mark("=>" | "[" | ",")) => at = open,
            Some(Word::Mark("=")) => {
                return property(words, open).is_some_and(|p| p == "casts");
            }
            Some(Word::Name(n)) if n == "return" => {
                let named = words[..open].windows(2).rev().find_map(|w| match w {
                    [Word::Name(f), Word::Name(name)] if f == "function" => Some(name),
                    _ => None,
                });
                return named.is_some_and(|n| n == "casts" || n == "toArray");
            }
            Some(Word::Mark("(")) => {
                let writes = [
                    "forceFill",
                    "fill",
                    "create",
                    "forceCreate",
                    "update",
                    "insert",
                    "json",
                ];
                return matches!(
                    open.checked_sub(2).and_then(|i| words.get(i)),
                    Some(Word::Name(n)) if writes.contains(&n.as_str())
                );
            }
            _ => return false,
        }
    }
}

/// Whether the property read that ends at `at` is an answer's value, as it is or as a date's text.
fn shown(words: &[Word], at: usize) -> bool {
    let mut start = at;
    while matches!(
        words.get(start.wrapping_sub(1)),
        Some(Word::Mark("->" | "?->"))
    ) {
        start = start.saturating_sub(2);
    }
    if !matches!(words.get(start), Some(Word::Var(_)))
        || !matches!(before(words, start), Some(Word::Mark("=>")))
        || !held(words, start)
    {
        return false;
    }
    let mut next = at + 1;
    loop {
        match (words.get(next), words.get(next + 1), words.get(next + 2)) {
            (Some(Word::Mark("," | "]")), ..) => return true,
            (Some(Word::Mark("->" | "?->")), Some(Word::Name(n)), Some(Word::Mark("(")))
                if [
                    "format",
                    "toIso8601String",
                    "toISOString",
                    "toJSON",
                    "toDateString",
                    "toDateTimeString",
                    "diffForHumans",
                ]
                .contains(&n.as_str()) =>
            {
                let Some(end) = closer(words, next + 2) else {
                    return false;
                };
                next = end + 1;
            }
            _ => return false,
        }
    }
}

/// Whether the column a Filament table makes at `open` is shown and nothing else.
fn only_shown(words: &[Word], open: usize) -> bool {
    let known = [
        "label",
        "dateTime",
        "date",
        "time",
        "since",
        "timezone",
        "placeholder",
        "toggleable",
        "wrap",
        "alignStart",
        "alignCenter",
        "alignEnd",
    ];
    let Some(mut at) = closer(words, open) else {
        return false;
    };
    loop {
        match (words.get(at + 1), words.get(at + 2), words.get(at + 3)) {
            (Some(Word::Mark("," | "]" | ";" | ")")), ..) => return true,
            (Some(Word::Mark("->")), Some(Word::Name(n)), Some(Word::Mark("(")))
                if known.contains(&n.as_str()) =>
            {
                let Some(end) = closer(words, at + 3) else {
                    return false;
                };
                let computes = words[at + 3..end].iter().any(|w| match w {
                    Word::Var(_) => true,
                    Word::Name(n) => n == "fn" || n == "function",
                    _ => false,
                });
                if computes {
                    return false;
                }
                at = end;
            }
            _ => return false,
        }
    }
}

/// Whether the text at `at` is the key of a translation.
fn translation(words: &[Word], at: usize) -> bool {
    matches!(
        words.get(at.wrapping_sub(2)..at),
        Some([Word::Name(f), Word::Mark("(")]) if f == "__" || f == "trans" || f == "trans_choice"
    )
}

/// Whether `text` has `column` as a word of its own.
fn has_word(text: &str, column: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(column)
        .any(|(at, _)| !text[..at].ends_with(part) && !text[at + column.len()..].starts_with(part))
}

/// Whether a view does more with the column than print it.
fn asked_in_view(view: &str, column: &str) -> bool {
    let joined: String = column.split('_').collect();
    if column.contains('_') && view.to_lowercase().contains(&joined) {
        return true;
    }
    let mut left = String::new();
    let mut rest = view;
    while let Some(at) = rest.find("{{") {
        left.push_str(&rest[..at]);
        let inside = &rest[at + 2..];
        let end = inside.find("}}").unwrap_or(inside.len());
        let echo = inside[..end].replace("?->", "").replace("->", "");
        if echo.contains(['?', '<', '>', '=', '&', '|', '!']) {
            left.push_str(&inside[..end]);
        }
        rest = inside.get(end + 2..).unwrap_or_default();
    }
    left.push_str(rest);
    has_word(&left, column)
}

/// Whether a query compares or sorts by a column the source doesn't name, or runs SQL it computes.
fn computed(words: &[Word]) -> bool {
    let takes_column = |n: &str| {
        let n = n.to_lowercase();
        let keys = ["wherekey", "wherekeynot", "wherehas", "whererelation"];
        (n.starts_with("where") || n.starts_with("orwhere")) && !keys.contains(&n.as_str())
            || n.starts_with("orderby")
            || n.starts_with("having")
            || [
                "latest",
                "oldest",
                "reorder",
                "defaultsort",
                "firstwhere",
                "prunable",
            ]
            .contains(&n.as_str())
    };
    let runs_sql = |n: &str| {
        let own = [
            "raw",
            "select",
            "selectOne",
            "statement",
            "affectingStatement",
            "unprepared",
            "cursor",
            "scalar",
        ];
        n.ends_with("Raw") || own.contains(&n)
    };
    // `DB::update($sql)`: a model's `update($values)` has no SQL.
    let changes = |at: usize, n: &str| {
        ["insert", "update", "delete"].contains(&n)
            && matches!(before(words, at), Some(Word::Name(on)) if on == "DB")
    };
    words.windows(4).enumerate().any(|(at, w)| {
        let [
            Word::Mark("->" | "?->" | "::"),
            Word::Name(name),
            Word::Mark("("),
            first,
        ] = w
        else {
            return false;
        };
        if !(takes_column(name) || runs_sql(name) || changes(at, name)) {
            return false;
        }
        match first {
            Word::Text(_, values) => *values,
            Word::Mark("[" | ")") => false,
            // `where(fn ($q) => …)`: what it does is read by itself.
            Word::Name(n) => !["fn", "function", "static"].contains(&n.as_str()),
            _ => true,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(code: &str) -> bool {
        let model = "<?php class Key extends Model { protected $fillable = ['hash', 'seen_at'];\n protected function casts(): array { return ['seen_at' => 'datetime']; } }";
        let files = vec![words(model), words(&format!("<?php\n{code}"))];
        Source::new(files, Vec::new(), false).asks("seen_at")
    }

    #[test]
    fn a_column_that_is_only_written_or_shown_isnt_asked_of() {
        for code in [
            "",
            "$key->forceFill(['seen_at' => now()])->saveQuietly();",
            "// where('seen_at', 1)\n/* $key->seen_at > 1 */ # seen_at",
            "TextColumn::make('seen_at')->label(__('keys.seen_at'))->dateTime('Y-m-d H:i')->placeholder('-'),",
            "[TextColumn::make('seen_at')->toggleable(isToggledHiddenByDefault: true)];",
            "return response()->json(['id' => 1, 'seen_at' => $key->seen_at?->toIso8601String()]);",
            "class R { public function toArray($r) { return ['data' => ['seen_at' => $this->seen_at]]; } }",
            "Key::where('hash', $hash)->first();",
            "Key::whereKey($id)->where(fn ($q) => $q->where('hash', 1))->latest()->get();",
            "Key::where('last_seen_at', '>', 1)->get();",
        ] {
            assert!(!asks(code), "{code}");
        }
    }

    #[test]
    fn a_column_in_a_condition_an_order_or_unknown_code_is() {
        for code in [
            "Key::where('seen_at', '>', $since)->update(['active' => false]);",
            "Key::where(['seen_at' => $at])->get();",
            "Key::where([['seen_at', '>', $at]])->get();",
            "Key::updateOrCreate(['seen_at' => $at], []);",
            "Key::whereSeenAt($at)->get();",
            "Key::orderBy('seen_at')->get();",
            "class Key { public function scopeStale($q) { return $q->whereNull('seen_at'); } }",
            "DB::update('update keys set active = 0 where seen_at < ?', [$at]);",
            "DB::statement(<<<'SQL'\n    delete from keys\n    where seen_at < now()\n    SQL);",
            "if ($key->seen_at->isPast()) { $key->delete(); }",
            "$keys->sortBy('seen_at');",
            "TextColumn::make('seen_at')->sortable(),",
            "TextColumn::make('seen_at')->color(fn ($state) => $state ? 'a' : 'b'),",
            "TextColumn::configureUsing(fn ($c) => $c->sortable()); [TextColumn::make('seen_at')];",
            "const COLUMN = 'seen_at';",
            "Key::orderBy($sort)->get();",
            "Key::whereRaw($sql)->get();",
            "DB::select(\"select * from {$table}\");",
            "DB::connection('log')->statement($sql);",
            "DB::update($sql);",
        ] {
            assert!(asks(code), "{code}");
        }
    }

    #[test]
    fn a_view_may_print_a_column() {
        let asks =
            |view: &str| Source::new(Vec::new(), vec![view.to_owned()], false).asks("seen_at");
        assert!(!asks("<p>{{ $key->seen_at }}</p>"));
        assert!(!asks("<p>{{ $key->seen_at?->format('d.m.Y') }}</p>"));
        assert!(asks("@if ($key->seen_at) <p>used</p> @endif"));
        assert!(asks("<p>{{ $key->seen_at > $since ? 'new' : 'old' }}</p>"));
    }

    #[test]
    fn the_stamp_constant_names_updated_at() {
        let asks =
            |code: &str| Source::new(vec![words(code)], Vec::new(), false).asks("updated_at");
        assert!(!asks("class Log { public const UPDATED_AT = null; }"));
        assert!(asks("Key::orderBy(Key::UPDATED_AT)->get();"));
        assert!(asks("Key::latest(Key::UPDATED_AT)->get();"));
    }
}
