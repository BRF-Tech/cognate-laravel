
/// Where a model's JSON has the models of a many-to-many relation, and the `pivot` PHP shows with
/// each: the join table's columns of the two keys.
pub struct PivotAt {
    /// The relations' keys from the JSON's root, the many-to-many one last.
    pub path: &'static [&'static str],
    /// The key's column on the model, and the join table's column of it.
    pub own: (&'static str, &'static str),
    pub related: (&'static str, &'static str),
    /// `pivot`, or the name `as()` gives.
    pub name: &'static str,
    /// The related model's relations, which PHP shows after it.
    pub relations: &'static [&'static str],
}

/// A model's JSON, or a list's, with the `pivot` of each model a many-to-many relation loaded.
pub fn with_pivots(mut json: Value, pivots: &[PivotAt]) -> Value {
    for at in pivots {
        add_pivots(&mut json, at.path, at);
    }
    json
}

fn add_pivots(json: &mut Value, path: &[&str], at: &PivotAt) {
    let of = match json {
        Value::Array(list) => return list.iter_mut().for_each(|v| add_pivots(v, path, at)),
        Value::Object(of) => of,
        _ => return,
    };
    let [first, rest @ ..] = path else { return };
    let own = of.get(at.own.0).cloned().unwrap_or_default();
    let Some(next) = of.get_mut(*first) else { return };
    if !rest.is_empty() {
        return add_pivots(next, rest, at);
    }
    for model in next.as_array_mut().into_iter().flatten() {
        let Value::Object(old) = model else { continue };
        let pivot = serde_json::json!({ at.own.1: own, at.related.1: old.get(at.related.0) });
        let (mut out, mut pivot) = (serde_json::Map::new(), Some(pivot));
        for (key, value) in std::mem::take(old) {
            if at.relations.contains(&key.as_str())
                && let Some(pivot) = pivot.take()
            {
                out.insert(at.name.to_owned(), pivot);
            }
            out.insert(key, value);
        }
        if let Some(pivot) = pivot {
            out.insert(at.name.to_owned(), pivot);
        }
        *old = out;
    }
}
