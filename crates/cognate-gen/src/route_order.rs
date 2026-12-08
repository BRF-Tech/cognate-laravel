//! PHP tries a request's routes in registration order and the first that matches answers;
//! laravel-rust's router (matchit) tries a literal segment before a parameter and a parameter
//! before a wildcard, whatever the order. Where the two disagree on a path two routes both match
//! ([`order_disagrees`]), the generated Rust app keeps PHP's order with a dispatcher on the paths
//! both match (`routes.rs`), or, where a dispatcher can't express it ([`order_resolution`]),
//! answers both routes with 501. The connector's table compiler uses the same rule: it keeps
//! exactly the pairs the generated app answers with 501 on PHP (docs/connector.md), so the two
//! can't disagree.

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
                    crate::uri::Part::Param { optional, .. } => {
                        seen_param = true;
                        let req = uri.requirement(i, j, &r.wheres);
                        let readable = regex::Regex::new(&format!("(?s)^(?:{req})$")).is_ok();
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

/// What decides, for a pair of routes the two routers order differently, whether the generated
/// app can keep PHP's order: the route's shape, whether every segment is text or one parameter
/// with only text before it (no optional parameter, no wildcard, no text after a parameter), its
/// middleware as php-facts lists it, and its domain.
#[derive(Debug, Clone)]
pub(crate) struct Facts {
    pub(crate) shape: Shape,
    plain: bool,
    middleware: String,
    domain: Option<String>,
}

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
        Facts {
            shape,
            plain,
            middleware: format!(
                "{:?} {:?} {:?}",
                r.middleware, r.excluded_middleware, r.middleware_expanded
            ),
            domain: r.domain.clone().filter(|d| !d.is_empty()),
        }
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
            "one has an optional parameter, a wildcard, a constraint Rust can't read, or text after a parameter in a segment",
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
