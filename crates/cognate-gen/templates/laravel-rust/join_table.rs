
/// A many-to-many relation's join table: its columns of the model's key and of the related one,
/// and the timestamps `withTimestamps()` has PHP write.
pub struct JoinTable {
    pub table: &'static str,
    pub own: &'static str,
    pub related: &'static str,
    pub created_at: Option<&'static str>,
    pub updated_at: Option<&'static str>,
}

/// `parseIds()`: the ids of a value or a list, whole numbers or their text. PHP compares any other
/// id loosely with the rows' own.
fn join_ids(ids: &Value) -> laravel::Result<Vec<i64>> {
    let id = |v: &Value| {
        match v {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.parse().ok().filter(|n: &i64| n.to_string() == *s),
            _ => None,
        }
        .ok_or_else(|| not_translated("a many-to-many relation's id that is no whole number"))
    };
    match ids {
        Value::Null => Ok(Vec::new()),
        Value::Array(list) => list.iter().map(id).collect(),
        Value::Object(map) => map.values().map(id).collect(),
        one => Ok(vec![id(one)?]),
    }
}

/// Whether each id is one a many-to-many write takes.
pub fn ids_fit(ids: Value) -> laravel::Result<()> {
    join_ids(&ids).map(|_| ())
}

fn distinct_ids(ids: &Value) -> laravel::Result<Vec<i64>> {
    let mut out = Vec::new();
    for id in join_ids(ids)? {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    Ok(out)
}

/// What `array_diff()` leaves of a list: the ids under the keys they had in it, so a JSON object
/// unless those are `0..n`.
fn kept_keys(ids: &[(usize, i64)]) -> Value {
    if ids.iter().enumerate().all(|(i, (key, _))| i == *key) {
        return ids.iter().map(|(_, id)| *id).collect();
    }
    Value::Object(ids.iter().map(|(key, id)| (key.to_string(), Value::from(*id))).collect())
}

impl JoinTable {
    fn rows(&self, key: i64) -> laravel::db::Builder {
        laravel::db::table(self.table).filter(laravel::db::col(self.own).eq(key))
    }

    async fn linked(&self, key: i64) -> laravel::Result<Vec<i64>> {
        self.rows(key).pluck::<i64>(self.related).await
    }

    async fn insert(&self, key: i64, ids: &[i64]) -> laravel::Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let now = crate::clock::db_time(crate::clock::now());
        let rows: Vec<laravel::db::Values> = ids
            .iter()
            .map(|id| {
                let mut row = laravel::db::Values::new().set(self.related, *id).set(self.own, key);
                for column in [self.created_at, self.updated_at].into_iter().flatten() {
                    row = row.set(column, now);
                }
                row
            })
            .collect();
        laravel::db::table(self.table).insert(rows).await?;
        Ok(())
    }

    fn linked_to(&self, key: i64, ids: &[i64]) -> laravel::db::Builder {
        self.rows(key).filter(laravel::db::col(self.related).is_in(ids.to_vec()))
    }

    /// `attach($ids)`: a row for each id, in one insert, a repeated id's again.
    pub async fn attach(&self, key: i64, ids: Value) -> laravel::Result<Value> {
        self.insert(key, &join_ids(&ids)?).await?;
        Ok(Value::Null)
    }

    /// `detach($ids)`: how many rows it deleted; without ids, all of the model's.
    /// `counted`: something reads the number.
    pub async fn detach(&self, key: i64, ids: Value, counted: bool) -> laravel::Result<i64> {
        let rows = if ids.is_null() {
            self.rows(key)
        } else {
            let ids = join_ids(&ids)?;
            if ids.is_empty() {
                return Ok(0);
            }
            self.linked_to(key, &ids)
        };
        if counted {
            return affected(rows.delete()).await;
        }
        rows.delete().await?;
        Ok(0)
    }

    /// `sync($ids)`, and with `keep` `syncWithoutDetaching($ids)`. PHP opens no transaction: what
    /// it deleted and inserted before a row the database refuses stays.
    pub async fn sync(&self, key: i64, ids: Value, keep: bool) -> laravel::Result<Value> {
        let ids = distinct_ids(&ids)?;
        let (mut attached, mut detached) = (Vec::new(), Value::Array(Vec::new()));
        if !(ids.is_empty() && keep) {
            let linked = self.linked(key).await?;
            if !keep {
                let gone: Vec<(usize, i64)> =
                    linked.iter().copied().enumerate().filter(|(_, id)| !ids.contains(id)).collect();
                if !gone.is_empty() {
                    let ids: Vec<i64> = gone.iter().map(|(_, id)| *id).collect();
                    self.linked_to(key, &ids).delete().await?;
                }
                detached = kept_keys(&gone);
            }
            for id in ids {
                if !linked.contains(&id) {
                    self.insert(key, &[id]).await?;
                    attached.push(id);
                }
            }
        }
        Ok(serde_json::json!({ "attached": attached, "detached": detached, "updated": [] }))
    }

    /// `toggle($ids)`: deletes the rows of the ids that have one, inserts the others'.
    pub async fn toggle(&self, key: i64, ids: Value) -> laravel::Result<Value> {
        let mut ids = distinct_ids(&ids)?;
        let mut detached = self.linked(key).await?;
        detached.retain(|id| ids.contains(id));
        if !detached.is_empty() {
            self.linked_to(key, &detached).delete().await?;
        }
        ids.retain(|id| !detached.contains(id));
        self.insert(key, &ids).await?;
        Ok(serde_json::json!({ "attached": ids, "detached": detached }))
    }
}
