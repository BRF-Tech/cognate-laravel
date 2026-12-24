//! (c) gaps: every dynamic PHP construct in the code a unit stands for, with its `file:line`.
//!
//! The body translators stop at a unit's first gap, so a dynamic construct after that point
//! would never be reported, and "can't be generated" would rest on the first gap alone. This pass
//! reads the whole of each unit's PHP (mago-syntax's tree, where every construct keeps its line)
//! and reports each dynamic construct as a `dynamic` gap, wherever translation stopped:
//! `require`/`include` with a computed path, `eval`, variable functions (`$f()`), variable
//! methods, properties, static calls and class constants, `new $class`, variable variables
//! (`$$x`, `${expr}`), and `compact()`, `extract()`, `call_user_func()`,
//! `call_user_func_array()`. `view($name, compact('a', 'b'))` names its variables in the source, and
//! the body translator writes that array: in a unit translated in full it is no gap.
//!
//! Which PHP a unit stands for: a handler, its method or closure and the methods of its class it
//! calls through `$this->`, `self::` or `static::` (helpers); a job, command, policy, service or
//! middleware, its whole class. Vendor code is never read.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_span::HasSpan;
use mago_syntax::cst::*;
use mago_syntax::parser::parse_file_content;
use mago_syntax::walker::MutWalker;

use crate::facts::Facts;
use crate::php;
use crate::report::{Gap, GapClass, Kind, Status, Unit};

/// One dynamic construct in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub line: u32,
    /// The gap's construct, which groups the gaps in the report: `dynamic method call`, ...
    pub construct: String,
    /// The source text and why it is dynamic.
    pub evidence: String,
    /// The lines of the statements around it, innermost last (a translator's gap names the
    /// line of the statement it stopped at).
    pub statements: Vec<u32>,
    /// A view's data as `compact()` of names written in the source.
    pub named_data: bool,
}

/// Every dynamic construct in a PHP source, in source order.
pub fn scan(source: &[u8]) -> Vec<Finding> {
    let arena = LocalArena::new();
    let program = parse_file_content(&arena, FileId::zero(), source);
    let mut line_starts = vec![0u32];
    for (i, b) in source.iter().enumerate() {
        if *b == b'\n' {
            line_starts.push(i as u32 + 1);
        }
    }
    let mut state = State {
        source,
        line_starts,
        statements: Vec::new(),
        methods: Vec::new(),
        named_data: BTreeSet::new(),
        findings: Vec::new(),
    };
    Scanner.walk_program(program, &mut state);
    let mut findings = state.findings;
    findings.sort_by(|a, b| (a.line, &a.construct).cmp(&(b.line, &b.construct)));
    findings.dedup_by(|a, b| {
        a.line == b.line && a.construct == b.construct && a.evidence == b.evidence
    });
    findings
}

/// Adds a `dynamic` gap for every dynamic construct in the PHP each unit stands for, merged
/// with the gap a translator already wrote for the same statement.
pub fn annotate(facts: &Facts, units: &mut [Unit]) {
    let mut scanned: BTreeMap<String, Vec<Finding>> = BTreeMap::new();
    for unit in units.iter_mut().filter(|u| u.kind != Kind::Function) {
        let Some((file, regions)) = regions(facts, unit) else {
            continue;
        };
        let findings = scanned
            .entry(file.clone())
            .or_insert_with(|| read(facts, &file).map(|s| scan(&s)).unwrap_or_default());
        let mut merged: BTreeSet<usize> = BTreeSet::new();
        let mut added = false;
        let translated = unit.status == Status::Generated && unit.gaps.is_empty();
        for f in findings
            .iter()
            .filter(|f| !(translated && f.named_data))
            .filter(|f| regions.iter().any(|(a, b)| (*a..=*b).contains(&f.line)))
        {
            let location = format!("{file}:{}", f.line);
            let same_statement = unit.gaps.iter().enumerate().position(|(i, g)| {
                !merged.contains(&i)
                    && (g.class == GapClass::Dynamic || g.construct == "include/require")
                    && g.location
                        .as_deref()
                        .and_then(|l| l.rsplit_once(':'))
                        .is_some_and(|(gf, gl)| {
                            gf == file
                                && gl
                                    .parse::<u32>()
                                    .is_ok_and(|gl| gl == f.line || f.statements.contains(&gl))
                        })
            });
            let gap = Gap {
                class: GapClass::Dynamic,
                construct: f.construct.clone(),
                location: Some(location),
                evidence: f.evidence.clone(),
                bridge: None,
            };
            match same_statement {
                Some(i) => {
                    merged.insert(i);
                    unit.gaps[i] = gap;
                }
                None => {
                    if unit.gaps.iter().any(|g| {
                        g.class == gap.class
                            && g.location == gap.location
                            && g.construct == gap.construct
                    }) {
                        continue;
                    }
                    unit.gaps.push(gap);
                    added = true;
                }
            }
        }
        if added {
            unit.status = unit.status.with_gap();
        }
    }
}

/// A call of `round()` or `number_format()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Round {
    pub line: u32,
    pub name: String,
    /// The number it takes, when that is a variable: its name, without the `$`.
    pub variable: Option<String>,
}

/// The calls of `round()` and `number_format()` in one of the app's PHP files.
pub(crate) fn rounds_in(facts: &Facts, file: &str) -> Vec<Round> {
    read(facts, file).map(|s| rounds(&s)).unwrap_or_default()
}

fn rounds(source: &[u8]) -> Vec<Round> {
    let arena = LocalArena::new();
    let program = parse_file_content(&arena, FileId::zero(), source);
    let mut calls = Vec::new();
    RoundCalls.walk_program(program, &mut calls);
    calls
        .into_iter()
        .map(|(offset, name, variable)| {
            let before = &source[..(offset as usize).min(source.len())];
            let line = 1 + before.iter().filter(|b| **b == b'\n').count() as u32;
            Round {
                line,
                name,
                variable,
            }
        })
        .collect()
}

struct RoundCalls;

impl<'ast, 'arena> MutWalker<'ast, 'arena, Vec<(u32, String, Option<String>)>> for RoundCalls {
    fn walk_in_function_call(
        &mut self,
        call: &'ast FunctionCall<'arena>,
        calls: &mut Vec<(u32, String, Option<String>)>,
    ) {
        if let Expression::Identifier(id) = unparenthesized(call.function) {
            let raw = String::from_utf8_lossy(id.value());
            let name = raw.trim_start_matches('\\').to_ascii_lowercase();
            if matches!(name.as_str(), "round" | "number_format") {
                let variable = match call.argument_list.arguments.iter().next() {
                    Some(Argument::Positional(first)) => match unparenthesized(first.value) {
                        Expression::Variable(Variable::Direct(v)) => Some(
                            String::from_utf8_lossy(v.name)
                                .trim_start_matches('$')
                                .to_owned(),
                        ),
                        _ => None,
                    },
                    _ => None,
                };
                calls.push((call.span().start.offset, name, variable));
            }
        }
    }
}

/// The file and the line ranges of the PHP a unit stands for.
pub(crate) fn regions(facts: &Facts, unit: &Unit) -> Option<(String, Vec<(u32, u32)>)> {
    let (file, line) = match unit.kind {
        Kind::Handler
        | Kind::Function
        | Kind::Job
        | Kind::Command
        | Kind::Policy
        | Kind::Service => {
            let (file, line) = unit.source.as_deref()?.rsplit_once(':')?;
            (file.to_owned(), line.parse::<u32>().ok()?)
        }
        Kind::Middleware => {
            let class = unit.id.strip_prefix("middleware:")?;
            let class = class.split_once(':').map_or(class, |(c, _)| c);
            let (file, parsed) = facts.class(class)?;
            let line = parsed.class(class)?.line;
            (file, line)
        }
        _ => return None,
    };
    if file.starts_with("vendor/") {
        return None;
    }
    let parsed = facts.parse(&file)?;
    if matches!(unit.kind, Kind::Handler | Kind::Function) {
        for class in &parsed.classes {
            if let Some(m) = class.methods.iter().find(|m| m.line == line) {
                return Some((file, helper_regions(class, m)));
            }
        }
        let f = parsed
            .closures()
            .into_iter()
            .chain(parsed.functions.iter())
            .find(|f| f.line == line)?;
        return Some((file, vec![(f.line, f.end_line)]));
    }
    let class = parsed.classes.iter().find(|c| c.line == line)?;
    let end = class
        .methods
        .iter()
        .map(|m| m.end_line)
        .max()
        .unwrap_or(class.line);
    Some((file, vec![(class.line, end)]))
}

/// A method and the methods of its class it calls on `$this`, `self` or `static`, transitively.
fn helper_regions(class: &php::Class, method: &php::FunctionLike) -> Vec<(u32, u32)> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut queue = vec![method];
    let mut out = Vec::new();
    while let Some(m) = queue.pop() {
        if !seen.insert(m.name.to_ascii_lowercase()) {
            continue;
        }
        out.push((m.line, m.end_line));
        let mut called: Vec<String> = Vec::new();
        for s in &m.body {
            php::visit_stmt(s, &mut |e| match e {
                php::Expr::MethodCall { object, method, .. } if php::is_this(object) => {
                    called.push(method.clone());
                }
                php::Expr::StaticCall {
                    class: c, method, ..
                } if c.eq_ignore_ascii_case(&class.fqn) => {
                    called.push(method.clone());
                }
                _ => {}
            });
        }
        for name in called {
            if let Some(next) = class.method(&name) {
                queue.push(next);
            }
        }
    }
    out.sort_unstable();
    out
}

/// A file of the app, refused like `Facts::parse` refuses: absolute paths, `..`, `.env*`.
fn read(facts: &Facts, rel: &str) -> Option<Vec<u8>> {
    let path = Path::new(rel);
    if path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        || path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(".env"))
    {
        return None;
    }
    std::fs::read(facts.app_dir.join(path)).ok()
}

struct Scanner;

struct State<'s> {
    source: &'s [u8],
    line_starts: Vec<u32>,
    statements: Vec<u32>,
    /// The enclosing methods: (lowercased name, parameters typed `Closure`).
    methods: Vec<(String, Vec<String>)>,
    /// Where the `compact()` calls that are a view's data and name their variables start.
    named_data: BTreeSet<u32>,
    findings: Vec<Finding>,
}

impl State<'_> {
    fn line(&self, offset: u32) -> u32 {
        match self.line_starts.binary_search(&offset) {
            Ok(i) => i as u32 + 1,
            Err(i) => i as u32,
        }
    }

    /// The source text of a node, on one line, at most 80 characters.
    fn snippet(&self, node: impl HasSpan) -> String {
        let span = node.span();
        let bytes = self
            .source
            .get(span.start.offset as usize..span.end.offset as usize)
            .unwrap_or_default();
        let text = String::from_utf8_lossy(bytes);
        let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if one.chars().count() > 80 {
            let cut: String = one.chars().take(79).collect();
            format!("{cut}…")
        } else {
            one
        }
    }

    fn found(&mut self, at: impl HasSpan, whole: impl HasSpan, construct: &str, why: &str) {
        let line = self.line(at.span().start.offset);
        let named_data = self.named_data.contains(&whole.span().start.offset);
        let evidence = format!("`{}`: {why}", self.snippet(whole));
        self.findings.push(Finding {
            line,
            construct: construct.to_owned(),
            evidence,
            statements: self.statements.clone(),
            named_data,
        });
    }
}

/// `Foo`, `self`, `static`, `parent`: a class named in the source. Anything else names the
/// class at run time.
fn names_class(e: &Expression<'_>) -> bool {
    matches!(
        e,
        Expression::Identifier(_)
            | Expression::Self_(_)
            | Expression::Static(_)
            | Expression::Parent(_)
            | Expression::AnonymousClass(_)
    )
}

/// A member named in the source: `->name`, `->{'name'}`.
fn names_member(selector: &ClassLikeMemberSelector<'_>) -> bool {
    match selector {
        ClassLikeMemberSelector::Identifier(_) | ClassLikeMemberSelector::Missing(_) => true,
        ClassLikeMemberSelector::Variable(_) => false,
        ClassLikeMemberSelector::Expression(e) => is_literal_string(e.expression),
    }
}

fn is_literal_string(e: &Expression<'_>) -> bool {
    match e {
        Expression::Literal(Literal::String(_)) => true,
        Expression::Parenthesized(p) => is_literal_string(p.expression),
        _ => false,
    }
}

/// A path the source spells out: literal strings, magic constants (`__DIR__`) and `.`.
fn is_literal_path(e: &Expression<'_>) -> bool {
    match e {
        Expression::Literal(Literal::String(_)) | Expression::MagicConstant(_) => true,
        Expression::Parenthesized(p) => is_literal_path(p.expression),
        Expression::Binary(b) if b.operator.is_concatenation() => {
            is_literal_path(b.lhs) && is_literal_path(b.rhs)
        }
        _ => false,
    }
}

fn unparenthesized<'a, 'arena>(e: &'a Expression<'arena>) -> &'a Expression<'arena> {
    match e {
        Expression::Parenthesized(p) => unparenthesized(p.expression),
        other => other,
    }
}

/// Where the data of `view($name, compact('a', ['b']))` starts.
fn named_view_data(call: &FunctionCall<'_>) -> Option<u32> {
    let is = |f: &Expression<'_>, name: &[u8]| {
        matches!(f, Expression::Identifier(id)
            if id.value().strip_prefix(b"\\").unwrap_or(id.value()).eq_ignore_ascii_case(name))
    };
    if !is(unparenthesized(call.function), b"view") {
        return None;
    }
    let Some(Argument::Positional(data)) = call.argument_list.arguments.iter().nth(1) else {
        return None;
    };
    let Expression::Call(Call::Function(data)) = data.value else {
        return None;
    };
    let named = is(data.function, b"compact")
        && data.argument_list.arguments.iter().all(|a| {
            matches!(a, Argument::Positional(a) if a.ellipsis.is_none() && names_variables(a.value))
        });
    named.then(|| data.span().start.offset)
}

fn names_variables(e: &Expression<'_>) -> bool {
    let name =
        |e: &ArrayElement<'_>| matches!(e, ArrayElement::Value(v) if is_literal_string(v.value));
    match e {
        Expression::Array(a) => a.elements.iter().all(name),
        Expression::LegacyArray(a) => a.elements.iter().all(name),
        other => is_literal_string(other),
    }
}

const DYNAMIC_FUNCTIONS: &[&str] = &[
    "call_user_func",
    "call_user_func_array",
    "compact",
    "extract",
];

impl<'ast, 'arena, 's> MutWalker<'ast, 'arena, State<'s>> for Scanner {
    fn walk_in_statement(&mut self, statement: &'ast Statement<'arena>, state: &mut State<'s>) {
        let line = state.line(statement.span().start.offset);
        state.statements.push(line);
    }

    fn walk_out_statement(&mut self, _: &'ast Statement<'arena>, state: &mut State<'s>) {
        state.statements.pop();
    }

    fn walk_in_method(&mut self, method: &'ast Method<'arena>, state: &mut State<'s>) {
        let closures = method
            .parameter_list
            .parameters
            .iter()
            .filter(|p| {
                matches!(&p.hint, Some(Hint::Identifier(id)) if String::from_utf8_lossy(id.value()).trim_start_matches('\\').eq_ignore_ascii_case("Closure"))
            })
            .map(|p| String::from_utf8_lossy(p.variable.name).into_owned())
            .collect();
        state.methods.push((
            String::from_utf8_lossy(method.name.value).to_ascii_lowercase(),
            closures,
        ));
    }

    fn walk_out_method(&mut self, _: &'ast Method<'arena>, state: &mut State<'s>) {
        state.methods.pop();
    }

    fn walk_in_function_call(&mut self, call: &'ast FunctionCall<'arena>, state: &mut State<'s>) {
        state.named_data.extend(named_view_data(call));
        match unparenthesized(call.function) {
            Expression::Identifier(id) => {
                let raw = String::from_utf8_lossy(id.value());
                let name = raw.rsplit('\\').next().unwrap_or(&raw).to_ascii_lowercase();
                if DYNAMIC_FUNCTIONS.contains(&name.as_str()) {
                    let why = match name.as_str() {
                        "compact" => "builds an array from variable names given as strings",
                        "extract" => "creates local variables named by an array's keys at run time",
                        _ => "calls a callable chosen at run time",
                    };
                    state.found(call.function, call, &format!("{name}()"), why);
                }
            }
            Expression::Closure(_) | Expression::ArrowFunction(_) => {}
            // The middleware pipeline: `handle(Request $request, Closure $next)` calling `$next`.
            Expression::Variable(Variable::Direct(v))
                if state.methods.last().is_some_and(|(name, closures)| {
                    name == "handle" && closures.iter().any(|c| c.as_bytes() == v.name)
                }) => {}
            _ => state.found(
                call.function,
                call,
                "dynamic function call",
                "the function to call is a value computed at run time",
            ),
        }
    }

    fn walk_in_method_call(&mut self, call: &'ast MethodCall<'arena>, state: &mut State<'s>) {
        if !names_member(&call.method) {
            state.found(
                &call.method,
                call,
                "dynamic method call",
                "the method name is computed at run time",
            );
        }
    }

    fn walk_in_null_safe_method_call(
        &mut self,
        call: &'ast NullSafeMethodCall<'arena>,
        state: &mut State<'s>,
    ) {
        if !names_member(&call.method) {
            state.found(
                &call.method,
                call,
                "dynamic method call",
                "the method name is computed at run time",
            );
        }
    }

    fn walk_in_static_method_call(
        &mut self,
        call: &'ast StaticMethodCall<'arena>,
        state: &mut State<'s>,
    ) {
        if !names_class(unparenthesized(call.class)) {
            state.found(
                call.class,
                call,
                "dynamic static call",
                "the class is chosen at run time",
            );
        } else if !names_member(&call.method) {
            state.found(
                &call.method,
                call,
                "dynamic static call",
                "the method name is computed at run time",
            );
        }
    }

    fn walk_in_property_access(
        &mut self,
        access: &'ast PropertyAccess<'arena>,
        state: &mut State<'s>,
    ) {
        if !names_member(&access.property) {
            state.found(
                &access.property,
                access,
                "dynamic property",
                "the property name is computed at run time",
            );
        }
    }

    fn walk_in_null_safe_property_access(
        &mut self,
        access: &'ast NullSafePropertyAccess<'arena>,
        state: &mut State<'s>,
    ) {
        if !names_member(&access.property) {
            state.found(
                &access.property,
                access,
                "dynamic property",
                "the property name is computed at run time",
            );
        }
    }

    fn walk_in_static_property_access(
        &mut self,
        access: &'ast StaticPropertyAccess<'arena>,
        state: &mut State<'s>,
    ) {
        // `Foo::$$name` is reported once, as a variable variable.
        if !names_class(unparenthesized(access.class)) {
            state.found(
                access.class,
                access,
                "dynamic static property",
                "the class is chosen at run time",
            );
        }
    }

    fn walk_in_class_constant_access(
        &mut self,
        access: &'ast ClassConstantAccess<'arena>,
        state: &mut State<'s>,
    ) {
        let is_class_name = matches!(&access.constant, ClassLikeConstantSelector::Identifier(id) if id.value.eq_ignore_ascii_case(b"class"));
        if let ClassLikeConstantSelector::Expression(e) = &access.constant
            && !is_literal_string(e.expression)
        {
            state.found(
                &access.constant,
                access,
                "dynamic class constant",
                "the constant name is computed at run time",
            );
        } else if !is_class_name && !names_class(unparenthesized(access.class)) {
            state.found(
                access.class,
                access,
                "dynamic class constant",
                "the class is chosen at run time",
            );
        }
    }

    fn walk_in_instantiation(&mut self, new: &'ast Instantiation<'arena>, state: &mut State<'s>) {
        if !names_class(unparenthesized(new.class)) {
            state.found(
                new.class,
                new,
                "dynamic new",
                "the class to instantiate is chosen at run time",
            );
        }
    }

    fn walk_in_nested_variable(
        &mut self,
        variable: &'ast NestedVariable<'arena>,
        state: &mut State<'s>,
    ) {
        // `$$$x` once: only the innermost `$$x` is reported.
        if matches!(variable.variable, Variable::Direct(_)) {
            state.found(
                variable,
                variable,
                "variable variable",
                "the variable name is a value computed at run time",
            );
        }
    }

    fn walk_in_indirect_variable(
        &mut self,
        variable: &'ast IndirectVariable<'arena>,
        state: &mut State<'s>,
    ) {
        // `"${name}"` in a string is `$name`, not a variable variable.
        if !matches!(
            variable.expression,
            Expression::Identifier(_) | Expression::ConstantAccess(_)
        ) {
            state.found(
                variable,
                variable,
                "variable variable",
                "the variable name is a value computed at run time",
            );
        }
    }

    fn walk_in_eval_construct(&mut self, eval: &'ast EvalConstruct<'arena>, state: &mut State<'s>) {
        state.found(eval, eval, "eval", "runs PHP code built at run time");
    }

    fn walk_in_include_construct(
        &mut self,
        c: &'ast IncludeConstruct<'arena>,
        state: &mut State<'s>,
    ) {
        if !is_literal_path(c.value) {
            state.found(
                c,
                c,
                "include (computed path)",
                "the file to run is chosen at run time",
            );
        }
    }

    fn walk_in_include_once_construct(
        &mut self,
        c: &'ast IncludeOnceConstruct<'arena>,
        state: &mut State<'s>,
    ) {
        if !is_literal_path(c.value) {
            state.found(
                c,
                c,
                "include_once (computed path)",
                "the file to run is chosen at run time",
            );
        }
    }

    fn walk_in_require_construct(
        &mut self,
        c: &'ast RequireConstruct<'arena>,
        state: &mut State<'s>,
    ) {
        if !is_literal_path(c.value) {
            state.found(
                c,
                c,
                "require (computed path)",
                "the file to run is chosen at run time",
            );
        }
    }

    fn walk_in_require_once_construct(
        &mut self,
        c: &'ast RequireOnceConstruct<'arena>,
        state: &mut State<'s>,
    ) {
        if !is_literal_path(c.value) {
            state.found(
                c,
                c,
                "require_once (computed path)",
                "the file to run is chosen at run time",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(src: &str) -> Vec<(u32, String)> {
        scan(src.as_bytes())
            .into_iter()
            .map(|f| (f.line, f.construct))
            .collect()
    }

    #[test]
    fn every_dynamic_construct_is_found_with_its_line() {
        let src = "<?php\n\
            $a = require $path;\n\
            require __DIR__ . '/x.php';\n\
            eval($code);\n\
            $f($x);\n\
            $o->$m();\n\
            $o?->{$m}();\n\
            Foo::$m();\n\
            $class::make();\n\
            $o->$p;\n\
            $class::$items;\n\
            Foo::{$c};\n\
            $class::KEY;\n\
            $class::class;\n\
            new $class();\n\
            new static();\n\
            $$name = 1;\n\
            $v = compact('a', 'b');\n\
            extract($data);\n\
            call_user_func([$o, 'run']);\n\
            call_user_func_array($cb, $args);\n\
            (fn () => 1)();\n\
            $o->{'literal'}();\n";
        assert_eq!(
            found(src),
            vec![
                (2, "require (computed path)".to_owned()),
                (4, "eval".to_owned()),
                (5, "dynamic function call".to_owned()),
                (6, "dynamic method call".to_owned()),
                (7, "dynamic method call".to_owned()),
                (8, "dynamic static call".to_owned()),
                (9, "dynamic static call".to_owned()),
                (10, "dynamic property".to_owned()),
                (11, "dynamic static property".to_owned()),
                (12, "dynamic class constant".to_owned()),
                (13, "dynamic class constant".to_owned()),
                (15, "dynamic new".to_owned()),
                (17, "variable variable".to_owned()),
                (18, "compact()".to_owned()),
                (19, "extract()".to_owned()),
                (20, "call_user_func()".to_owned()),
                (21, "call_user_func_array()".to_owned()),
            ]
        );
    }

    #[test]
    fn the_middleware_pipeline_is_not_a_variable_function() {
        let src = "<?php\nclass M {\n    public function handle($request, \\Closure $next)\n    {\n        return $next($request);\n    }\n    public function other(\\Closure $next)\n    {\n        return $next(1);\n    }\n}\n";
        assert_eq!(found(src), vec![(9, "dynamic function call".to_owned())]);
    }

    #[test]
    fn the_calls_that_round_are_found_with_their_lines() {
        let src = "<?php\n$a = round($x, 2)\n  + \\Round($y);\n$o->round($x);\n// round($x)\necho number_format($x);\n";
        let found: Vec<(u32, String, Option<String>)> = rounds(src.as_bytes())
            .into_iter()
            .map(|r| (r.line, r.name, r.variable))
            .collect();
        let row =
            |line, name: &str, variable: &str| (line, name.to_owned(), Some(variable.to_owned()));
        assert_eq!(
            found,
            vec![
                row(2, "round", "x"),
                row(3, "round", "y"),
                row(6, "number_format", "x")
            ]
        );
    }

    #[test]
    fn only_a_views_data_with_its_names_in_the_source_is_named_data() {
        for (code, named) in [
            ("view('a', compact('b'))", true),
            ("view('a', compact('b', ['c', 'd']))", true),
            ("view('a', compact($names))", false),
            ("view('a', compact('b', $names))", false),
            ("view('a', compact(...$names))", false),
            ("view('a', extract($b))", false),
            ("response()->json(compact('b'))", false),
            ("view(compact('b'))", false),
        ] {
            let f = scan(format!("<?php\nreturn {code};\n").as_bytes());
            assert_eq!(f.len(), 1, "{code}");
            assert_eq!(f[0].named_data, named, "{code}");
        }
    }

    #[test]
    fn evidence_names_the_construct() {
        let f = scan(b"<?php\nrequire $path;\n");
        assert_eq!(
            f[0].evidence,
            "`require $path`: the file to run is chosen at run time"
        );
    }
}
