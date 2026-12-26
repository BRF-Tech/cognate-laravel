//! Macros PHP runs in place of a method the framework has. PHP comes to a class's own method before
//! a macro of its name, so a macro changes what a call does only where the class passes the call on
//! to another object: Eloquent's builder and a relation to the query, `DB` to the connection, `Http`
//! to the request it makes. `Request::validate()` and the signature checks are themselves macros,
//! which a later one replaces.

use std::collections::{BTreeMap, BTreeSet};

use crate::body::{BUILDER_METHODS, listed};
use crate::facts::Facts;
use crate::php::{self, Expr};

const BUILDER: &str = "Illuminate\\Database\\Eloquent\\Builder";
const RELATIONS: &str = "Illuminate\\Database\\Eloquent\\Relations\\";

/// What a macro is registered on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum On {
    Builder,
    Relation,
    Database,
    Http,
    Request,
}

impl On {
    fn of(class: &str) -> Option<Self> {
        let class = class.trim_start_matches('\\');
        let facade = class.strip_prefix("Illuminate\\Support\\Facades\\");
        Some(match facade.unwrap_or(class) {
            BUILDER => Self::Builder,
            "DB" | "Illuminate\\Database\\DatabaseManager" => Self::Database,
            "Http" | "Illuminate\\Http\\Client\\Factory" => Self::Http,
            "Request" | "Illuminate\\Http\\Request" => Self::Request,
            class if class.starts_with(RELATIONS) => Self::Relation,
            _ => return None,
        })
    }

    /// Whether PHP comes to a macro before the framework's method of this name.
    fn first(self, name: &str) -> bool {
        match self {
            Self::Builder => listed(QUERY_METHODS, name) && !listed(BUILDER_METHODS, name),
            Self::Relation => listed(QUERY_METHODS, name) || listed(BUILDER_METHODS, name),
            Self::Database => listed(CONNECTION_METHODS, name),
            Self::Http => listed(HTTP_METHODS, name),
            Self::Request => listed(REQUEST_MACROS, name),
        }
    }
}

/// The macros of an app: what each is registered on, and its name, `None` where the code computes
/// it.
#[derive(Debug, Default)]
pub struct Macros(BTreeSet<(On, Option<String>)>);

impl Macros {
    /// What the booted app holds (`booted`) and what the app's source registers, which may run
    /// later.
    pub(crate) fn of(facts: &Facts, booted: Option<&BTreeMap<String, BTreeSet<String>>>) -> Self {
        let mut all = BTreeSet::new();
        for (class, names) in booted.into_iter().flatten() {
            if let Some(on) = On::of(class) {
                all.extend(names.iter().map(|name| (on, Some(name.clone()))));
            }
        }
        for file in facts.app_php_files().iter().filter_map(|f| facts.parse(f)) {
            // What a service provider registers under a name it computes is among the booted ones.
            let ran = booted.is_some() && file.classes.iter().any(|c| is_provider(facts, &c.fqn));
            let mut read = |e: &Expr| {
                let Some((on, names)) = registered(facts, e) else {
                    return;
                };
                match names {
                    Some(names) => all.extend(names.into_iter().map(|name| (on, Some(name)))),
                    None if ran => {}
                    None => {
                        all.insert((on, None));
                    }
                }
            };
            let methods = file.classes.iter().flat_map(|c| &c.methods);
            let bodies = methods.chain(&file.functions).map(|f| &f.body);
            for s in bodies.chain([&file.statements]).flatten() {
                php::visit_stmt(s, &mut read);
            }
        }
        Self(all)
    }

    /// Whether a query, or a relation that passes the call on to one, may have a macro of this
    /// name: PHP runs it before a model's scope.
    pub(crate) fn on_query(&self, name: &str) -> bool {
        [On::Builder, On::Relation]
            .into_iter()
            .any(|on| self.0.contains(&(on, None)) || self.0.contains(&(on, Some(name.to_owned()))))
    }

    /// Whether PHP may run a macro where the framework has a method of this name.
    pub(crate) fn before(&self, name: &str) -> bool {
        self.0
            .iter()
            .any(|(on, of)| of.as_ref().is_none_or(|n| n == name) && on.first(name))
    }
}

fn is_provider(facts: &Facts, class: &str) -> bool {
    let parents = facts.ancestors(class);
    parents.iter().any(|p| p.ends_with("ServiceProvider"))
}

/// What `X::macro($name, ..)` or `X::mixin($object)` registers on a class of [`On`]: the names,
/// `None` where the code computes them.
fn registered(facts: &Facts, e: &Expr) -> Option<(On, Option<Vec<String>>)> {
    let (on, method, args) = match e {
        Expr::StaticCall {
            class,
            method,
            args,
        } => {
            let on = On::of(class).or_else(|| {
                let parents = facts.ancestors(class);
                parents.iter().find_map(|parent| On::of(parent))
            });
            (on?, method, args)
        }
        // A scope gives the query it is applied to a macro.
        Expr::MethodCall { method, args, .. } => (On::Builder, method, args),
        _ => return None,
    };
    let given = Expr::positional(args, 0);
    if method.eq_ignore_ascii_case("macro") {
        return Some(match given {
            Some(Expr::Str(name)) => (on, Some(vec![name.clone()])),
            _ => (on, None),
        });
    }
    if method.eq_ignore_ascii_case("mixin") {
        return Some((on, given.and_then(|e| mixed_in(facts, e))));
    }
    None
}

/// The macros `mixin($object)` registers: the object's methods, private ones aside, its parents'
/// among them. `None` where the class isn't the app's.
fn mixed_in(facts: &Facts, object: &Expr) -> Option<Vec<String>> {
    let Expr::New { class, .. } = object else {
        return None;
    };
    let mut out = Vec::new();
    let mut next = Some(class.clone());
    for _ in 0..16 {
        let Some(class) = next else {
            return Some(out);
        };
        let class = class.trim_start_matches('\\');
        let (_, file) = facts.class(class)?;
        let class = file.class(class)?;
        if !class.traits.is_empty() {
            return None;
        }
        out.extend(class.methods.iter().map(|m| m.name.clone()));
        next = class.extends.clone();
    }
    None
}

/// Laravel's own macros of a request, which its provider registers before the app's.
const REQUEST_MACROS: &str = "\
    hasValidRelativeSignature hasValidRelativeSignatureWhileIgnoring hasValidSignature \
    hasValidSignatureWhileIgnoring validate validateWithBag";

/// The public methods of the query builder (Laravel 13).
const QUERY_METHODS: &str = "\
    addBinding addNestedHavingQuery addNestedWhereQuery addSelect addWhereExistsQuery afterQuery \
    aggregate applyAfterQueryCallbacks applyBeforeQueryCallbacks average avg beforeQuery \
    castBinding chunk chunkById chunkByIdDesc chunkMap cleanBindings clone cloneWithout \
    cloneWithoutBindings count crossJoin crossJoinSub cursor cursorPaginate dd ddRawSql \
    decrement decrementEach delete distinct doesntExist doesntExistOr dump dumpRawSql \
    dynamicWhere each eachById exists existsOr fetchUsing find findOr first firstOrFail \
    forNestedWhere forPage forPageAfterId forPageBeforeId forceIndex from fromRaw fromSub get \
    getBindings getColumns getConnection getCountForPagination getGrammar getLimit getOffset \
    getProcessor getRawBindings groupBy groupByRaw groupLimit having havingBetween havingNested \
    havingNotBetween havingNotNull havingNull havingRaw ignoreIndex implode inOrderOf \
    inRandomOrder increment incrementEach insert insertGetId insertOrIgnore \
    insertOrIgnoreReturning insertOrIgnoreUsing insertReturning insertUsing join joinLateral \
    joinSub joinWhere latest lazy lazyById lazyByIdDesc leftJoin leftJoinLateral leftJoinSub \
    leftJoinWhere limit lock lockForNoKeyUpdate lockForUpdate max mergeBindings mergeWheres min \
    newQuery numericAggregate offset oldest orHaving orHavingBetween orHavingNotBetween \
    orHavingNotNull orHavingNull orHavingRaw orWhere orWhereAfterToday orWhereAll orWhereAny \
    orWhereBeforeToday orWhereBetween orWhereBetweenColumns orWhereBinary orWhereColumn \
    orWhereDate orWhereDay orWhereExists orWhereFullText orWhereFuture orWhereIn \
    orWhereIntegerInRaw orWhereIntegerNotInRaw orWhereJsonContains orWhereJsonContainsKey \
    orWhereJsonDoesntContain orWhereJsonDoesntContainKey orWhereJsonDoesntOverlap \
    orWhereJsonLength orWhereJsonOverlaps orWhereLike orWhereMonth orWhereNone orWhereNot \
    orWhereNotBetween orWhereNotBetweenColumns orWhereNotBinary orWhereNotExists orWhereNotIn \
    orWhereNotLike orWhereNotNull orWhereNowOrFuture orWhereNowOrPast orWhereNull \
    orWhereNullSafeEquals orWherePast orWhereRaw orWhereRowValues orWhereTime orWhereToday \
    orWhereTodayOrAfter orWhereTodayOrBefore orWhereValueBetween orWhereValueNotBetween \
    orWhereVectorDistanceLessThan orWhereYear orderBy orderByDesc orderByRaw \
    orderByVectorDistance orderedChunkById paginate pipe pluck prepareValueAndOperator raw \
    rawValue reorder reorderDesc rightJoin rightJoinSub rightJoinWhere select selectExpression \
    selectRaw selectSub selectVectorDistance setBindings sharedLock simplePaginate skip sole \
    soleValue straightJoin straightJoinSub straightJoinWhere sum take tap timeout toRawSql toSql \
    truncate union unionAll update updateFrom updateOrInsert updateReturning upsert useIndex \
    useWritePdo value where whereAfterToday whereAll whereAny whereBeforeToday whereBetween \
    whereBetweenColumns whereBinary whereColumn whereDate whereDay whereExists whereFullText \
    whereFuture whereIn whereIntegerInRaw whereIntegerNotInRaw whereJsonContains \
    whereJsonContainsKey whereJsonDoesntContain whereJsonDoesntContainKey whereJsonDoesntOverlap \
    whereJsonLength whereJsonOverlaps whereLike whereMonth whereNested whereNone whereNot \
    whereNotBetween whereNotBetweenColumns whereNotBinary whereNotExists whereNotIn whereNotLike \
    whereNotNull whereNowOrFuture whereNowOrPast whereNull whereNullSafeEquals wherePast \
    whereRaw whereRowValues whereTime whereToday whereTodayOrAfter whereTodayOrBefore \
    whereValueBetween whereValueNotBetween whereVectorDistanceLessThan whereVectorSimilarTo \
    whereYear";

/// The public methods of a database connection (Laravel 13).
const CONNECTION_METHODS: &str = "\
    affectingStatement afterCommit afterRollBack allowQueryDurationHandlersToRunAgain \
    beforeExecuting beforeStartingTransaction beginTransaction bindValues commit cursor delete \
    disableQueryLog disconnect enableQueryLog escape flushQueryLog forgetRecordModificationState \
    getConfig getDatabaseName getDirectPdo getDirectPdoConfig getDriverName getDriverTitle \
    getEventDispatcher getLastCommitId getName getNameWithReadWriteType getPdo getPostProcessor \
    getQueryGrammar getQueryLog getRawDirectPdo getRawPdo getRawQueryLog getRawReadPdo \
    getReadPdo getResolver getSchemaBuilder getSchemaGrammar getServerVersion getTablePrefix \
    hasCommitId hasDirectConnection hasModifiedRecords insert listen logQuery logging \
    mergeCommitIds prepareBindings pretend pretending query raw reconnect \
    reconnectIfMissingConnection recordsHaveBeenModified resetTotalQueryDuration resolverFor \
    rollBack scalar select selectFromWriteConnection selectOne selectResultSets setDatabaseName \
    setDirectPdo setDirectPdoConfig setEventDispatcher setPdo setPostProcessor setQueryGrammar \
    setReadPdo setReadPdoConfig setReadWriteType setReconnector setRecordModificationState \
    setSchemaGrammar setTablePrefix setTransactionManager statement table threadCount \
    totalQueryDuration transaction transactionLevel unprepared unsetEventDispatcher \
    unsetTransactionManager update useDefaultPostProcessor useDefaultQueryGrammar \
    useDefaultSchemaGrammar useWriteConnectionWhenReading usingReadPdo usingWritePdo \
    whenQueryingForLongerThan whenTransactionRunsLongerThan withoutAffectingStickiness \
    withoutPretending withoutTablePrefix";

/// The public methods of the HTTP client's request that send or shape one (Laravel 13).
const HTTP_METHODS: &str = "\
    accept acceptJson afterResponse allowStrayRequests asForm asJson asMultipart async attach \
    baseUrl batch beforeSending bodyFormat buildBeforeSendingHandler buildClient \
    buildHandlerStack buildRecorderHandler buildStubHandler connectTimeout contentType \
    createClient dd delete dontTruncateExceptions dump get getPromise head \
    isAllowedRequestUrl maxRedirects mergeOptions patch pool post preventStrayRequests \
    pushHandlers put query replaceHeaders retry runBeforeSendingCallbacks send setClient \
    setHandler sink stub throw throwIf throwUnless timeout truncateExceptionsAt withAttributes \
    withBasicAuth withBody withCookies withDigestAuth withHeader withHeaders withMiddleware \
    withNtlmAuth withOptions withQueryParameters withRequestMiddleware withResponseMiddleware \
    withToken withUrlParameters withUserAgent withoutRedirecting withoutVerifying";
