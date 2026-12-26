//! Local scopes of Eloquent models (Laravel 13 `Model::__callStatic()`, `Builder::__call()`,
//! `Builder::callScope()`): `scopeActive()` and `#[Scope] protected function active()`, called
//! on a query, on a relation or on the model's class.
//!
//! A scope whose body only chains on its query is inlined into the caller's query, with what the
//! call passes in place of its parameters (`body_scope_args.rs`). PHP nests the conditions it
//! adds in a group of their own where one is an `or` ([`grouped`]).

use super::T;
use crate::ir;
use crate::models::ELOQUENT_ATTRIBUTES;
use crate::php::{self, Arg, Expr, FunctionLike, Param, Stmt, Visibility};
use crate::report::GapClass;

/// The methods Eloquent's `Model` and its traits declare (12.78 and 13.46): called on a model's
/// class, one of them runs and not a scope of its name.
const MODEL_METHODS: &str = "\
    addCastAttributesToArray addDateAttributesToArray addGlobalScope addGlobalScopes \
    addMutatedAttributesToArray addObservableEvents all append asDate asDateTime asDecimal \
    asJson asTimestamp attemptToAutoloadRelation attributesToArray autoloadRelationsUsing \
    automaticallyEagerLoadRelationships belongsTo belongsToMany boot bootHasEvents \
    bootHasGlobalScopes bootIfNotBooted bootSoftDeletes bootTraits booted booting \
    broadcastChannel broadcastChannelRoute cacheMutatedAttributes callNamedScope castAttribute \
    castAttributeAsEncryptedString castAttributeAsHashedString castAttributeAsJson casts \
    childRouteBindingRelationshipName clearBootedModels clearRecursiveCallValue \
    compareClassCastableAttribute created creating currentEncrypter decrement decrementEach \
    decrementEachQuietly decrementQuietly delete deleteOrFail deleteQuietly deleted deleting \
    destroy deviateClassCastableAttribute discardChanges dispatchesEvents encryptUsing \
    ensureCastsAreStringValues escapeWhenCastingToString except fill fillJsonAttribute \
    fillable fillableFromArray filterModelEventResults finishSave fireCustomModelEvent \
    fireModelEvent flushEventListeners forceDelete forceDeleteQuietly forceDeleted \
    forceDeleting forceDestroy forceFill fresh freshTimestamp freshTimestampString \
    fromDateTime fromEncryptedString fromFloat fromJson getActualClassNameForMorph \
    getAllGlobalScopes getAppends getArrayAttributeByKey getArrayAttributeWithValue \
    getArrayableAppends getArrayableAttributes getArrayableItems getArrayableRelations \
    getAttribute getAttributeFromArray getAttributeMarkedMutatorMethods getAttributeValue \
    getAttributes getAttributesForInsert getCastType getCasts getChanges \
    getClassCastableAttributeValue getConnection getConnectionName getConnectionResolver \
    getCreatedAtColumn getDateFormat getDates getDeletedAtColumn getDirty getDirtyForUpdate \
    getEnumCaseFromValue getEnumCastableAttributeValue getEventDispatcher getFillable \
    getForeignKey getGlobalScope getGlobalScopes getGuarded getHidden getIncrementing \
    getJsonCastFlags getKey getKeyForSaveQuery getKeyForSelectQuery getKeyName getKeyType \
    getMorphClass getMorphs getMutatedAttributes getMutatorMethods getObservableEvents \
    getOriginal getOriginalWithoutRewindingModel getPerPage getPrevious \
    getQualifiedCreatedAtColumn getQualifiedDeletedAtColumn getQualifiedKeyName \
    getQualifiedUpdatedAtColumn getQueueableConnection getQueueableId getQueueableRelations \
    getRawOriginal getRecursionCache getRecursiveCallStack getRelation getRelationValue \
    getRelations getRelationshipFromMethod getRouteKey getRouteKeyName getStorableEnumValue \
    getTable getTouchedRelations getUpdatedAtColumn getVisible guard \
    guessBelongsToManyRelation guessBelongsToRelation guessResource guessResourceName \
    handleDiscardedAttributeViolationUsing handleLazyLoadingViolation \
    handleLazyLoadingViolationUsing handleMissingAttributeViolationUsing hasAnyGetMutator \
    hasAppended hasAttribute hasAttributeGetMutator hasAttributeMutator hasAttributeSetMutator \
    hasCast hasChanges hasGetMutator hasGlobalScope hasMany hasManyThrough hasNamedScope \
    hasOne hasOneThrough hasRelationAutoloadCallback hasSetMutator increment incrementEach \
    incrementEachQuietly incrementOrDecrement incrementOrDecrementEach incrementQuietly \
    initializeGuardsAttributes initializeHasAttributes initializeHasRelationships \
    initializeHasTimestamps initializeHidesAttributes initializeModelAttributes \
    initializeSoftDeletes initializeTraits insertAndSetId invokeRelationAutoloadCallbackFor is \
    isAutomaticallyEagerLoadingRelationships isClassCastable isClassComparable isClassDeviable \
    isClassSerializable isClean isCustomDateTimeCast isDateAttribute isDateCastable \
    isDateCastableWithCustomFormat isDecimalCast isDirty isEncryptedCastable \
    isEncryptedClassCastable isEnumCastable isFillable isForceDeleting isGuardableColumn \
    isGuarded isIgnoringTimestamps isIgnoringTouch isImmutableCustomDateTimeCast \
    isJsonCastable isMassPrunable isNot isPrunable isRelation isScopeMethodWithAttribute \
    isSoftDeletable isStandardDateFormat isUnguarded joiningTable joiningTableSegment \
    jsonSerialize load loadAggregate loadAvg loadCount loadExists loadMax loadMin loadMissing \
    loadMorph loadMorphAggregate loadMorphAvg loadMorphCount loadMorphMax loadMorphMin \
    loadMorphSum loadSum makeHidden makeHiddenIf makeVisible makeVisibleIf mergeAppends \
    mergeAttributeFromAttributeCasts mergeAttributeFromCachedCasts \
    mergeAttributeFromClassCasts mergeAttributesFromAttributeCasts \
    mergeAttributesFromCachedCasts mergeAttributesFromClassCasts mergeCasts \
    mergeDefaultAttributes mergeFillable mergeGuarded mergeHidden mergeVisible morphEagerTo \
    morphInstanceTo morphMany morphOne morphTo morphToMany morphedByMany mutateAttribute \
    mutateAttributeForArray mutateAttributeMarkedAttribute newBaseQueryBuilder newBelongsTo \
    newBelongsToMany newCollection newEloquentBuilder newFromBuilder newHasMany \
    newHasManyThrough newHasOne newHasOneThrough newInstance newModelQuery newMorphMany \
    newMorphOne newMorphTo newMorphToMany newPivot newQuery newQueryForRestoration \
    newQueryWithoutRelationships newQueryWithoutScope newQueryWithoutScopes newRelatedInstance \
    newRelatedThroughInstance newUniqueId normalizeCastClassResponse observe offsetExists \
    offsetGet offsetSet offsetUnset on onWriteConnection only originalIsEquivalent \
    parseCasterClass performDeleteOnModel performInsert performInsertOrIgnore performUpdate \
    preventAccessingMissingAttributes preventLazyLoading preventSilentlyDiscardingAttributes \
    preventsAccessingMissingAttributes preventsLazyLoading \
    preventsSilentlyDiscardingAttributes propagateRelationAutoloadCallbackToRelation push \
    pushQuietly qualifyColumn qualifyColumns query refresh refreshForUpdate \
    refreshSavedAttributes refreshUsingQuery registerGlobalScopes registerModelEvent \
    registerObserver reguard relationLoaded relationResolver relationsToArray \
    removeObservableEvents replicate replicateQuietly replicating resolveCasterClass \
    resolveChildRouteBinding resolveChildRouteBindingQuery resolveClassAttribute \
    resolveClassAttributeOverrides resolveConnection resolveCustomBuilderClass \
    resolveGlobalScopeAttributes resolveObserveAttributes resolveObserverClassName \
    resolveRelationUsing resolveResourceFromAttribute resolveRouteBinding \
    resolveRouteBindingQuery resolveSoftDeletableChildRouteBinding \
    resolveSoftDeletableRouteBinding restore restoreQuietly restored restoring retrieved \
    runSoftDelete save saveOrFail saveOrIgnore saveQuietly saved saving \
    serializeClassCastableAttribute serializeDate setAllGlobalScopes setAppends setAttribute \
    setAttributeMarkedMutatedAttributeValue setClassCastableAttribute setConnection \
    setConnectionResolver setCreatedAt setDateFormat setEnumCastableAttribute \
    setEventDispatcher setHidden setIncrementing setKeyName setKeyType setKeysForSaveQuery \
    setKeysForSelectQuery setMutatedAttributeValue setObservableEvents setPerPage \
    setRawAttributes setRecursiveCallValue setRelation setRelations setTable \
    setTouchedRelations setUniqueIds setUpdatedAt setVisible shouldBeStrict softDeleted \
    syncChanges syncOriginal syncOriginalAttribute syncOriginalAttributes through \
    throwMissingAttributeExceptionIfApplicable toArray toJson toPrettyJson toResource \
    totallyGuarded touch touchOwners touchQuietly touches transformModelValue trashed unguard \
    unguarded uniqueIds unsetConnectionResolver unsetEventDispatcher unsetRelation \
    unsetRelations update updateOrFail updateQuietly updateTimestamps updated updating \
    usesTimestamps usesUniqueIds wasChanged whenBooted with withRelationshipAutoloading \
    withoutAppends withoutBroadcasting withoutEvents withoutRecursion withoutRelation \
    withoutRelations withoutTimestamps withoutTimestampsOn withoutTouching withoutTouchingOn";

/// The public methods of Eloquent's `Builder` and the ones `SoftDeletes` adds to it (12.78 and
/// 13.46), which PHP finds before a scope.
pub(crate) const BUILDER_METHODS: &str = "\
    afterQuery applyAfterQueryCallbacks applyScopes chunk chunkById chunkByIdDesc chunkMap \
    clone create createOrFirst createQuietly cursor cursorPaginate decrement decrementEach \
    delete doesntHave doesntHaveMorph each eachById eagerLoadRelations except fillAndInsert \
    fillAndInsertGetId fillAndInsertOrIgnore fillForInsert find findMany findOr findOrFail \
    findOrNew findSole first firstOr firstOrCreate firstOrFail firstOrNew firstWhere \
    forceCreate forceCreateQuietly forceDelete fromQuery get getEagerLoads getGlobalMacro \
    getLimit getMacro getModel getModels getOffset getQuery getRelation has hasGlobalMacro \
    hasMacro hasMorph hasNamedScope hydrate increment incrementEach incrementOrCreate latest \
    lazy lazyById lazyByIdDesc make mergeConstraintsFrom modelKeys newModelInstance oldest \
    onClone onDelete orDoesntHave orDoesntHaveMorph orHas orHasMorph orWhere orWhereAttachedTo \
    orWhereBelongsTo orWhereDoesntHave orWhereDoesntHaveMorph orWhereDoesntHaveRelation \
    orWhereHas orWhereHasMorph orWhereKey orWhereKeyNot orWhereMorphDoesntHaveRelation \
    orWhereMorphRelation orWhereMorphedTo orWhereNot orWhereNotMorphedTo orWhereRelation \
    orderedChunkById paginate pipe pluck qualifyColumn qualifyColumns removedScopes scopes \
    setEagerLoads setModel setQuery simplePaginate sole soleValue tap toBase touch unless \
    update updateOrCreate upsert value valueOrFail when where whereAttachedTo whereBelongsTo \
    whereDoesntHave whereDoesntHaveMorph whereDoesntHaveRelation whereHas whereHasMorph \
    whereKey whereKeyNot whereMorphDoesntHaveRelation whereMorphRelation whereMorphedTo \
    whereNot whereNotMorphedTo whereRelation with withAggregate withAttributes withAvg \
    withCasts withCount withExists withGlobalScope withMax withMin withOnly \
    withSavepointIfNeeded withSum withWhereHas withWhereRelation without withoutEagerLoad \
    withoutEagerLoads withoutGlobalScope withoutGlobalScopes withoutGlobalScopesExcept \
    onlyTrashed restoreOrCreate createOrRestore withTrashed withoutTrashed";

pub(crate) fn listed(names: &str, name: &str) -> bool {
    names
        .split_whitespace()
        .any(|n| n.eq_ignore_ascii_case(name))
}

/// The query's calls that add no condition: they stay outside of the group.
const NO_CONDITION: &[&str] = &[
    "orderBy",
    "orderByDesc",
    "latest",
    "oldest",
    "limit",
    "take",
    "with",
    "withCount",
    "lockForUpdate",
    "sharedLock",
    "lock",
];

/// The parameter of the group's closure, which no PHP variable is named: an argument in it may
/// read any of the caller's.
const GROUP: &str = "cognate scope query";

/// The calls of a scope with its conditions as Laravel leaves them
/// (`Builder::addNewWheresWithinGroup()`): in one `where(fn ($q) => ..)` where one is an `or`, so
/// that it doesn't reach the conditions before or after the scope.
fn grouped(line: u32, links: Vec<(String, Vec<Arg>)>) -> Vec<(String, Vec<Arg>)> {
    if !links
        .iter()
        .any(|(method, _)| method.starts_with("orWhere"))
    {
        return links;
    }
    let (mut out, conditions): (Vec<_>, Vec<_>) = links
        .into_iter()
        .partition(|(method, _)| NO_CONDITION.contains(&method.as_str()));
    let chain =
        conditions
            .into_iter()
            .fold(Expr::Var(GROUP.to_owned()), |object, (method, args)| {
                Expr::MethodCall {
                    object: Box::new(object),
                    method,
                    args,
                    nullsafe: false,
                }
            });
    let group = FunctionLike {
        name: String::new(),
        line,
        end_line: line,
        params: vec![Param {
            name: GROUP.to_owned(),
            hint: None,
            union: false,
            nullable: false,
            default: None,
            variadic: false,
            by_ref: false,
            promoted: None,
            readonly: false,
            doc: None,
            attributes: Vec::new(),
        }],
        returns: None,
        body: vec![Stmt::Return(line, Some(chain))],
        is_static: false,
        visibility: Visibility::Public,
        uses: Vec::new(),
        arrow: true,
        doc: None,
        is_abstract: false,
        attributes: Vec::new(),
    };
    let closure = Arg {
        name: None,
        value: Expr::Closure(Box::new(group)),
        spread: false,
    };
    out.insert(0, ("where".to_owned(), vec![closure]));
    out
}

/// A query's own calls with an `or` among them: its conditions in one group, before the call that
/// runs it. The group's rules refuse a shape that isn't one `or` of conditions.
pub(super) fn or_group(line: u32, links: &[(&str, &[Arg])]) -> Vec<(String, Vec<Arg>)> {
    let mut links: Vec<(String, Vec<Arg>)> = links
        .iter()
        .map(|(method, args)| ((*method).to_owned(), args.to_vec()))
        .collect();
    let end = links.pop();
    let mut out = grouped(line, links);
    out.extend(end);
    out
}

/// Why a name that isn't a scope's runs none.
const NONE: &str = "";

impl T<'_, '_> {
    /// The local scope `name` calls on a query of `class`, or why PHP doesn't run one.
    pub(super) fn local_scope(
        &self,
        class: &str,
        name: &str,
    ) -> Result<FunctionLike, &'static str> {
        let app = self.app().ok_or(NONE)?;
        let (_, parsed) = app.facts.class(class).ok_or(NONE)?;
        let c = parsed.class(class).ok_or(NONE)?;
        let attribute = format!("{ELOQUENT_ATTRIBUTES}Scope");
        let own = c.method(name);
        let marked = own.filter(|f| f.attributes.iter().any(|a| a.name == attribute));
        let f = match marked {
            // From outside of the class PHP refuses to call a public one statically.
            Some(f) if f.visibility == Visibility::Protected && !f.is_static => f,
            Some(_) => return Err("a scope that isn't protected"),
            None => c.method(&format!("scope{name}")).ok_or(NONE)?,
        };
        if f.is_static || f.is_abstract {
            return Err("a static scope");
        }
        if listed(BUILDER_METHODS, name) {
            return Err("Eloquent's builder has a method of this name");
        }
        if app.facts.macros().on_query(name) {
            return Err("Eloquent's builder may have a macro of this name");
        }
        Ok(f.clone())
    }

    /// Whether `Class::name()` runs a local scope of the model: no method of that name is
    /// declared by the app's classes the model is built from or by Eloquent's.
    pub(super) fn static_scope(&self, class: &str, name: &str) -> bool {
        let Ok(f) = self.local_scope(class, name) else {
            return false;
        };
        let Some(app) = self.app() else {
            return false;
        };
        !listed(MODEL_METHODS, name)
            && !crate::models::source_chain(app.facts, class)
                .iter()
                .filter_map(|(_, c, file)| file.class(c)?.method(name))
                .any(|m| !m.name.eq_ignore_ascii_case(&f.name))
    }

    /// The calls the scope `name` of model `m` makes on its query, in order; `None` with a gap.
    pub(super) fn scope_links(
        &mut self,
        line: u32,
        m: &ir::Model,
        name: &str,
        args: &[Arg],
    ) -> Option<Vec<(String, Vec<Arg>)>> {
        let f = match self.local_scope(&m.class, name) {
            Ok(f) => f,
            Err(why) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("Eloquent ->{name}() with {} argument(s)", args.len()),
                    why.to_owned(),
                );
                return None;
            }
        };
        let shown = format!("`{}`", f.name);
        let body = self.scope_body(line, &f, args)?;
        let mut chains = Vec::new();
        for s in &body {
            match s {
                Stmt::Expr(_, chain) => chains.push(chain),
                Stmt::Return(_, chain) => {
                    chains.extend(chain);
                    break;
                }
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "local scope that does more than chain on its query",
                        shown,
                    );
                    return None;
                }
            }
        }
        let mut out = Vec::new();
        for chain in chains {
            let mut own = false;
            php::visit_expr(chain, &mut |e| own |= php::is_this(e));
            let mut links = Vec::new();
            let mut c = chain;
            while let Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } = c
            {
                links.push((method.clone(), args.clone()));
                c = object;
            }
            if own || !matches!(c, Expr::Var(v) if *v == f.params[0].name) {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "local scope that doesn't chain on its query",
                    shown,
                );
                return None;
            }
            out.extend(links.into_iter().rev());
        }
        let first = out
            .iter()
            .find(|(method, _)| !NO_CONDITION.contains(&method.as_str()));
        if first.is_some_and(|(method, _)| method.starts_with("orWhere")) {
            // Laravel joins the group with its first condition's `or`.
            self.gap(
                line,
                GapClass::NotYet,
                "local scope that starts with an `or`",
                shown,
            );
            return None;
        }
        Some(grouped(f.line, out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(chain: &str) -> (FunctionLike, Vec<(String, Vec<Arg>)>) {
        let code = format!("<?php\nfunction s($query) {{ {chain}; }}\n");
        let f = php::parse(code.as_bytes()).functions[0].clone();
        let Stmt::Expr(_, mut e) = f.body[0].clone() else {
            panic!("{chain}");
        };
        let mut links = Vec::new();
        while let Expr::MethodCall {
            object,
            method,
            args,
            ..
        } = e
        {
            links.push((method, args));
            e = *object;
        }
        links.reverse();
        (f, links)
    }

    #[test]
    fn a_scope_with_an_or_keeps_its_conditions_in_a_group() {
        let (f, links) = scope("$query->where('a', 1)->whereNull('b')->latest()");
        assert_eq!(grouped(f.line, links.clone()), links);

        let (f, links) = scope("$query->where('a', $q)->latest()->orWhereNull('b')");
        let out = grouped(f.line, links);
        let names: Vec<&str> = out.iter().map(|(m, _)| m.as_str()).collect();
        assert_eq!(names, ["where", "latest"]);
        let Expr::Closure(group) = &out[0].1[0].value else {
            panic!("{out:?}");
        };
        assert_eq!(group.params.len(), 1);
        let mut read = Vec::new();
        php::visit_stmt(&group.body[0], &mut |e| match e {
            Expr::Var(v) => read.push(v.clone()),
            Expr::MethodCall { method, .. } => read.push(method.clone()),
            _ => {}
        });
        assert_eq!(read, ["orWhereNull", "where", GROUP, "q"]);
    }
}
