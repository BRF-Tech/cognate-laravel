//! Parses one PHP file and collects what the audit needs: declared classes and the
//! constructs that need care in Laravel Rust. Purely syntactic; no PHP runs.

use std::collections::{BTreeMap, HashMap, HashSet};

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_span::HasSpan;
use mago_syntax::cst::*;
use mago_syntax::parser::parse_file_content;
use mago_syntax::walker::MutWalker;

/// What the audit counts, one finding at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cat {
    RawSql,
    Process,
    Dynamic,
    MagicMethod,
    InlineValidation,
    GlobalScope,
    SoftDeletes,
    Morph,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub cat: Cat,
    pub line: u32,
    pub kind: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassKind {
    Class,
    Interface,
    Trait,
    Enum,
    Anonymous,
}

#[derive(Debug, Clone)]
pub struct ClassFacts {
    /// Fully qualified; anonymous classes get `class@anonymous`.
    pub fqn: String,
    pub kind: ClassKind,
    pub line: u32,
    pub extends: Option<String>,
    pub implements: Vec<String>,
    pub traits: Vec<String>,
    /// Methods that return `$this->hasMany(...)` and friends: (method, relation type).
    pub relations: Vec<(String, String)>,
    /// Names listed in `protected $with = [...]`.
    pub with: Vec<String>,
    /// `authorize()`: `None` when the class has no such method.
    pub authorize: Option<Authorize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authorize {
    ReturnsTrue,
    Logic,
}

/// A `$x->name` property read that may be a relation (resolved in the second pass).
#[derive(Debug, Clone)]
pub struct PropertyRead {
    pub name: String,
    pub line: u32,
    /// `$this->name`, and the class it was read in.
    pub on_this_class: Option<usize>,
    pub in_loop: bool,
    /// The enclosing method or function eager-loads a relation with this name.
    pub eager_in_scope: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FileFacts {
    pub lines: usize,
    pub classes: Vec<ClassFacts>,
    pub imports: Vec<String>,
    pub findings: Vec<Finding>,
    pub facades: BTreeMap<String, usize>,
    pub container: BTreeMap<String, usize>,
    pub property_reads: Vec<PropertyRead>,
    pub parse_errors: usize,
    pub first_parse_error: Option<String>,
}

const FACADE_ALIASES: &[&str] = &[
    "App",
    "Arr",
    "Artisan",
    "Auth",
    "Blade",
    "Broadcast",
    "Bus",
    "Cache",
    "Concurrency",
    "Config",
    "Context",
    "Cookie",
    "Crypt",
    "Date",
    "DB",
    "Eloquent",
    "Event",
    "File",
    "Gate",
    "Hash",
    "Http",
    "Js",
    "Lang",
    "Log",
    "Mail",
    "Notification",
    "Number",
    "Password",
    "Process",
    "Queue",
    "RateLimiter",
    "Redirect",
    "Request",
    "Response",
    "Route",
    "Schedule",
    "Schema",
    "Session",
    "Storage",
    "Str",
    "URL",
    "Uri",
    "Validator",
    "View",
    "Vite",
];

const RELATION_METHODS: &[&str] = &[
    "hasOne",
    "hasMany",
    "belongsTo",
    "belongsToMany",
    "hasOneThrough",
    "hasManyThrough",
    "morphTo",
    "morphOne",
    "morphMany",
    "morphToMany",
    "morphedByMany",
];

const MORPH_RELATIONS: &[&str] = &[
    "morphTo",
    "morphOne",
    "morphMany",
    "morphToMany",
    "morphedByMany",
];

const MORPH_COLUMNS: &[&str] = &[
    "morphs",
    "nullableMorphs",
    "uuidMorphs",
    "nullableUuidMorphs",
    "ulidMorphs",
    "nullableUlidMorphs",
    "numericMorphs",
    "nullableNumericMorphs",
];

/// `DB::...` methods that take SQL text.
const DB_RAW_METHODS: &[&str] = &[
    "raw",
    "select",
    "selectOne",
    "selectResultSets",
    "scalar",
    "statement",
    "unprepared",
    "affectingStatement",
    "insert",
    "update",
    "delete",
    "cursor",
];

const SHELL_FUNCTIONS: &[&str] = &[
    "exec",
    "shell_exec",
    "system",
    "passthru",
    "proc_open",
    "popen",
    "pcntl_exec",
];

const CALLBACK_FUNCTIONS: &[&str] = &[
    "call_user_func",
    "call_user_func_array",
    "forward_static_call",
    "forward_static_call_array",
];

const EAGER_METHODS: &[&str] = &["with", "load", "loadMissing", "loadMorph", "withWhereHas"];

/// Parses `source` and collects its facts. Never fails: a file the parser can't fully read
/// still yields what it could parse, plus a parse error count.
pub fn scan(source: &[u8]) -> FileFacts {
    let arena = LocalArena::new();
    let program = parse_file_content(&arena, FileId::zero(), source);
    let mut walker = Scanner::new(source);
    walker.facts.lines = count_lines(source);
    walker.facts.parse_errors = program.errors.len();
    walker.facts.first_parse_error = program.errors.first().map(|e| {
        let line = walker.line(e.span().start.offset);
        format!("line {line}: {e}")
    });
    walker.scopes.push(Scope::default());
    walker.walk_program(program, &mut ());
    walker.close_scope();
    walker.facts
}

pub fn count_lines(source: &[u8]) -> usize {
    if source.is_empty() {
        return 0;
    }
    let newlines = source.iter().filter(|&&b| b == b'\n').count();
    if source.ends_with(b"\n") {
        newlines
    } else {
        newlines + 1
    }
}

#[derive(Default)]
struct Scope {
    eager: HashSet<String>,
    reads: Vec<usize>,
}

struct Scanner {
    line_starts: Vec<u32>,
    namespace: Option<String>,
    /// Lower-cased alias -> fully qualified name.
    uses: HashMap<String, String>,
    facts: FileFacts,
    class_stack: Vec<usize>,
    scopes: Vec<Scope>,
    loop_depth: usize,
    current_method: Option<String>,
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl Scanner {
    fn new(source: &[u8]) -> Self {
        let mut line_starts = vec![0u32];
        for (i, b) in source.iter().enumerate() {
            if *b == b'\n' {
                line_starts.push(i as u32 + 1);
            }
        }
        Self {
            line_starts,
            namespace: None,
            uses: HashMap::new(),
            facts: FileFacts::default(),
            class_stack: Vec::new(),
            scopes: Vec::new(),
            loop_depth: 0,
            current_method: None,
        }
    }

    fn line(&self, offset: u32) -> u32 {
        match self.line_starts.binary_search(&offset) {
            Ok(i) => i as u32 + 1,
            Err(i) => i as u32,
        }
    }

    fn add(&mut self, cat: Cat, span: impl HasSpan, kind: impl Into<String>) {
        let line = self.line(span.span().start.offset);
        self.facts.findings.push(Finding {
            cat,
            line,
            kind: kind.into(),
        });
    }

    fn resolve(&self, raw: &str) -> String {
        if let Some(stripped) = raw.strip_prefix('\\') {
            return stripped.to_owned();
        }
        let (first, rest) = match raw.split_once('\\') {
            Some((first, rest)) => (first, Some(rest)),
            None => (raw, None),
        };
        if let Some(fqn) = self.uses.get(&first.to_ascii_lowercase()) {
            return match rest {
                Some(rest) => format!("{fqn}\\{rest}"),
                None => fqn.clone(),
            };
        }
        match &self.namespace {
            Some(ns) if !ns.is_empty() => format!("{ns}\\{raw}"),
            _ => raw.to_owned(),
        }
    }

    fn resolve_identifier(&self, identifier: &Identifier<'_>) -> String {
        self.resolve(&text(identifier.value()))
    }

    /// The facade (or global alias) a static call goes through, such as `DB`.
    fn facade(&self, identifier: &Identifier<'_>) -> Option<String> {
        let raw = text(identifier.value());
        let fqn = self.resolve(&raw);
        if let Some(name) = fqn.strip_prefix("Illuminate\\Support\\Facades\\") {
            return Some(name.to_owned());
        }
        let global = if raw.starts_with('\\')
            || !raw.contains('\\') && self.uses.contains_key(&raw.to_ascii_lowercase())
        {
            fqn.as_str()
        } else if self.namespace.is_none() {
            raw.as_str()
        } else {
            return None;
        };
        FACADE_ALIASES.contains(&global).then(|| global.to_owned())
    }

    /// `Validator::make(...)` through the facade or its global alias.
    fn is_validator_make(&self, call: &StaticMethodCall<'_>) -> bool {
        let ClassLikeMemberSelector::Identifier(method) = &call.method else {
            return false;
        };
        let Expression::Identifier(class) = call.class else {
            return false;
        };
        text(method.value) == "make" && self.facade(class).as_deref() == Some("Validator")
    }

    fn current_class(&self) -> Option<usize> {
        self.class_stack.last().copied()
    }

    fn push_class(&mut self, class: ClassFacts) {
        self.facts.classes.push(class);
        self.class_stack.push(self.facts.classes.len() - 1);
    }

    fn close_scope(&mut self) {
        if let Some(scope) = self.scopes.pop() {
            for index in scope.reads {
                let read = &mut self.facts.property_reads[index];
                read.eager_in_scope = scope.eager.contains(&read.name);
            }
        }
    }

    fn class_header(
        &self,
        name: String,
        kind: ClassKind,
        line: u32,
        extends: Option<&Extends<'_>>,
        implements: Option<&Implements<'_>>,
    ) -> ClassFacts {
        let fqn = match (&self.namespace, kind) {
            (_, ClassKind::Anonymous) => name,
            (Some(ns), _) if !ns.is_empty() => format!("{ns}\\{name}"),
            _ => name,
        };
        ClassFacts {
            fqn,
            kind,
            line,
            extends: extends
                .and_then(|e| e.types.iter().next())
                .map(|t| self.resolve_identifier(t)),
            implements: implements
                .map(|i| i.types.iter().map(|t| self.resolve_identifier(t)).collect())
                .unwrap_or_default(),
            traits: Vec::new(),
            relations: Vec::new(),
            with: Vec::new(),
            authorize: None,
        }
    }

    fn check_implements_scope(&mut self, implements: Option<&Implements<'_>>) {
        let Some(implements) = implements else { return };
        for t in implements.types.iter() {
            if self.resolve_identifier(t) == "Illuminate\\Database\\Eloquent\\Scope" {
                self.add(Cat::GlobalScope, t, "implements Scope");
            }
        }
    }

    fn record_use_item(&mut self, prefix: Option<&str>, item: &UseItem<'_>) {
        let name = text(item.name.value());
        let name = name.trim_start_matches('\\');
        let fqn = match prefix {
            Some(prefix) => format!(
                "{}\\{name}",
                prefix.trim_start_matches('\\').trim_end_matches('\\')
            ),
            None => name.to_owned(),
        };
        let alias = match &item.alias {
            Some(alias) => text(alias.identifier.value),
            None => fqn.rsplit('\\').next().unwrap_or(&fqn).to_owned(),
        };
        self.uses.insert(alias.to_ascii_lowercase(), fqn.clone());
        self.facts.imports.push(fqn);
    }

    /// String literals in the arguments of `with(...)`/`load(...)`: relation names to treat as
    /// eager-loaded in the current scope.
    fn collect_eager(&mut self, arguments: &ArgumentList<'_>) {
        let mut names = Vec::new();
        for argument in arguments.arguments.iter() {
            collect_strings(argument_value(argument), &mut names);
        }
        if let Some(scope) = self.scopes.last_mut() {
            for name in names {
                for part in name.split('.') {
                    let part = part.split(':').next().unwrap_or(part).trim();
                    if !part.is_empty() {
                        scope.eager.insert(part.to_owned());
                    }
                }
            }
        }
    }

    fn count_facade(&mut self, name: &str) {
        *self.facts.facades.entry(name.to_owned()).or_default() += 1;
    }

    fn count_container(&mut self, kind: &str) {
        *self.facts.container.entry(kind.to_owned()).or_default() += 1;
    }

    fn method_call(
        &mut self,
        object: &Expression<'_>,
        method: &ClassLikeMemberSelector<'_>,
        arguments: &ArgumentList<'_>,
    ) {
        let name = match method {
            ClassLikeMemberSelector::Identifier(identifier) => text(identifier.value),
            ClassLikeMemberSelector::Variable(_) | ClassLikeMemberSelector::Expression(_) => {
                self.add(Cat::Dynamic, method, "->$method()");
                return;
            }
            ClassLikeMemberSelector::Missing(_) => return,
        };
        let on_this = is_this(object);

        if QUERY_RAW_METHODS.contains(&name.as_str()) {
            self.add(Cat::RawSql, method, format!("->{name}()"));
        } else if DB_RAW_METHODS.contains(&name.as_str())
            && name != "raw"
            && self.is_db_connection(object)
        {
            self.add(Cat::RawSql, method, format!("DB::connection()->{name}()"));
        }

        match name.as_str() {
            "validate" | "validateWithBag" => {
                let receiver = match object {
                    Expression::Variable(Variable::Direct(v)) => {
                        let var = text(v.name);
                        if var.to_ascii_lowercase().contains("validator") {
                            None
                        } else {
                            Some(format!("{var}->{name}()"))
                        }
                    }
                    Expression::Call(Call::Function(f))
                        if function_name(f).as_deref() == Some("request") =>
                    {
                        Some(format!("request()->{name}()"))
                    }
                    // `Validator::make(...)->validate()` and `validator(...)->validate()`: the
                    // inner call is already counted.
                    Expression::Call(Call::Function(f))
                        if function_name(f).as_deref() == Some("validator") =>
                    {
                        None
                    }
                    Expression::Call(Call::StaticMethod(call)) if self.is_validator_make(call) => {
                        None
                    }
                    _ => Some(format!("->{name}()")),
                };
                if let Some(kind) = receiver {
                    self.add(Cat::InlineValidation, method, kind);
                }
            }
            "addGlobalScope" => self.add(Cat::GlobalScope, method, "->addGlobalScope()"),
            "softDeletes" | "softDeletesTz" | "softDeletesDatetime" => {
                self.add(Cat::SoftDeletes, method, format!("->{name}() column"));
            }
            "make" | "makeWith" | "bind" | "singleton" | "scoped" | "instance"
                if is_app_container(object) =>
            {
                self.count_container(&format!("app->{name}()"));
            }
            _ => {}
        }

        if MORPH_COLUMNS.contains(&name.as_str()) {
            self.add(Cat::Morph, method, format!("->{name}() column"));
        }
        if RELATION_METHODS.contains(&name.as_str()) && on_this {
            if MORPH_RELATIONS.contains(&name.as_str()) {
                self.add(Cat::Morph, method, format!("{name}()"));
            }
            if let Some(class) = self.current_class()
                && let Some(current_method) = &self.current_method
            {
                let entry = (current_method.clone(), name.clone());
                let relations = &mut self.facts.classes[class].relations;
                if !relations.contains(&entry) {
                    relations.push(entry);
                }
            }
        }
        if EAGER_METHODS.contains(&name.as_str()) {
            self.collect_eager(arguments);
        }
    }

    fn is_db_connection(&self, object: &Expression<'_>) -> bool {
        match object {
            Expression::Call(Call::StaticMethod(call)) => {
                matches!(call.class, Expression::Identifier(identifier) if self.facade(identifier).as_deref() == Some("DB"))
            }
            Expression::Call(Call::Method(call)) => {
                matches!(&call.method, ClassLikeMemberSelector::Identifier(m) if m.value == b"connection")
            }
            _ => false,
        }
    }

    fn property_read(&mut self, object: &Expression<'_>, property: &ClassLikeMemberSelector<'_>) {
        match property {
            ClassLikeMemberSelector::Identifier(identifier) => {
                let on_this_class = if is_this(object) {
                    self.current_class()
                } else {
                    None
                };
                if is_this(object) && on_this_class.is_none() {
                    return;
                }
                let line = self.line(identifier.span.start.offset);
                self.facts.property_reads.push(PropertyRead {
                    name: text(identifier.value),
                    line,
                    on_this_class,
                    in_loop: self.loop_depth > 0,
                    eager_in_scope: false,
                });
                let index = self.facts.property_reads.len() - 1;
                if let Some(scope) = self.scopes.last_mut() {
                    scope.reads.push(index);
                }
            }
            ClassLikeMemberSelector::Variable(_) | ClassLikeMemberSelector::Expression(_) => {
                self.add(Cat::Dynamic, property, "->$property");
            }
            ClassLikeMemberSelector::Missing(_) => {}
        }
    }
}

fn is_this(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::Variable(Variable::Direct(v)) if v.name == b"$this")
}

/// `$this->app` or `app()`.
fn is_app_container(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Access(Access::Property(access)) => {
            is_this(access.object)
                && matches!(&access.property, ClassLikeMemberSelector::Identifier(p) if p.value == b"app")
        }
        Expression::Call(Call::Function(call)) => function_name(call).as_deref() == Some("app"),
        _ => false,
    }
}

/// The lower-cased, unqualified name of a called function, or `None` for `$f()` and friends.
fn function_name(call: &FunctionCall<'_>) -> Option<String> {
    match call.function {
        Expression::Identifier(identifier) => {
            let raw = text(identifier.value());
            Some(raw.rsplit('\\').next().unwrap_or(&raw).to_ascii_lowercase())
        }
        _ => None,
    }
}

fn argument_value<'a>(argument: &'a Argument<'a>) -> &'a Expression<'a> {
    match argument {
        Argument::Positional(a) => a.value,
        Argument::Named(a) => a.value,
    }
}

fn collect_strings(expression: &Expression<'_>, out: &mut Vec<String>) {
    let elements = match expression {
        Expression::Literal(Literal::String(s)) => {
            if let Some(value) = s.value {
                out.push(text(value));
            }
            return;
        }
        Expression::Array(array) => &array.elements,
        Expression::LegacyArray(array) => &array.elements,
        _ => return,
    };
    for element in elements.iter() {
        match element {
            ArrayElement::KeyValue(kv) => collect_strings(kv.key, out),
            ArrayElement::Value(v) => collect_strings(v.value, out),
            _ => {}
        }
    }
}

/// The query builder methods that take raw SQL. App methods that happen to end in `Raw`
/// (`decryptRaw()`) are not SQL.
const QUERY_RAW_METHODS: &[&str] = &[
    "selectRaw",
    "fromRaw",
    "whereRaw",
    "orWhereRaw",
    "havingRaw",
    "orHavingRaw",
    "orderByRaw",
    "groupByRaw",
];

fn is_callable_literal(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Closure(_)
        | Expression::ArrowFunction(_)
        | Expression::PartialApplication(_) => true,
        Expression::Parenthesized(p) => is_callable_literal(p.expression),
        _ => false,
    }
}

impl<'ast, 'arena> MutWalker<'ast, 'arena, ()> for Scanner {
    fn walk_in_namespace(&mut self, namespace: &'ast Namespace<'arena>, _: &mut ()) {
        self.namespace = Some(
            namespace
                .name
                .as_ref()
                .map(|n| text(n.value()))
                .unwrap_or_default(),
        );
        self.uses.clear();
    }

    fn walk_in_use(&mut self, r#use: &'ast Use<'arena>, _: &mut ()) {
        match &r#use.items {
            UseItems::Sequence(sequence) => {
                for item in sequence.items.iter() {
                    self.record_use_item(None, item);
                }
            }
            UseItems::TypedSequence(_) | UseItems::TypedList(_) => {}
            UseItems::MixedList(list) => {
                let prefix = text(list.namespace.value());
                for item in list.items.iter() {
                    if item.r#type.is_none() {
                        self.record_use_item(Some(&prefix), &item.item);
                    }
                }
            }
        }
    }

    fn walk_in_class(&mut self, class: &'ast Class<'arena>, _: &mut ()) {
        let line = self.line(class.name.span.start.offset);
        let facts = self.class_header(
            text(class.name.value),
            ClassKind::Class,
            line,
            class.extends.as_ref(),
            class.implements.as_ref(),
        );
        self.check_implements_scope(class.implements.as_ref());
        self.push_class(facts);
    }

    fn walk_out_class(&mut self, _: &'ast Class<'arena>, _: &mut ()) {
        self.class_stack.pop();
    }

    fn walk_in_anonymous_class(&mut self, class: &'ast AnonymousClass<'arena>, _: &mut ()) {
        let line = self.line(class.new.span.start.offset);
        let facts = self.class_header(
            "class@anonymous".to_owned(),
            ClassKind::Anonymous,
            line,
            class.extends.as_ref(),
            class.implements.as_ref(),
        );
        self.check_implements_scope(class.implements.as_ref());
        self.push_class(facts);
    }

    fn walk_out_anonymous_class(&mut self, _: &'ast AnonymousClass<'arena>, _: &mut ()) {
        self.class_stack.pop();
    }

    fn walk_in_interface(&mut self, interface: &'ast Interface<'arena>, _: &mut ()) {
        let line = self.line(interface.name.span.start.offset);
        let facts = self.class_header(
            text(interface.name.value),
            ClassKind::Interface,
            line,
            None,
            None,
        );
        self.push_class(facts);
    }

    fn walk_out_interface(&mut self, _: &'ast Interface<'arena>, _: &mut ()) {
        self.class_stack.pop();
    }

    fn walk_in_trait(&mut self, r#trait: &'ast Trait<'arena>, _: &mut ()) {
        let line = self.line(r#trait.name.span.start.offset);
        let facts = self.class_header(text(r#trait.name.value), ClassKind::Trait, line, None, None);
        self.push_class(facts);
    }

    fn walk_out_trait(&mut self, _: &'ast Trait<'arena>, _: &mut ()) {
        self.class_stack.pop();
    }

    fn walk_in_enum(&mut self, r#enum: &'ast Enum<'arena>, _: &mut ()) {
        let line = self.line(r#enum.name.span.start.offset);
        let facts = self.class_header(
            text(r#enum.name.value),
            ClassKind::Enum,
            line,
            None,
            r#enum.implements.as_ref(),
        );
        self.push_class(facts);
    }

    fn walk_out_enum(&mut self, _: &'ast Enum<'arena>, _: &mut ()) {
        self.class_stack.pop();
    }

    fn walk_in_trait_use(&mut self, trait_use: &'ast TraitUse<'arena>, _: &mut ()) {
        for name in trait_use.trait_names.iter() {
            let fqn = self.resolve_identifier(name);
            if fqn == "Illuminate\\Database\\Eloquent\\SoftDeletes"
                || fqn.ends_with("\\SoftDeletes")
                || fqn == "SoftDeletes"
            {
                self.add(Cat::SoftDeletes, name, "use SoftDeletes");
            }
            if let Some(class) = self.current_class() {
                self.facts.classes[class].traits.push(fqn);
            }
        }
    }

    fn walk_in_attribute(&mut self, attribute: &'ast Attribute<'arena>, _: &mut ()) {
        let fqn = self.resolve_identifier(&attribute.name);
        if fqn == "Illuminate\\Database\\Eloquent\\Attributes\\ScopedBy" {
            self.add(Cat::GlobalScope, attribute.name, "#[ScopedBy]");
        }
    }

    fn walk_in_plain_property(&mut self, property: &'ast PlainProperty<'arena>, _: &mut ()) {
        let Some(class) = self.current_class() else {
            return;
        };
        for item in property.items.iter() {
            if let PropertyItem::Concrete(item) = item
                && item.variable.name == b"$with"
            {
                let mut names = Vec::new();
                collect_strings(item.value, &mut names);
                self.facts.classes[class].with.extend(names);
            }
        }
    }

    fn walk_in_method(&mut self, method: &'ast Method<'arena>, _: &mut ()) {
        let name = text(method.name.value);
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "__call" | "__callstatic" | "__get" | "__set"
        ) {
            let kind = match lower.as_str() {
                "__call" => "__call",
                "__callstatic" => "__callStatic",
                "__get" => "__get",
                _ => "__set",
            };
            self.add(Cat::MagicMethod, method.name, kind);
        }
        if lower == "authorize"
            && let Some(class) = self.current_class()
        {
            let returns_true = match &method.body {
                MethodBody::Concrete(block) => {
                    let statements: Vec<_> = block
                        .statements
                        .iter()
                        .filter(|s| !matches!(s, Statement::Noop(_)))
                        .collect();
                    matches!(
                        statements.as_slice(),
                        [Statement::Return(Return {
                            value: Some(Expression::Literal(Literal::True(_))),
                            ..
                        })]
                    )
                }
                MethodBody::Abstract(_) => false,
            };
            self.facts.classes[class].authorize = Some(if returns_true {
                Authorize::ReturnsTrue
            } else {
                Authorize::Logic
            });
        }
        self.current_method = Some(name);
        self.scopes.push(Scope::default());
    }

    fn walk_out_method(&mut self, _: &'ast Method<'arena>, _: &mut ()) {
        self.close_scope();
        self.current_method = None;
    }

    fn walk_in_function(&mut self, _: &'ast Function<'arena>, _: &mut ()) {
        self.scopes.push(Scope::default());
    }

    fn walk_out_function(&mut self, _: &'ast Function<'arena>, _: &mut ()) {
        self.close_scope();
    }

    fn walk_in_foreach(&mut self, _: &'ast Foreach<'arena>, _: &mut ()) {
        self.loop_depth += 1;
    }

    fn walk_out_foreach(&mut self, _: &'ast Foreach<'arena>, _: &mut ()) {
        self.loop_depth -= 1;
    }

    fn walk_in_for(&mut self, _: &'ast For<'arena>, _: &mut ()) {
        self.loop_depth += 1;
    }

    fn walk_out_for(&mut self, _: &'ast For<'arena>, _: &mut ()) {
        self.loop_depth -= 1;
    }

    fn walk_in_while(&mut self, _: &'ast While<'arena>, _: &mut ()) {
        self.loop_depth += 1;
    }

    fn walk_out_while(&mut self, _: &'ast While<'arena>, _: &mut ()) {
        self.loop_depth -= 1;
    }

    fn walk_in_do_while(&mut self, _: &'ast DoWhile<'arena>, _: &mut ()) {
        self.loop_depth += 1;
    }

    fn walk_out_do_while(&mut self, _: &'ast DoWhile<'arena>, _: &mut ()) {
        self.loop_depth -= 1;
    }

    fn walk_in_function_call(&mut self, call: &'ast FunctionCall<'arena>, _: &mut ()) {
        // Calling a variable (`$callback()`, `$next($request)`) is ordinary closure use;
        // only string callables (`call_user_func('name')`) count as dynamic.
        let Some(name) = function_name(call) else {
            return;
        };
        if SHELL_FUNCTIONS.contains(&name.as_str()) {
            self.add(Cat::Process, call.function, format!("{name}()"));
        } else if CALLBACK_FUNCTIONS.contains(&name.as_str()) {
            let first = call
                .argument_list
                .arguments
                .iter()
                .next()
                .map(argument_value);
            if !first.is_some_and(is_callable_literal) {
                self.add(Cat::Dynamic, call.function, format!("{name}()"));
            }
        } else if name == "create_function" {
            self.add(Cat::Dynamic, call.function, "create_function()");
        } else if name == "validator" && !call.argument_list.arguments.is_empty() {
            self.add(Cat::InlineValidation, call.function, "validator()");
        } else if name == "app" || name == "resolve" {
            self.count_container(&format!("{name}()"));
        }
    }

    fn walk_in_method_call(&mut self, call: &'ast MethodCall<'arena>, _: &mut ()) {
        self.method_call(call.object, &call.method, &call.argument_list);
    }

    fn walk_in_null_safe_method_call(
        &mut self,
        call: &'ast NullSafeMethodCall<'arena>,
        _: &mut (),
    ) {
        self.method_call(call.object, &call.method, &call.argument_list);
    }

    fn walk_in_static_method_call(&mut self, call: &'ast StaticMethodCall<'arena>, _: &mut ()) {
        let method = match &call.method {
            ClassLikeMemberSelector::Identifier(identifier) => text(identifier.value),
            ClassLikeMemberSelector::Variable(_) | ClassLikeMemberSelector::Expression(_) => {
                self.add(Cat::Dynamic, &call.method, "Class::$method()");
                return;
            }
            ClassLikeMemberSelector::Missing(_) => return,
        };
        match call.class {
            Expression::Identifier(identifier) => {
                let fqn = self.resolve_identifier(identifier);
                if let Some(facade) = self.facade(identifier) {
                    self.count_facade(&facade);
                    match (facade.as_str(), method.as_str()) {
                        ("DB", m) if DB_RAW_METHODS.contains(&m) => {
                            self.add(Cat::RawSql, &call.method, format!("DB::{m}()"))
                        }
                        ("Process", m) => {
                            self.add(Cat::Process, &call.method, format!("Process::{m}()"))
                        }
                        ("Validator", "make") => {
                            self.add(Cat::InlineValidation, &call.method, "Validator::make()")
                        }
                        (
                            "App",
                            "make" | "makeWith" | "bind" | "singleton" | "scoped" | "instance",
                        ) => {
                            self.count_container(&format!("App::{method}()"));
                        }
                        _ => {}
                    }
                } else if fqn == "Symfony\\Component\\Process\\Process"
                    && method == "fromShellCommandline"
                {
                    self.add(
                        Cat::Process,
                        &call.method,
                        "Symfony Process::fromShellCommandline()",
                    );
                } else if fqn == "Illuminate\\Database\\Eloquent\\Relations\\Relation"
                    && matches!(
                        method.as_str(),
                        "morphMap" | "enforceMorphMap" | "requireMorphMap"
                    )
                {
                    self.add(Cat::Morph, &call.method, format!("Relation::{method}()"));
                }
            }
            Expression::Variable(_) => self.add(Cat::Dynamic, call.class, "$class::method()"),
            _ => {}
        }
        if QUERY_RAW_METHODS.contains(&method.as_str()) {
            self.add(Cat::RawSql, &call.method, format!("::{method}()"));
        }
        if method == "addGlobalScope" {
            self.add(Cat::GlobalScope, &call.method, "addGlobalScope()");
        }
        if EAGER_METHODS.contains(&method.as_str()) {
            self.collect_eager(&call.argument_list);
        }
    }

    fn walk_in_property_access(&mut self, access: &'ast PropertyAccess<'arena>, _: &mut ()) {
        self.property_read(access.object, &access.property);
    }

    fn walk_in_null_safe_property_access(
        &mut self,
        access: &'ast NullSafePropertyAccess<'arena>,
        _: &mut (),
    ) {
        self.property_read(access.object, &access.property);
    }

    fn walk_in_instantiation(&mut self, instantiation: &'ast Instantiation<'arena>, _: &mut ()) {
        match instantiation.class {
            Expression::Identifier(identifier) => {
                if self.resolve_identifier(identifier) == "Symfony\\Component\\Process\\Process" {
                    self.add(Cat::Process, identifier, "new Symfony Process()");
                }
            }
            Expression::Static(_)
            | Expression::Self_(_)
            | Expression::Parent(_)
            | Expression::AnonymousClass(_) => {}
            other => self.add(Cat::Dynamic, other, "new $class"),
        }
    }

    fn walk_in_eval_construct(&mut self, eval: &'ast EvalConstruct<'arena>, _: &mut ()) {
        self.add(Cat::Dynamic, eval.eval, "eval()");
    }

    fn walk_in_shell_execute_string(
        &mut self,
        shell: &'ast ShellExecuteString<'arena>,
        _: &mut (),
    ) {
        self.add(Cat::Process, shell.left_backtick, "`backticks`");
    }

    fn walk_in_indirect_variable(&mut self, variable: &'ast IndirectVariable<'arena>, _: &mut ()) {
        self.add(Cat::Dynamic, variable, "${expr}");
    }

    fn walk_in_nested_variable(&mut self, variable: &'ast NestedVariable<'arena>, _: &mut ()) {
        self.add(Cat::Dynamic, variable, "$$variable");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(facts: &FileFacts, cat: Cat) -> Vec<String> {
        facts
            .findings
            .iter()
            .filter(|f| f.cat == cat)
            .map(|f| format!("{}:{}", f.line, f.kind))
            .collect()
    }

    #[test]
    fn finds_raw_sql_and_processes() {
        let facts = scan(
            br#"<?php
namespace App\Http;

use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Process;
use Symfony\Component\Process\Process as SymfonyProcess;

class X {
    public function run() {
        DB::select('select 1');
        $rows = User::query()->whereRaw('a = 1')->get();
        DB::connection('mysql')->statement('vacuum');
        exec('ls');
        $out = `ls -la`;
        Process::run('ls');
        new SymfonyProcess(['ls']);
        \DB::raw('1');
    }
}
"#,
        );
        assert_eq!(
            kinds(&facts, Cat::RawSql),
            [
                "10:DB::select()",
                "11:->whereRaw()",
                "12:DB::connection()->statement()",
                "17:DB::raw()"
            ]
        );
        assert_eq!(
            kinds(&facts, Cat::Process),
            [
                "13:exec()",
                "14:`backticks`",
                "15:Process::run()",
                "16:new Symfony Process()"
            ]
        );
        assert_eq!(facts.facades.get("DB"), Some(&3));
    }

    #[test]
    fn finds_dynamic_constructs() {
        let facts = scan(
            br#"<?php
class D {
    public function __call($m, $a) { return $this->$m(...$a); }
    public function go($o, $p, $c, $f) {
        eval('1;');
        $x = $$p;
        $y = $o->$p;
        new $c();
        call_user_func('strlen', 'x');
        call_user_func(fn () => 1);
        $f();
        $c::make();
    }
}
"#,
        );
        assert_eq!(kinds(&facts, Cat::MagicMethod), ["3:__call"]);
        assert_eq!(
            kinds(&facts, Cat::Dynamic),
            [
                "3:->$method()",
                "5:eval()",
                "6:$$variable",
                "7:->$property",
                "8:new $class",
                "9:call_user_func()",
                "12:$class::method()"
            ]
        );
    }

    #[test]
    fn relations_and_eager_loading() {
        let facts = scan(
            br#"<?php
namespace App\Models;
use Illuminate\Database\Eloquent\Model;
class Post extends Model {
    protected $with = ['tags'];
    public function author() { return $this->belongsTo(User::class); }
    public function comments() { return $this->morphMany(Comment::class, 'commentable'); }
    public function title() { return $this->author->name; }
}
"#,
        );
        let class = &facts.classes[0];
        assert_eq!(class.fqn, "App\\Models\\Post");
        assert_eq!(
            class.extends.as_deref(),
            Some("Illuminate\\Database\\Eloquent\\Model")
        );
        assert_eq!(
            class.relations,
            [
                ("author".to_owned(), "belongsTo".to_owned()),
                ("comments".to_owned(), "morphMany".to_owned())
            ]
        );
        assert_eq!(class.with, ["tags"]);
        assert_eq!(kinds(&facts, Cat::Morph), ["7:morphMany()"]);
        let mut reads: Vec<_> = facts
            .property_reads
            .iter()
            .map(|r| (r.name.as_str(), r.on_this_class))
            .collect();
        reads.sort_unstable();
        assert_eq!(reads, [("author", Some(0)), ("name", None)]);
    }

    #[test]
    fn eager_loading_marks_reads_in_the_same_method() {
        let facts = scan(
            br#"<?php
function index() {
    $posts = Post::with(['author:id,name', 'comments.user'])->get();
    foreach ($posts as $post) { echo $post->author->name . $post->editor->name; }
}
"#,
        );
        let flags: Vec<_> = facts
            .property_reads
            .iter()
            .map(|r| (r.name.as_str(), r.in_loop, r.eager_in_scope))
            .collect();
        assert!(flags.contains(&("author", true, true)));
        assert!(flags.contains(&("editor", true, false)));
    }

    #[test]
    fn form_request_authorize() {
        let facts = scan(
            br#"<?php
use Illuminate\Foundation\Http\FormRequest;
class A extends FormRequest { public function authorize(): bool { return true; } }
class B extends FormRequest { public function authorize(): bool { return $this->user()->isAdmin(); } }
class C extends FormRequest { public function rules(): array { return []; } }
"#,
        );
        let authorize: Vec<_> = facts.classes.iter().map(|c| c.authorize).collect();
        assert_eq!(
            authorize,
            [Some(Authorize::ReturnsTrue), Some(Authorize::Logic), None]
        );
    }

    #[test]
    fn php_84_syntax_parses() {
        let facts = scan(
            br#"<?php
class Point {
    public private(set) int $x = 0;
    public string $label { get => strtoupper($this->label); }
    public function __construct() {}
}
$p = new Point()->x;
"#,
        );
        assert_eq!(facts.parse_errors, 0, "{:?}", facts.first_parse_error);
    }

    #[test]
    fn counts_lines() {
        assert_eq!(count_lines(b""), 0);
        assert_eq!(count_lines(b"a"), 1);
        assert_eq!(count_lines(b"a\n"), 1);
        assert_eq!(count_lines(b"a\nb"), 2);
    }
}
