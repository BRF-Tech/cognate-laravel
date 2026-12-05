//! Database states: the snapshots the recorder writes, the dumps the harness takes after a
//! replayed request, and the per-table difference between two states.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

use crate::{Error, Result, io_error};

/// A foreign key column: `column` references `table.to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKey {
    pub column: String,
    pub table: String,
    pub to: String,
}

#[derive(Debug, Clone, Default)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    /// Primary key columns, when known (dumps taken by the harness know them).
    pub primary_key: Vec<String>,
    pub foreign_keys: Vec<ForeignKey>,
}

impl Table {
    pub fn row_map(&self, row: &[Value]) -> BTreeMap<String, Value> {
        self.columns
            .iter()
            .cloned()
            .zip(row.iter().cloned())
            .collect()
    }
}

/// Every table's rows (and, for PostgreSQL, the sequences' last values).
#[derive(Debug, Clone, Default)]
pub struct DbState {
    pub tables: BTreeMap<String, Table>,
    pub sequences: BTreeMap<String, Option<i64>>,
}

/// A schema statement of a SQLite snapshot.
#[derive(Debug, Clone)]
pub struct DdlItem {
    pub kind: String,
    pub name: String,
    pub sql: String,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub driver: String,
    /// The driver isn't supported; requests replay without a database reset.
    pub unsupported: bool,
    /// SQLite: the schema statements, tables first.
    pub ddl: Vec<DdlItem>,
    /// PostgreSQL: the content hash of the `pg_dump --schema-only` file under `ddl/`.
    pub pg_ddl: Option<String>,
    pub pg_ddl_error: Option<String>,
    pub state: DbState,
}

impl Snapshot {
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path).map_err(|e| io_error("can't read", path, e))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| Error::Recording(format!("{}: {e}", path.display())))?;
        Ok(Self::from_json(&value))
    }

    pub fn from_json(value: &Value) -> Self {
        let driver = value
            .get("driver")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let mut snapshot = Snapshot {
            unsupported: value.get("unsupported") == Some(&Value::Bool(true)),
            pg_ddl: value.get("ddl").and_then(Value::as_str).map(str::to_owned),
            pg_ddl_error: value
                .get("ddl_error")
                .and_then(Value::as_str)
                .map(str::to_owned),
            ..Snapshot::default()
        };
        if let Some(items) = value.get("ddl").and_then(Value::as_array) {
            for item in items {
                let field = |k: &str| item.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
                snapshot.ddl.push(DdlItem {
                    kind: field("type"),
                    name: field("name"),
                    sql: field("sql"),
                });
            }
        }
        if let Some(tables) = value.get("tables").and_then(Value::as_object) {
            for (name, table) in tables {
                snapshot
                    .state
                    .tables
                    .insert(name.clone(), table_from_json(table));
            }
        }
        if let Some(sequences) = value.get("sequences").and_then(Value::as_object) {
            for (name, last) in sequences {
                snapshot.state.sequences.insert(name.clone(), last.as_i64());
            }
        }
        snapshot.driver = driver;
        snapshot
    }
}

/// `{"columns": [...], "rows": [[...]] | [{...}]}`; object rows (PostgreSQL `json_agg`) are
/// laid out by the column list.
pub fn table_from_json(table: &Value) -> Table {
    let columns: Vec<String> = table
        .get("columns")
        .and_then(Value::as_array)
        .map(|c| {
            c.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut rows = Vec::new();
    for row in table
        .get("rows")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        match row {
            Value::Array(values) => rows.push(values.clone()),
            Value::Object(object) => rows.push(
                columns
                    .iter()
                    .map(|c| object.get(c).cloned().unwrap_or(Value::Null))
                    .collect(),
            ),
            _ => {}
        }
    }
    Table {
        columns,
        rows,
        ..Table::default()
    }
}

/// The rows a request changed in one table. Inserted rows are listed in insertion order
/// (by integer primary key, else table order); deleted and updated rows are keyed by their
/// primary key (`id=5`), or by position (`#0`) in a table without one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableChanges {
    pub inserted: Vec<BTreeMap<String, Value>>,
    pub deleted: BTreeMap<String, BTreeMap<String, Value>>,
    /// key => column => (before, after)
    pub updated: BTreeMap<String, BTreeMap<String, (Value, Value)>>,
    /// The table has no key; inserted rows are in canonical (sorted) order.
    pub keyless: bool,
}

impl TableChanges {
    pub fn is_empty(&self) -> bool {
        self.inserted.is_empty() && self.deleted.is_empty() && self.updated.is_empty()
    }
}

/// table => changes; tables without changes are left out.
pub type DbChanges = BTreeMap<String, TableChanges>;

/// The key columns of a table: its primary key, else an `id` column, else none.
pub fn key_columns(after: Option<&Table>, before: Option<&Table>) -> Vec<String> {
    for table in [after, before].into_iter().flatten() {
        if !table.primary_key.is_empty() {
            return table.primary_key.clone();
        }
    }
    for table in [after, before].into_iter().flatten() {
        if table.columns.iter().any(|c| c == "id") {
            return vec!["id".to_owned()];
        }
    }
    Vec::new()
}

pub fn row_key(row: &BTreeMap<String, Value>, key: &[String]) -> String {
    key.iter()
        .map(|c| {
            let v = row.get(c).cloned().unwrap_or(Value::Null);
            let text = match v {
                Value::String(s) => s,
                other => other.to_string(),
            };
            format!("{c}={}", text.replace('/', "~1"))
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Rows inserted, deleted and updated between two states, per table.
pub fn diff_states(before: &DbState, after: &DbState) -> DbChanges {
    let names: BTreeSet<&String> = before.tables.keys().chain(after.tables.keys()).collect();
    let mut changes = DbChanges::new();
    let empty = Table::default();
    for name in names {
        let b = before.tables.get(name);
        let a = after.tables.get(name);
        let key = key_columns(a, b);
        let bt = b.unwrap_or(&empty);
        let at = a.unwrap_or(&empty);
        let table = if key.is_empty() {
            diff_keyless(bt, at)
        } else {
            diff_keyed(bt, at, &key)
        };
        if !table.is_empty() {
            changes.insert(name.clone(), table);
        }
    }
    changes
}

fn diff_keyed(before: &Table, after: &Table, key: &[String]) -> TableChanges {
    let b: BTreeMap<String, BTreeMap<String, Value>> = before
        .rows
        .iter()
        .map(|r| {
            let m = before.row_map(r);
            (row_key(&m, key), m)
        })
        .collect();
    let mut out = TableChanges::default();
    let mut seen = BTreeSet::new();
    for r in &after.rows {
        let row = after.row_map(r);
        let k = row_key(&row, key);
        seen.insert(k.clone());
        match b.get(&k) {
            None => out.inserted.push(row),
            Some(old) => {
                let mut cols = BTreeMap::new();
                for c in old.keys().chain(row.keys()).collect::<BTreeSet<_>>() {
                    let ov = old.get(c).cloned().unwrap_or(Value::Null);
                    let nv = row.get(c).cloned().unwrap_or(Value::Null);
                    if ov != nv {
                        cols.insert(c.clone(), (ov, nv));
                    }
                }
                if !cols.is_empty() {
                    out.updated.insert(k, cols);
                }
            }
        }
    }
    if key.len() == 1
        && out
            .inserted
            .iter()
            .all(|r| r.get(&key[0]).is_some_and(Value::is_i64))
    {
        out.inserted
            .sort_by_key(|r| r.get(&key[0]).and_then(Value::as_i64).unwrap_or(0));
    }
    for (k, row) in b {
        if !seen.contains(&k) {
            out.deleted.insert(k, row);
        }
    }
    out
}

/// Without a key, rows are compared as a multiset; changes are numbered in canonical order.
fn diff_keyless(before: &Table, after: &Table) -> TableChanges {
    let canon = |t: &Table| -> Vec<(String, BTreeMap<String, Value>)> {
        let mut rows: Vec<_> = t
            .rows
            .iter()
            .map(|r| {
                let m = t.row_map(r);
                (Value::Object(Map::from_iter(m.clone())).to_string(), m)
            })
            .collect();
        rows.sort_by(|x, y| x.0.cmp(&y.0));
        rows
    };
    let b = canon(before);
    let a = canon(after);
    let mut out = TableChanges {
        keyless: true,
        ..TableChanges::default()
    };
    let (mut i, mut j) = (0, 0);
    while i < b.len() || j < a.len() {
        if j >= a.len() || (i < b.len() && b[i].0 < a[j].0) {
            out.deleted
                .insert(format!("#{}", out.deleted.len()), b[i].1.clone());
            i += 1;
        } else if i >= b.len() || a[j].0 < b[i].0 {
            out.inserted.push(a[j].1.clone());
            j += 1;
        } else {
            i += 1;
            j += 1;
        }
    }
    out
}

/// Puts keyless rows back in canonical order after a normalizer has rewritten them.
pub fn sort_canonical(rows: &mut [BTreeMap<String, Value>]) {
    rows.sort_by_cached_key(|m| Value::Object(Map::from_iter(m.clone())).to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state(tables: Value) -> DbState {
        Snapshot::from_json(&json!({"driver": "sqlite", "tables": tables})).state
    }

    #[test]
    fn diffs_keyed_and_keyless_tables() {
        let before = state(json!({
            "posts": {"columns": ["id", "title"], "rows": [[1, "a"], [2, "b"]]},
            "tags": {"columns": ["post_id", "tag"], "rows": [[1, "x"]]}
        }));
        let after = state(json!({
            "posts": {"columns": ["id", "title"], "rows": [[1, "A"], [3, "c"]]},
            "tags": {"columns": ["post_id", "tag"], "rows": [[1, "x"], [3, "y"], [3, "y"]]}
        }));
        let changes = diff_states(&before, &after);
        let posts = &changes["posts"];
        assert_eq!(posts.inserted[0]["title"], json!("c"));
        assert!(posts.deleted.contains_key("id=2"));
        assert_eq!(posts.updated["id=1"]["title"], (json!("a"), json!("A")));
        let tags = &changes["tags"];
        assert_eq!(tags.inserted.len(), 2);
        assert!(tags.deleted.is_empty());
    }

    #[test]
    fn lays_out_postgres_object_rows() {
        let s = Snapshot::from_json(&json!({
            "driver": "pgsql", "ddl": "ab", "sequences": {"public.posts_id_seq": 4},
            "tables": {"public.posts": {"columns": ["id", "meta"], "rows": [{"meta": {"a": 1}, "id": 4}]}}
        }));
        assert_eq!(s.pg_ddl.as_deref(), Some("ab"));
        assert_eq!(
            s.state.tables["public.posts"].rows[0],
            vec![json!(4), json!({"a": 1})]
        );
        assert_eq!(s.state.sequences["public.posts_id_seq"], Some(4));
    }
}
