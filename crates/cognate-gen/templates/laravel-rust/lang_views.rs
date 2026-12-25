
// ---------------------------------------------------------------------------------------------
// Views: the functions converted Blade views call.
// ---------------------------------------------------------------------------------------------

use laravel::view::minijinja::value::ValueKind;
use laravel::view::minijinja::{Environment, Error, State, Value};

/// The view data key of the request's locale, which the handler passes. No template variable
/// can name it.
const VIEW_LOCALE: &str = "cognate::locale";

/// Registers `php_trans`, `php_trans_choice` and `php_locale` (`src/app.rs` calls it from
/// `with_views`).
pub fn register(environment: &mut Environment<'static>) {
    environment.add_function("php_trans", php_trans);
    environment.add_function("php_trans_choice", php_trans_choice);
    environment.add_function("php_locale", |state: &State| {
        view_locale(state).as_str().to_owned()
    });
}

fn view_locale(state: &State) -> Locale {
    match state.lookup(VIEW_LOCALE) {
        Some(value) if value.as_str().is_some() => Locale::new(value.as_str().unwrap_or_default()),
        _ => Locale::default(),
    }
}

/// PHP's `(string)` of a view value.
fn php_string(value: &Value) -> String {
    match value.kind() {
        ValueKind::Undefined | ValueKind::None => String::new(),
        ValueKind::Bool => if value.is_true() { "1".to_owned() } else { String::new() },
        ValueKind::Number => match value.as_i64() {
            Some(n) if value.is_integer() => n.to_string(),
            _ => translator::php_float(f64::try_from(value.clone()).unwrap_or(0.0)),
        },
        ValueKind::String => value.as_str().unwrap_or_default().to_owned(),
        ValueKind::Seq | ValueKind::Map | ValueKind::Iterable => "Array".to_owned(),
        _ => value.to_string(),
    }
}

fn arg(value: &Value) -> Arg {
    match value.kind() {
        ValueKind::Undefined | ValueKind::None => Arg::Null,
        ValueKind::Bool => Arg::Bool(value.is_true()),
        ValueKind::Number => match value.as_i64() {
            Some(n) if value.is_integer() => Arg::Int(n),
            _ => Arg::Float(f64::try_from(value.clone()).unwrap_or(0.0)),
        },
        _ => Arg::Text(php_string(value)),
    }
}

/// The replacements: a map in its order, or a list (keys `0`, `1`, ...).
fn pairs(value: Option<&Value>) -> Result<Vec<(String, Arg)>, Error> {
    let mut out = Vec::new();
    let Some(value) = value else {
        return Ok(out);
    };
    match value.kind() {
        ValueKind::Undefined | ValueKind::None => {}
        ValueKind::Map => {
            for key in value.try_iter()? {
                let item = value.get_item(&key)?;
                out.push((php_string(&key), arg(&item)));
            }
        }
        _ => {
            for (i, item) in value.try_iter()?.enumerate() {
                out.push((i.to_string(), arg(&item)));
            }
        }
    }
    Ok(out)
}

fn locale_arg(value: Option<&Value>) -> Option<String> {
    value
        .filter(|v| !matches!(v.kind(), ValueKind::Undefined | ValueKind::None))
        .map(php_string)
}

/// A line for the view: text, or a group as a map or a list (which `php_line` and `php_text` refuse
/// as PHP does).
fn line_value(line: Line) -> Value {
    match line {
        Line::Text(text) | Line::Scalar(text, _) => Value::from(text),
        Line::Group(_) => Value::from_serialize(
            serde_json::from_str::<serde_json::Value>(&line.to_json_string()).unwrap_or_default(),
        ),
    }
}

/// `__($key, $replace, $locale)` in a view.
fn php_trans(
    state: &State,
    key: Value,
    replace: Option<Value>,
    locale: Option<Value>,
) -> Result<Value, Error> {
    let replace = pairs(replace.as_ref())?;
    let replace: Vec<(&str, Arg)> = replace.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let locale = locale_arg(locale.as_ref());
    Ok(line_value(view_locale(state).get(
        &php_string(&key),
        &replace,
        locale.as_deref(),
    )))
}

/// `trans_choice($key, $number, $replace, $locale)` in a view. A list or a map is counted, as
/// PHP counts a countable.
fn php_trans_choice(
    state: &State,
    key: Value,
    number: Value,
    replace: Option<Value>,
    locale: Option<Value>,
) -> Result<String, Error> {
    let number = match number.kind() {
        ValueKind::Seq | ValueKind::Map => Number::from(number.len().unwrap_or(0)),
        ValueKind::Number => match number.as_i64() {
            Some(n) if number.is_integer() => Number::Int(n),
            _ => Number::Float(f64::try_from(number.clone()).unwrap_or(0.0)),
        },
        ValueKind::Bool => Number::Int(i64::from(number.is_true())),
        ValueKind::String => {
            translator::numeric(number.as_str().unwrap_or_default()).unwrap_or(Number::Int(0))
        }
        _ => Number::Int(0),
    };
    let replace = pairs(replace.as_ref())?;
    let replace: Vec<(&str, Arg)> = replace.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let locale = locale_arg(locale.as_ref());
    view_locale(state)
        .chosen(&php_string(&key), number, &replace, locale.as_deref())
        .ok_or_else(|| crate::views::raise(NOT_CHOSEN.to_owned()))
}
