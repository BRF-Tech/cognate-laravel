//! PHP tries a request's routes with its method in registration order and the first that matches
//! answers; laravel-rust's router (matchit) tries a literal segment before a parameter and a
//! parameter before a wildcard, whatever the order, then answers `405` for a method the route it
//! found lacks. Where the two may differ on a path two routes both match ([`order_differs`]: the
//! later route taken first, or the earlier one taken where PHP passes over it for its method or
//! a constraint), the generated Rust app keeps PHP's order with a dispatcher on the paths both
//! match (`routes.rs`), or, where a dispatcher can't express it ([`order_resolution`],
//! [`pass_resolution`]), answers with 501 both routes, or the later one where PHP passes over the
//! earlier. The connector's table compiler uses the same rule: it keeps exactly the routes the
//! generated app answers with 501 on PHP (docs/connector.md), so the two can't disagree.

use crate::facts::PhpRoute;

/// One URI segment as the target's router ranks it. laravel-rust routes with matchit, which tries
/// a literal segment before a parameter and a parameter before a wildcard, whatever the order the
/// routes were registered in; PHP tries the routes in registration order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Seg {
    /// Text only.
    Literal(String),
    /// A parameter, alone or with text. laravel-rust keeps the text before the first parameter
    /// in its pattern (`draft-{id}`), which matchit's radix tree tries before a shorter one; the
    /// rest of the segment and every constraint is checked by the generated dispatcher, which
    /// keeps PHP's order among the routes on one pattern.
    Param { prefix: String },
    /// An optional parameter, or one whose constraint may span segments (or can't be read): it may
    /// cover every segment from here on.
    Rest,
}

/// A route's URI and domain, as segments for [`order_disagrees`].
#[derive(Debug, Clone)]
pub(crate) struct Shape {
    /// The domain when it is explicit and has no parameter.
    domain: Option<String>,
    /// A domain with a parameter overlaps any.
    any_domain: bool,
    pub(crate) segments: Vec<Seg>,
}

impl Shape {
    pub(crate) fn of(r: &PhpRoute) -> Shape {
        let uri = crate::uri::PhpUri::parse(&r.uri);
        let mut segments = Vec::new();
        for (i, seg) in uri.segments.iter().enumerate() {
            if seg.iter().all(|p| matches!(p, crate::uri::Part::Text(_))) {
                let mut text = String::new();
                for p in seg {
                    if let crate::uri::Part::Text(t) = p {
                        text.push_str(t);
                    }
                }
                segments.push(Seg::Literal(text));
                continue;
            }
            let mut prefix = String::new();
            let mut seen_param = false;
            let mut rest = false;
            for (j, p) in seg.iter().enumerate() {
                match p {
                    crate::uri::Part::Text(t) => {
                        if !seen_param {
                            prefix.push_str(t);
                        }
                    }
                    crate::uri::Part::Param { name, optional } => {
                        seen_param = true;
                        let req = uri.requirement(i, j, &r.wheres);
                        // A constraint a check of the value can't decide reads like one Rust
                        // can't compile (`connector::per_value_constraint`).
                        let readable = regex::Regex::new(&format!("(?s)^(?:{req})$")).is_ok()
                            && r.wheres
                                .get(name)
                                .is_none_or(|w| crate::connector::per_value_constraint(w).is_ok());
                        if *optional || !readable || crate::uri::can_span_segments(&req) {
                            rest = true;
                        }
                    }
                }
            }
            if rest {
                segments.push(Seg::Rest);
                break;
            }
            segments.push(Seg::Param { prefix });
        }
        let domain = r.domain.as_deref().filter(|d| !d.is_empty());
        Shape {
            domain: domain
                .filter(|d| !d.contains('{'))
                .map(str::to_ascii_lowercase),
            any_domain: domain.is_none_or(|d| d.contains('{')),
            segments,
        }
    }
}

/// Whether the target's router may answer a path that both routes match with the later route `b`
/// where PHP answers with the earlier `a`. Decided at the first segment where the two differ: two
/// different literals never overlap; where `a`'s segment is the more specific (a literal against a
/// parameter or a wildcard, a parameter against a wildcard, a parameter with longer static text
/// before it) both routers take `a`'s branch first; where `b`'s may be, they disagree when the
/// rest of the two can still match one path. Two parameters with the same text before them are
/// one pattern position for matchit, where the generated dispatcher keeps PHP's order. Fail
/// closed: a parameter is taken to match any literal that starts with its text, and methods
/// aren't compared (laravel-rust looks the path up first and answers `405` for a method its route
/// lacks).
pub(crate) fn order_disagrees(a: &Shape, b: &Shape) -> bool {
    if let (Some(da), Some(db)) = (&a.domain, &b.domain)
        && !a.any_domain
        && !b.any_domain
        && da != db
    {
        return false;
    }
    let mut i = 0;
    loop {
        match (a.segments.get(i), b.segments.get(i)) {
            (None, None) => return false,
            // One route ends: only a wildcard on the other side can still match the same path.
            // When the later route ends there, the target's router may take it first.
            (None, Some(_)) => return false,
            (Some(sa), None) => return matches!(sa, Seg::Rest),
            (Some(Seg::Literal(x)), Some(Seg::Literal(y))) => {
                if x != y {
                    return false;
                }
            }
            (Some(Seg::Rest), Some(Seg::Rest)) => return false,
            (Some(Seg::Rest), Some(_)) => return true,
            (Some(_), Some(Seg::Rest)) => return false,
            (Some(Seg::Literal(_)), Some(Seg::Param { .. })) => return false,
            (Some(Seg::Param { prefix }), Some(Seg::Literal(text))) => {
                return text.starts_with(prefix.as_str())
                    && rest_overlaps(&a.segments[i + 1..], &b.segments[i + 1..]);
            }
            (Some(Seg::Param { prefix: pa }), Some(Seg::Param { prefix: pb })) => {
                if pa != pb {
                    // The longer text is the more specific; texts that don't extend each other
                    // can't match one segment.
                    return pb.starts_with(pa.as_str())
                        && rest_overlaps(&a.segments[i + 1..], &b.segments[i + 1..]);
                }
            }
        }
        i += 1;
    }
}

/// Whether two routes' remaining segments can match one path: equal literals, a parameter against
/// anything, a wildcard against everything that follows.
fn rest_overlaps(a: &[Seg], b: &[Seg]) -> bool {
    match (a.first(), b.first()) {
        (None, None) => true,
        (Some(Seg::Rest), _) | (_, Some(Seg::Rest)) => true,
        (None, Some(_)) | (Some(_), None) => false,
        (Some(Seg::Literal(x)), Some(Seg::Literal(y))) if x != y => false,
        (Some(Seg::Param { prefix }), Some(Seg::Literal(text)))
        | (Some(Seg::Literal(text)), Some(Seg::Param { prefix }))
            if !text.starts_with(prefix.as_str()) =>
        {
            false
        }
        (Some(Seg::Param { prefix: pa }), Some(Seg::Param { prefix: pb }))
            if !pa.starts_with(pb.as_str()) && !pb.starts_with(pa.as_str()) =>
        {
            false
        }
        _ => rest_overlaps(&a[1..], &b[1..]),
    }
}

/// Whether two routes can match one path: their domains can be one, and their segments can.
fn may_share_a_path(a: &Shape, b: &Shape) -> bool {
    if let (Some(da), Some(db)) = (&a.domain, &b.domain)
        && !a.any_domain
        && !b.any_domain
        && da != db
    {
        return false;
    }
    rest_overlaps(&a.segments, &b.segments)
}

/// Whether one path can be both routes' ([`may_share_a_path`]).
pub(crate) fn share_a_path(a: &Facts, b: &Facts) -> bool {
    may_share_a_path(&a.shape, &b.shape)
}

/// The methods PHP finds a route for on every path `a` matches, from `a` and `earlier`, the other
/// routes it tries before the later route in question: `a`'s own unless a constraint of its may
/// fail, and those of every plain route on `a`'s pattern and domain whose constraints can't. PHP
/// passes over `a` to a later route only for the other methods ([`falls_through`]); the target's
/// router finds these on `a`'s pattern too.
pub(crate) fn taken<'f>(a: &Facts, earlier: impl IntoIterator<Item = &'f Facts>) -> Vec<String> {
    let mut taken: Vec<String> = if a.checked {
        Vec::new()
    } else {
        a.methods.clone()
    };
    for s in earlier {
        if s.plain && !s.checked && s.domain == a.domain && s.shape.segments == a.shape.segments {
            taken.extend(s.methods.iter().cloned());
        }
    }
    taken.sort();
    taken.dedup();
    taken
}

/// Whether PHP may pass over the earlier route `a` to the later `b` on a path both match where
/// the target's router takes `a` (it ranks `a`'s pattern first, [`order_disagrees`] being false,
/// and the two aren't one pattern, whose dispatcher keeps PHP's order): `b` takes a method that
/// no route PHP tries before it takes on every path of `a`'s (`taken`, from [`taken`]), whether
/// `a` lacks the method or a constraint of `a`'s may fail. PHP filters the routes by the
/// request's method before it tries their regexes (`RouteCollection::match`), so the first route
/// that matches with the request's method answers; the target's router looks the path up first
/// and answers `405` for a method that pattern lacks, or `404` for a constraint it fails. Fail
/// closed: a constraint may fail unless it is `.*`, `.+` or `[^/]+`.
pub(crate) fn falls_through(a: &Facts, b: &Facts, taken: &[String]) -> bool {
    may_share_a_path(&a.shape, &b.shape)
        && !order_disagrees(&a.shape, &b.shape)
        && a.shape.segments != b.shape.segments
        && b.methods.iter().any(|m| !taken.contains(m))
}

/// How the target's router may answer a path two routes both match otherwise than PHP, `a`
/// registered before `b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OrderDiffers {
    /// It may take the later `b` first ([`order_disagrees`]).
    LaterFirst,
    /// It takes `a`, where PHP may pass over `a` to `b` ([`falls_through`]).
    PassedOver,
}

/// The one rule the generator and the connector's table compiler share for a pair of routes,
/// `a` registered before `b`, `taken` from [`taken`]: whether the target's router may answer a
/// path both match otherwise than PHP, and how. Where it may, the generated app keeps PHP's order
/// with a dispatcher when [`order_resolution`] ([`pass_resolution`] where PHP passes over `a`)
/// allows it; otherwise it answers with 501 the routes the connector keeps on PHP: both where
/// the router takes the later route first, `b` where PHP passes over `a` (`a` answers the paths
/// PHP gives it as PHP does).
pub(crate) fn order_differs(a: &Facts, b: &Facts, taken: &[String]) -> Option<OrderDiffers> {
    if order_disagrees(&a.shape, &b.shape) {
        Some(OrderDiffers::LaterFirst)
    } else if falls_through(a, b, taken) {
        Some(OrderDiffers::PassedOver)
    } else {
        None
    }
}

/// Whether the route a dispatcher hosts takes every method of the route it joins there: the
/// router answers the host's pattern on the paths both match, so where the joined route takes
/// another method, the router's `405` would stand where PHP's answer is the joined route's.
pub(crate) fn takes_every_method_of(host: &Facts, joined: &Facts) -> bool {
    joined.methods.iter().all(|m| host.methods.contains(m))
}

/// What decides, for a pair of routes the two routers order differently, whether the generated
/// app can keep PHP's order: the route's shape, whether every segment is text or one parameter
/// with only text before it (no optional parameter, no wildcard, no text after a parameter), its
/// middleware as php-facts lists it, and its domain; and, for [`falls_through`], its methods
/// (`GET` standing for `GET` and `HEAD`) and whether a constraint of its may fail on a path its
/// pattern matches.
#[derive(Debug, Clone)]
pub(crate) struct Facts {
    pub(crate) shape: Shape,
    plain: bool,
    /// Plain, or with an optional parameter alone in its segment: a dispatcher can run it on
    /// another route's pattern ([`pass_resolution`]).
    mappable: bool,
    middleware: String,
    domain: Option<String>,
    methods: Vec<String>,
    checked: bool,
    /// Why a check of a parameter's value can't decide what PHP's compiled route regex does
    /// (`PhpUri::unchecked`): the route answers 501 on its pattern.
    pub(crate) unchecked: Option<String>,
}

/// The constraints that can't fail on a path the parameter's pattern matches: `.*` and `.+` (the
/// route regex has the `s` modifier, and a wildcard is never empty), and the default `[^/]+`.
const CANT_FAIL: [&str; 3] = [".*", ".+", "[^/]+"];

impl Facts {
    pub(crate) fn of(r: &PhpRoute) -> Facts {
        let shape = Shape::of(r);
        let uri = crate::uri::PhpUri::parse(&r.uri);
        let plain = !shape.segments.iter().any(|s| matches!(s, Seg::Rest))
            && uri.segments.iter().all(|seg| match seg.as_slice() {
                parts if parts.iter().all(|p| matches!(p, crate::uri::Part::Text(_))) => true,
                [
                    crate::uri::Part::Param {
                        optional: false, ..
                    },
                ] => true,
                [
                    crate::uri::Part::Text(_),
                    crate::uri::Part::Param {
                        optional: false, ..
                    },
                ] => true,
                _ => false,
            });
        let mut methods: Vec<String> = r
            .methods
            .iter()
            .map(|m| match m.to_ascii_uppercase().as_str() {
                "HEAD" => "GET".to_owned(),
                other => other.to_owned(),
            })
            .collect();
        methods.sort();
        methods.dedup();
        // Symfony sanitizes a constraint first (`^.*$` can't fail either); one a check of the
        // value can't decide may fail.
        let checked = uri.params().iter().any(|p| {
            r.wheres.get(p).is_some_and(|w| {
                !matches!(crate::connector::per_value_constraint(w),
                    Ok(s) if CANT_FAIL.contains(&s.as_str()))
            })
        });
        let unchecked = uri.unchecked(&r.wheres);
        let mappable = uri.segments.iter().enumerate().all(|(i, seg)| {
            let one = match seg.as_slice() {
                parts if parts.iter().all(|p| matches!(p, crate::uri::Part::Text(_))) => {
                    return true;
                }
                [crate::uri::Part::Param { .. }] => 0,
                [
                    crate::uri::Part::Text(_),
                    crate::uri::Part::Param {
                        optional: false, ..
                    },
                ] => 1,
                _ => return false,
            };
            let req = uri.requirement(i, one, &r.wheres);
            regex::Regex::new(&format!("(?s)^(?:{req})$")).is_ok()
                && !crate::uri::can_span_segments(&req)
        }) && unchecked.is_none();
        Facts {
            shape,
            plain,
            mappable,
            middleware: format!(
                "{:?} {:?} {:?}",
                r.middleware, r.excluded_middleware, r.middleware_expanded
            ),
            domain: r.domain.clone().filter(|d| !d.is_empty()),
            methods,
            checked,
            unchecked,
        }
    }

    /// The route also runs `middleware`, which the generator adds: a dispatcher can't run it for
    /// a route without it.
    pub(crate) fn runs(&mut self, middleware: &str) {
        self.middleware.push_str(middleware);
    }
}

/// Whether the generated app keeps PHP's order for two routes that [`order_disagrees`] finds, `a`
/// registered before `b`: a dispatcher on the paths both match tries them in PHP's order. It can
/// when both routes are plain (see [`Facts`]), run the same middleware (laravel-rust attaches
/// middleware to the registered route, and the dispatcher runs the one it is registered on), are
/// on the same domain (laravel-rust ranks a domain's routes before the routes without one), and
/// their parameters at one position have the same text before them. Otherwise, why not: then the
/// generated app answers both routes with 501, and the connector keeps both on PHP.
pub(crate) fn order_resolution(a: &Facts, b: &Facts) -> Result<(), &'static str> {
    if a.domain != b.domain {
        return Err("one is on another domain than the other (or on none)");
    }
    if !a.plain || !b.plain {
        return Err(
            "one has an optional parameter, a wildcard, a constraint the generator can't read, or text after a parameter in a segment",
        );
    }
    if a.middleware != b.middleware {
        return Err("they run different middleware");
    }
    let prefixes_differ =
        a.shape.segments.iter().zip(&b.shape.segments).any(
            |pair| matches!(pair, (Seg::Param { prefix: x }, Seg::Param { prefix: y }) if x != y),
        );
    if prefixes_differ || a.shape.segments.len() != b.shape.segments.len() {
        return Err("their parameters at one position have different text before them");
    }
    Ok(())
}

/// Whether the generated app keeps PHP's order where PHP passes over `a` to the later `b`
/// ([`OrderDiffers::PassedOver`]): `a`'s dispatcher runs `b` on the paths both match, after `a`.
/// It can on the terms of [`order_resolution`], except that `b` may have an optional parameter
/// alone in its segment (a dispatcher gives it the path's value there). Otherwise, why not: then
/// the generated app answers `b` with 501 (on `a`'s paths too), and the connector keeps `b` on
/// PHP; `a` answers the paths PHP gives it as PHP does, so it stays.
pub(crate) fn pass_resolution(a: &Facts, b: &Facts) -> Result<(), &'static str> {
    if a.domain != b.domain {
        return Err("one is on another domain than the other (or on none)");
    }
    if !a.plain || !b.mappable {
        return Err(
            "one has a wildcard, a constraint the generator can't read or that may span segments, or text after a parameter in a segment, or the earlier one an optional parameter",
        );
    }
    if a.middleware != b.middleware {
        return Err("they run different middleware");
    }
    let prefixes_differ = a.shape.segments.iter().zip(&b.shape.segments).any(|pair| {
        matches!(pair, (Seg::Param { prefix: x }, Seg::Param { prefix: y }) if x != y)
            || matches!(pair, (Seg::Param { prefix }, Seg::Rest) if !prefix.is_empty())
    });
    if prefixes_differ || a.shape.segments.len() != b.shape.segments.len() {
        return Err("their parameters at one position have different text before them");
    }
    Ok(())
}
