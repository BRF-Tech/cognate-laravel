//! What a value in a view comes from, as far as a `@foreach` over it needs to know: PHP goes over
//! what a list or a collection holds, and over the public properties of any other object, which
//! the generated view doesn't have.

use std::collections::{BTreeMap, BTreeSet};

/// Where a value may come from; a variable set in several places has one of each.
pub type Origins = BTreeSet<Origin>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// A variable the view doesn't set itself, and what is read from it.
    Given(String, Vec<Step>),
    /// An array the view writes, by what its items are.
    Items(Origins),
    /// Text, a number, null, or a list of such values.
    Plain,
    /// A property of this name on a value that isn't known.
    Property(String),
    /// The user, a slot, or another object that is no collection.
    Object,
    Unknown,
}

/// What a view reads from a value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    /// An item: of a loop, or at a computed key.
    Item,
    /// `$x['key']`.
    Key(String),
    /// `$x->name`.
    Property(String),
}

/// One `@foreach`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Loop {
    pub line: u32,
    /// What it goes over, as the view writes it.
    pub written: String,
    pub over: Origins,
}

/// A `@foreach` over what the handler gives the view.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GivenLoop {
    /// The handler's name for the variable.
    pub var: String,
    /// What is read from it, up to what the loop goes over.
    pub steps: Vec<Step>,
    /// The loop: "`$rows` in resources/views/list.blade.php:3".
    pub place: String,
}

pub fn one(origin: Origin) -> Origins {
    BTreeSet::from([origin])
}

impl Origin {
    fn read(&self, step: &Step) -> Origins {
        match (self, step) {
            (Origin::Given(var, steps), _) => {
                let mut steps = steps.clone();
                steps.push(step.clone());
                one(Origin::Given(var.clone(), steps))
            }
            (Origin::Items(items), Step::Item | Step::Key(_)) => items.clone(),
            (Origin::Items(_) | Origin::Plain, _) => one(Origin::Plain),
            (_, Step::Property(name)) => one(Origin::Property(name.clone())),
            _ => one(Origin::Unknown),
        }
    }
}

/// What `step` reads of a value that comes from `from`.
pub fn read(from: &Origins, step: &Step) -> Origins {
    from.iter().flat_map(|o| o.read(step)).collect()
}

/// `from` with each variable in `known` replaced by where that comes from.
pub fn resolve(from: &Origins, known: &BTreeMap<String, Origins>) -> Origins {
    let mut out = Origins::new();
    for origin in from {
        match origin {
            Origin::Given(var, steps) => match known.get(var) {
                Some(origins) => {
                    let end = steps.iter().fold(origins.clone(), |at, s| read(&at, s));
                    out.extend(end);
                }
                None => {
                    out.insert(origin.clone());
                }
            },
            Origin::Items(items) => {
                out.insert(Origin::Items(resolve(items, known)));
            }
            _ => {
                out.insert(origin.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(var: &str, steps: &[Step]) -> Origin {
        Origin::Given(var.to_owned(), steps.to_vec())
    }

    #[test]
    fn a_variable_a_view_gets_is_read_where_it_comes_from() {
        let lantern = Step::Property("lantern".to_owned());
        let known = BTreeMap::from([
            (
                "rows".to_owned(),
                one(given("tag", std::slice::from_ref(&lantern))),
            ),
            ("list".to_owned(), one(Origin::Items(one(Origin::Plain)))),
        ]);
        for (from, to) in [
            (
                given("rows", &[]),
                given("tag", std::slice::from_ref(&lantern)),
            ),
            (
                given("rows", &[Step::Item]),
                given("tag", &[lantern, Step::Item]),
            ),
            (given("list", &[Step::Item]), Origin::Plain),
            (given("other", &[]), given("other", &[])),
        ] {
            assert_eq!(resolve(&one(from), &known), one(to));
        }
    }

    #[test]
    fn an_item_of_an_unknown_value_is_unknown() {
        assert_eq!(
            read(&one(Origin::Unknown), &Step::Item),
            one(Origin::Unknown)
        );
        assert_eq!(
            read(&one(Origin::Object), &Step::Property("tags".to_owned())),
            one(Origin::Property("tags".to_owned()))
        );
    }
}
