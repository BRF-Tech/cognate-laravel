//! PHP routes Laravel Go's router can't register side by side, and PHP's order among them.
//!
//! Laravel Go matches through Go's `http.ServeMux` (go.laravel.com routing/router.go:20-22): the
//! most specific pattern wins whatever the registration order, and two patterns that both match
//! a request with neither more specific stop the app from starting (routing/table.go:17-47).
//! PHP tries its routes in the router's order (php-facts' `order`) and the first that matches
//! answers. So two PHP routes need care when they overlap and the first in PHP's order isn't
//! more specific than the second in Go's sense: the pair conflicts (the app wouldn't boot), or Go
//! would give the second one requests PHP gives the first.
//!
//! Such routes become one group. The group registers one bare route per path shape, its cover
//! (`/api/packets/{cognate_go_2}/{cognate_go_3}`, for every method, no middleware group), whose middleware
//! `php.Match` (php/routing.go) tries the group's routes in PHP's order and runs the matched
//! route's middleware group and own middleware, as PHP runs a route's middleware only once it
//! matched. A cover takes in every other route it overlaps, so a path's methods (a 405's
//! `Allow`) are all in it; covers grow until nothing overlaps them. A route of a group fails
//! closed (`php.Unrendered`, 501) when PHP's order isn't known.
//!
//! A route with constraints on its parameters (`where()`, `Route::pattern()`) that the target
//! checks itself (`checked_route`) always has a cover, alone if nothing overlaps it: ServeMux
//! doesn't check constraints, and PHP passes over a route whose constraint fails to the next one
//! that matches the path, and leaves it out of a 405's `Allow`. Its cover takes in every route on
//! its paths, so `php.Match` tries them all in PHP's order. A dispatcher's route the target can't
//! check answers 501 for every method, so it is registered for every method.
//!
//! The relations are Go's own (net/http/pattern.go, `comparePathsAndMethods`), so what this
//! module calls a conflict is what ServeMux refuses.

use std::collections::BTreeSet;

use cognate_gen::ir::{App, Route};

/// A route of the app: its group (0 `web`, 1 `api`, 2 neither) and its index in that group's
/// list.
pub(crate) type Key = (u8, usize);

/// A segment of a Laravel Go path, as Go's ServeMux parses it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seg {
    Lit(String),
    /// `{name}`: one non-empty segment.
    Wild(String),
    /// `{name...}`: the rest of the path.
    Multi(String),
    /// `{$}`: the end of the path after its trailing slash (Laravel Go writes `/` as `/{$}`).
    End,
}

/// How two patterns' request sets relate (net/http/pattern.go `relationship`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rel {
    Disjoint,
    Equivalent,
    /// The first matches a strict subset of what the second matches.
    MoreSpecific,
    MoreGeneral,
    /// They share requests and neither is more specific: ServeMux refuses the pair.
    Overlaps,
}

/// A route, or a cover, as the analysis sees it.
#[derive(Debug, Clone)]
struct Entry {
    domain: Option<String>,
    order: Option<usize>,
    /// Laravel Go's methods: `""` is every method.
    methods: Vec<String>,
    paths: Vec<Vec<Seg>>,
    /// It has constraints `php.Match` checks: it needs a cover, even alone.
    checked: bool,
}

/// A route the group's cover stands for.
#[derive(Debug, Clone)]
pub(crate) struct Member {
    pub key: Key,
    /// The request paths Laravel Go would register for it, with the API prefix.
    pub paths: Vec<String>,
    /// Why it fails closed, if it does.
    pub fail: Option<String>,
}

/// One group: the bare routes registered for it (every method) and the PHP routes they stand
/// for.
#[derive(Debug, Clone)]
pub(crate) struct Cover {
    pub domain: Option<String>,
    /// The cover's paths, the API prefix included.
    pub uris: Vec<String>,
    /// In PHP's router order.
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Plan {
    /// The routes a cover stands for: they aren't registered themselves.
    pub covered: BTreeSet<Key>,
    pub covers: Vec<Cover>,
}

/// The app's route lists, by group.
pub(crate) fn group_routes(app: &App, group: u8) -> &[Route] {
    match group {
        0 => &app.routes.web,
        1 => &app.routes.api,
        _ => &app.routes.plain,
    }
}

/// The API prefix as Laravel Go mounts it (go.laravel.com router.go:37).
fn api_prefix(app: &App) -> String {
    let prefix = app
        .routes
        .api_prefix
        .clone()
        .unwrap_or_else(|| "/api".to_owned());
    format!("/{}", prefix.trim_matches('/'))
}

/// routing.join: a prefix and a URI as one path.
fn join(prefix: &str, uri: &str) -> String {
    let joined = format!("{}/{}", prefix.trim_matches('/'), uri.trim_matches('/'));
    format!("/{}", joined.trim_matches('/'))
}

/// The methods Laravel Go registers a route for (`route_method`): every method (`""`) for all
/// six, or the list without HEAD (a GET pattern answers HEAD).
fn go_methods(methods: &[String]) -> Vec<String> {
    let mut list: Vec<String> = methods
        .iter()
        .map(|m| m.to_ascii_uppercase())
        .filter(|m| m != "HEAD")
        .collect();
    list.sort();
    list.dedup();
    let all = ["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];
    if list.is_empty() || all.iter().all(|m| list.iter().any(|x| x == m)) {
        return vec![String::new()];
    }
    list
}

/// routing.expand: the ServeMux paths a Laravel Go URI stands for (`/posts/{post?}` is
/// `/posts/{post}` and `/posts`).
fn expand(uri: &str) -> Vec<Vec<Seg>> {
    if uri == "/" {
        return vec![vec![Seg::End]];
    }
    let name = |s: &str| s.split(':').next().unwrap_or(s).to_owned();
    let mut segs = Vec::new();
    let mut required = usize::MAX;
    for (i, part) in uri.trim_start_matches('/').split('/').enumerate() {
        match part.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
            Some(inner) => {
                if let Some(n) = inner.strip_suffix('?') {
                    required = required.min(i);
                    segs.push(Seg::Wild(name(n)));
                } else if let Some(n) = inner.strip_suffix("...") {
                    segs.push(Seg::Multi(name(n)));
                } else {
                    segs.push(Seg::Wild(name(inner)));
                }
            }
            None => segs.push(Seg::Lit(part.to_owned())),
        }
    }
    let required = required.min(segs.len());
    let mut out: Vec<Vec<Seg>> = (required.max(1)..=segs.len())
        .rev()
        .map(|n| segs[..n].to_vec())
        .collect();
    if required == 0 {
        out.push(vec![Seg::End]);
    }
    out
}

/// A path as Laravel Go writes it.
fn path_text(path: &[Seg]) -> String {
    if path == [Seg::End] {
        return "/{$}".to_owned();
    }
    let parts: Vec<String> = path
        .iter()
        .map(|s| match s {
            Seg::Lit(l) => l.clone(),
            Seg::Wild(n) => format!("{{{n}}}"),
            Seg::Multi(n) => format!("{{{n}...}}"),
            Seg::End => "{$}".to_owned(),
        })
        .collect();
    format!("/{}", parts.join("/"))
}

fn inverse(r: Rel) -> Rel {
    match r {
        Rel::MoreGeneral => Rel::MoreSpecific,
        Rel::MoreSpecific => Rel::MoreGeneral,
        other => other,
    }
}

/// net/http/pattern.go `combineRelationships`.
fn combine(r1: Rel, r2: Rel) -> Rel {
    match r1 {
        Rel::Equivalent => r2,
        Rel::Disjoint => Rel::Disjoint,
        Rel::Overlaps => {
            if r2 == Rel::Disjoint {
                Rel::Disjoint
            } else {
                Rel::Overlaps
            }
        }
        Rel::MoreGeneral | Rel::MoreSpecific => {
            if r2 == Rel::Equivalent {
                r1
            } else if r2 == inverse(r1) {
                Rel::Overlaps
            } else {
                r2
            }
        }
    }
}

/// net/http/pattern.go `compareMethods`.
fn cmp_methods(a: &str, b: &str) -> Rel {
    if a == b {
        Rel::Equivalent
    } else if a.is_empty() {
        Rel::MoreGeneral
    } else if b.is_empty() {
        Rel::MoreSpecific
    } else if a == "GET" && b == "HEAD" {
        Rel::MoreGeneral
    } else if a == "HEAD" && b == "GET" {
        Rel::MoreSpecific
    } else {
        Rel::Disjoint
    }
}

/// net/http/pattern.go `compareSegments` (a `{$}` is the literal `/` segment there).
fn cmp_segs(a: &Seg, b: &Seg) -> Rel {
    match (a, b) {
        (Seg::Multi(_), Seg::Multi(_)) => Rel::Equivalent,
        (Seg::Multi(_), _) => Rel::MoreGeneral,
        (_, Seg::Multi(_)) => Rel::MoreSpecific,
        (Seg::Wild(_), Seg::Wild(_)) => Rel::Equivalent,
        (Seg::Wild(_), Seg::End) | (Seg::End, Seg::Wild(_)) => Rel::Disjoint,
        (Seg::Wild(_), _) => Rel::MoreGeneral,
        (_, Seg::Wild(_)) => Rel::MoreSpecific,
        (x, y) => {
            if x == y {
                Rel::Equivalent
            } else {
                Rel::Disjoint
            }
        }
    }
}

/// net/http/pattern.go `comparePaths`.
fn cmp_paths(a: &[Seg], b: &[Seg]) -> Rel {
    let a_multi = matches!(a.last(), Some(Seg::Multi(_)));
    let b_multi = matches!(b.last(), Some(Seg::Multi(_)));
    if a.len() != b.len() && !a_multi && !b_multi {
        return Rel::Disjoint;
    }
    let mut rel = Rel::Equivalent;
    for (x, y) in a.iter().zip(b) {
        rel = combine(rel, cmp_segs(x, y));
        if rel == Rel::Disjoint {
            return rel;
        }
    }
    if a.len() == b.len() {
        rel
    } else if a.len() < b.len() && a_multi {
        combine(rel, Rel::MoreGeneral)
    } else if b.len() < a.len() && b_multi {
        combine(rel, Rel::MoreSpecific)
    } else {
        Rel::Disjoint
    }
}

/// net/http/pattern.go `comparePathsAndMethods`.
fn cmp(am: &str, ap: &[Seg], bm: &str, bp: &[Seg]) -> Rel {
    let m = cmp_methods(am, bm);
    if m == Rel::Disjoint {
        return Rel::Disjoint;
    }
    combine(m, cmp_paths(ap, bp))
}

/// Every relation between a's patterns and b's.
fn rels(a: &Entry, b: &Entry) -> Vec<Rel> {
    let mut out = Vec::new();
    for am in &a.methods {
        for ap in &a.paths {
            for bm in &b.methods {
                for bp in &b.paths {
                    out.push(cmp(am, ap, bm, bp));
                }
            }
        }
    }
    out
}

fn overlap(a: &Entry, b: &Entry) -> bool {
    rels(a, b).iter().any(|r| *r != Rel::Disjoint)
}

/// Whether two routes need PHP's order checked by one cover: ServeMux refuses them, or Go would
/// pick the later one where PHP picks the earlier. Without PHP's order only a refusal counts.
fn needs_cover(a: &Entry, b: &Entry) -> bool {
    match (a.order, b.order) {
        (Some(x), Some(y)) => {
            let (first, second) = if x <= y { (a, b) } else { (b, a) };
            rels(first, second)
                .iter()
                .any(|r| matches!(r, Rel::Equivalent | Rel::Overlaps | Rel::MoreGeneral))
        }
        _ => rels(a, b)
            .iter()
            .any(|r| matches!(r, Rel::Equivalent | Rel::Overlaps)),
    }
}

/// Whether a route outside a group has to join it: it shares a path with the group's cover. The
/// cover answers every method, so a request on that path with another method than the route's
/// reaches the cover, whose `Allow` has to list the route's methods (PHP's alternate-verb check
/// looks at every route); and where the route is the more specific one, Go would give it requests
/// PHP may give one of the group's earlier routes.
fn joins(cover: &Entry, c: &Entry) -> bool {
    overlap(cover, c)
}

/// The cover paths of a group's paths: per path length, a literal where all of them have that
/// literal and a parameter elsewhere; with a `{name...}` among them, their common literal prefix
/// and the rest (and the prefix itself, when a path ends there).
fn cover_paths(paths: &[&Vec<Seg>]) -> Vec<Vec<Seg>> {
    let wild = |i: usize| Seg::Wild(format!("cognate_go_{i}"));
    if paths
        .iter()
        .any(|p| matches!(p.last(), Some(Seg::Multi(_))))
    {
        let mut prefix: Vec<Seg> = Vec::new();
        'positions: for i in 0.. {
            let mut lit: Option<&String> = None;
            for p in paths {
                let fixed = if matches!(p.last(), Some(Seg::Multi(_))) {
                    p.len() - 1
                } else {
                    p.len()
                };
                match p.get(i) {
                    Some(Seg::Lit(l)) if i < fixed && lit.is_none_or(|x| x == l) => lit = Some(l),
                    _ => break 'positions,
                }
            }
            match lit {
                Some(l) => prefix.push(Seg::Lit(l.clone())),
                None => break,
            }
        }
        let mut out = Vec::new();
        let mut rest = prefix.clone();
        rest.push(Seg::Multi("cognate_go_rest".to_owned()));
        out.push(rest);
        if !prefix.is_empty() && paths.iter().any(|p| p.len() == prefix.len()) {
            out.push(prefix);
        }
        return out;
    }
    let mut out: Vec<Vec<Seg>> = Vec::new();
    let mut shapes: Vec<(usize, bool)> = paths
        .iter()
        .map(|p| (p.len(), p.as_slice() == [Seg::End]))
        .collect();
    shapes.sort();
    shapes.dedup();
    for (len, end) in shapes {
        if end {
            out.push(vec![Seg::End]);
            continue;
        }
        let same: Vec<&&Vec<Seg>> = paths
            .iter()
            .filter(|p| p.len() == len && p.as_slice() != [Seg::End])
            .collect();
        let cover = (0..len)
            .map(|i| match &same[0][i] {
                Seg::Lit(l) if same.iter().all(|p| p[i] == Seg::Lit(l.clone())) => {
                    Seg::Lit(l.clone())
                }
                _ => wild(i),
            })
            .collect();
        out.push(cover);
    }
    out
}

/// The cover of some entries, for all their methods.
fn cover_of(entries: &[&Entry]) -> Entry {
    let paths: Vec<&Vec<Seg>> = entries.iter().flat_map(|e| e.paths.iter()).collect();
    Entry {
        domain: entries[0].domain.clone(),
        order: None,
        methods: vec![String::new()],
        paths: cover_paths(&paths),
        checked: false,
    }
}

/// Union-find over entry indexes.
fn find(parent: &mut [usize], i: usize) -> usize {
    let mut root = i;
    while parent[root] != root {
        root = parent[root];
    }
    let mut j = i;
    while parent[j] != root {
        let next = parent[j];
        parent[j] = root;
        j = next;
    }
    root
}

fn union(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (find(parent, a), find(parent, b));
    if ra != rb {
        parent[ra.max(rb)] = ra.min(rb);
    }
}

/// The groups of entries that need a cover, each in PHP's order (entries without one last).
fn groups(entries: &[Entry]) -> Vec<Vec<usize>> {
    let n = entries.len();
    let mut parent: Vec<usize> = (0..n).collect();
    for i in 0..n {
        for j in i + 1..n {
            if entries[i].domain == entries[j].domain && needs_cover(&entries[i], &entries[j]) {
                union(&mut parent, i, j);
            }
        }
    }
    loop {
        let comps = components(&mut parent, entries);
        let covers: Vec<Entry> = comps
            .iter()
            .map(|c| cover_of(&c.iter().map(|&i| &entries[i]).collect::<Vec<_>>()))
            .collect();
        let mut inside = vec![false; n];
        for c in &comps {
            for &i in c {
                inside[i] = true;
            }
        }
        let mut merges = Vec::new();
        for (ci, comp) in comps.iter().enumerate() {
            for (j, e) in entries.iter().enumerate() {
                if !inside[j] && e.domain == covers[ci].domain && joins(&covers[ci], e) {
                    merges.push((comp[0], j));
                }
            }
            for (cj, other) in comps.iter().enumerate().skip(ci + 1) {
                if covers[ci].domain == covers[cj].domain && overlap(&covers[ci], &covers[cj]) {
                    merges.push((comp[0], other[0]));
                }
            }
        }
        if merges.is_empty() {
            return comps;
        }
        for (a, b) in merges {
            union(&mut parent, a, b);
        }
    }
}

/// The union-find's groups of two or more, or with a checked route, each sorted by PHP's order,
/// in the order of their first entries.
fn components(parent: &mut [usize], entries: &[Entry]) -> Vec<Vec<usize>> {
    let n = parent.len();
    let mut by_root: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        let r = find(parent, i);
        by_root[r].push(i);
    }
    by_root
        .into_iter()
        .filter(|c| c.len() > 1 || c.iter().any(|&i| entries[i].checked))
        .collect()
}

/// The app's plan: which routes need a cover, and the covers.
pub(crate) fn plan(app: &App) -> Plan {
    let prefix = api_prefix(app);
    let mut keys: Vec<Key> = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    for group in 0..3u8 {
        for (i, r) in group_routes(app, group).iter().enumerate() {
            let uri = super::laravel_go_0_2::go_uri(&r.uri);
            let full = if group == 1 { join(&prefix, &uri) } else { uri };
            keys.push((group, i));
            let checked = super::laravel_go_0_2::checked_route(app, r);
            entries.push(Entry {
                domain: r.domain.clone(),
                order: r.order,
                methods: match checked {
                    Some(Err(_)) => vec![String::new()],
                    _ => go_methods(&r.methods),
                },
                paths: expand(&full),
                checked: matches!(checked, Some(Ok(_))),
            });
        }
    }
    let mut out = Plan::default();
    let mut comps = groups(&entries);
    for c in &mut comps {
        c.sort_by_key(|&i| (entries[i].order.unwrap_or(usize::MAX), keys[i]));
    }
    comps.sort_by_key(|c| (entries[c[0]].order.unwrap_or(usize::MAX), keys[c[0]]));
    for comp in comps {
        let members: Vec<&Entry> = comp.iter().map(|&i| &entries[i]).collect();
        let cover = cover_of(&members);
        let unordered = members.iter().any(|m| m.order.is_none());
        let mut list = Vec::new();
        for &i in &comp {
            let key = keys[i];
            let fail = unordered.then(|| "php-facts doesn't give PHP's router order (a php-facts file from before the router stage), so which of these routes PHP picks isn't known".to_owned());
            out.covered.insert(key);
            list.push(Member {
                key,
                paths: entries[i].paths.iter().map(|p| path_text(p)).collect(),
                fail,
            });
        }
        out.covers.push(Cover {
            domain: members[0].domain.clone(),
            uris: cover.paths.iter().map(|p| path_text(p)).collect(),
            members: list,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(methods: &[&str], uri: &str, order: Option<usize>) -> Entry {
        let methods: Vec<String> = methods.iter().map(|m| (*m).to_owned()).collect();
        Entry {
            domain: None,
            order,
            methods: go_methods(&methods),
            paths: expand(uri),
            checked: false,
        }
    }

    fn uris(entries: &[Entry], group: &[usize]) -> Vec<String> {
        let members: Vec<&Entry> = group.iter().map(|&i| &entries[i]).collect();
        cover_of(&members)
            .paths
            .iter()
            .map(|p| path_text(p))
            .collect()
    }

    #[test]
    fn go_refuses_what_servemux_refuses() {
        let a = entry(&["GET", "HEAD"], "/packets/{id}/nested", Some(1));
        let b = entry(&["GET", "HEAD"], "/packets/members-out/{status}", Some(0));
        assert_eq!(rels(&a, &b), vec![Rel::Overlaps]);
        let post = entry(&["POST"], "/packets/members-out/{status}", Some(0));
        assert_eq!(rels(&a, &post), vec![Rel::Disjoint]);
        let any = entry(
            &["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"],
            "/x/{y}",
            None,
        );
        assert_eq!(any.methods, vec![String::new()]);
        let root = entry(&["GET"], "/", None);
        let param = entry(&["GET"], "/{slug}", None);
        assert_eq!(rels(&root, &param), vec![Rel::Disjoint]);
        let rest = entry(&["GET"], "/{path...}", None);
        assert_eq!(rels(&rest, &root), vec![Rel::MoreGeneral]);
    }

    #[test]
    fn conflicting_routes_share_a_cover_in_php_order() {
        let entries = vec![
            entry(&["POST"], "/api/packets/count-in", Some(1)),
            entry(
                &["GET", "HEAD"],
                "/api/packets/members-out/{status}",
                Some(2),
            ),
            entry(&["GET", "HEAD"], "/api/packets/nested", Some(4)),
            entry(&["GET", "HEAD"], "/api/packets/{id}/nested", Some(5)),
        ];
        let g = groups(&entries);
        assert_eq!(g, vec![vec![1, 3]]);
        assert_eq!(
            uris(&entries, &g[0]),
            vec!["/api/packets/{cognate_go_2}/{cognate_go_3}"]
        );
    }

    #[test]
    fn a_later_more_specific_route_php_never_reaches_joins_the_earlier_one() {
        let entries = vec![
            entry(&["GET", "HEAD"], "/labels/latest", Some(0)),
            entry(&["GET", "HEAD"], "/labels/{label}", Some(1)),
            entry(&["GET", "HEAD"], "/labels/new", Some(2)),
            entry(&["POST"], "/labels/{label}/pin", Some(3)),
        ];
        // labels/{label} before labels/new makes the group; its cover, for every method, takes in
        // labels/latest, which shares its path (a POST there lists GET and HEAD in Allow).
        let g = groups(&entries);
        assert_eq!(g, vec![vec![0, 1, 2]]);
        assert_eq!(uris(&entries, &g[0]), vec!["/labels/{cognate_go_1}"]);
    }

    /// A route with constraints php.Match checks has a cover even alone, and its cover takes in
    /// the routes PHP passes over to where a constraint fails: ServeMux would give their requests
    /// to the checked route's pattern, the more specific one.
    #[test]
    fn a_checked_route_has_a_cover_with_the_routes_on_its_paths() {
        let checked = |mut e: Entry| {
            e.checked = true;
            e
        };
        let entries = vec![
            checked(entry(&["GET", "HEAD"], "/tags/{tag}", Some(0))),
            checked(entry(&["GET", "HEAD"], "/hooks/{hook}/tie", Some(1))),
            entry(&["GET", "HEAD"], "/hooks/{hook}/{knot}", Some(2)),
            entry(&["POST"], "/spools/new", Some(3)),
            checked(entry(&["GET", "HEAD"], "/spools/{spool}", Some(4))),
            entry(&["GET", "HEAD"], "/kites/{kite}", Some(5)),
        ];
        let g = groups(&entries);
        assert_eq!(g, vec![vec![0], vec![1, 2], vec![3, 4]]);
        assert_eq!(uris(&entries, &g[0]), vec!["/tags/{cognate_go_1}"]);
        assert_eq!(
            uris(&entries, &g[1]),
            vec!["/hooks/{cognate_go_1}/{cognate_go_2}"]
        );
    }

    #[test]
    fn a_route_of_another_method_on_a_covered_path_joins() {
        let entries = vec![
            entry(&["GET", "HEAD"], "/a/{id}/nested", Some(0)),
            entry(&["GET", "HEAD"], "/a/out/{status}", Some(1)),
            entry(&["DELETE"], "/a/x/y", Some(2)),
            entry(&["POST"], "/b/{id}", Some(3)),
        ];
        assert_eq!(groups(&entries), vec![vec![0, 1, 2]]);
    }

    #[test]
    fn routes_go_orders_as_php_does_stay_on_their_own() {
        let entries = vec![
            entry(&["GET", "HEAD"], "/labels/new", Some(0)),
            entry(&["GET", "HEAD"], "/labels/{label}", Some(1)),
            entry(&["GET", "HEAD"], "/labels/{label}/edit", Some(2)),
            entry(&["POST"], "/labels/{label}", Some(3)),
        ];
        assert!(groups(&entries).is_empty());
        let unordered = vec![
            entry(&["GET", "HEAD"], "/labels/{label}", None),
            entry(&["GET", "HEAD"], "/labels/new", None),
        ];
        assert!(groups(&unordered).is_empty());
    }

    #[test]
    fn a_cover_takes_in_what_it_would_overlap() {
        // The cover /a/{cognate_go_1}/{cognate_go_2} would refuse /a/{x...}, which PHP tries after the pair:
        // the group grows to /a/{cognate_go_rest...} and keeps /a, which PHP tries first.
        let entries = vec![
            entry(&["GET", "HEAD"], "/a", Some(0)),
            entry(&["GET", "HEAD"], "/a/{id}/nested", Some(1)),
            entry(&["GET", "HEAD"], "/a/out/{status}", Some(2)),
            entry(&["GET", "HEAD"], "/a/{rest...}", Some(3)),
        ];
        let g = groups(&entries);
        assert_eq!(g, vec![vec![1, 2, 3]]);
        assert_eq!(uris(&entries, &g[0]), vec!["/a/{cognate_go_rest...}"]);
        // An optional parameter is two paths; the cover keeps both shapes.
        let entries = vec![
            entry(&["GET", "HEAD"], "/b/{page?}", Some(0)),
            entry(&["GET", "HEAD"], "/b/new", Some(1)),
        ];
        let g = groups(&entries);
        assert_eq!(g, vec![vec![0, 1]]);
        assert_eq!(uris(&entries, &g[0]), vec!["/b", "/b/{cognate_go_1}"]);
    }

    #[test]
    fn without_php_order_only_a_refusal_makes_a_group() {
        let entries = vec![
            entry(&["GET", "HEAD"], "/packets/{id}/nested", None),
            entry(&["GET", "HEAD"], "/packets/members-out/{status}", Some(0)),
        ];
        assert_eq!(groups(&entries), vec![vec![0, 1]]);
    }
}
