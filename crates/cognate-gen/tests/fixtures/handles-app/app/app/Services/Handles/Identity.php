<?php

declare(strict_types=1);

namespace App\Services\Handles;

/** Two objects compared. */
final class Identity
{
    /** `$d = $c; $d === $c`. */
    public function samename(string $code): bool
    {
        $c = new Counter;
        $d = $c;
        return $d === $c;
    }

    /** `$h->inner === $c`. */
    public function samekept(string $code): bool
    {
        $c = new Counter;
        $h = new Crate($c);
        return $h->inner === $c;
    }

    /** A readonly object: `$q = $p; $q === $p`. */
    public function samepoint(string $code): bool
    {
        $p = new Point(1);
        $q = $p;
        return $q === $p;
    }

    /** Two equal readonly objects: `===`. */
    public function twopoints(string $code): bool
    {
        $p = new Point(1);
        $q = new Point(1);
        return $p === $q;
    }

    /** Two equal readonly objects: `==`. */
    public function equalpoints(string $code): bool
    {
        $p = new Point(1);
        $q = new Point(1);
        return $p == $q;
    }

    /** `in_array($q, [$p], true)` with an equal other object. */
    public function inarray(string $code): bool
    {
        $p = new Point(1);
        $q = new Point(1);
        return in_array($q, [$p], true);
    }

    /** `==` of two objects that differ in a private property. */
    public function privequal(string $code): bool
    {
        $p = new Secret(1);
        $q = new Secret(2);
        return $p == $q;
    }

    /** `==` of two objects whose properties are loosely equal. */
    public function looseequal(string $code): bool
    {
        $p = new Loose('1');
        $q = new Loose(1);
        return $p == $q;
    }

    /** In_array() without strict, objects that differ in a private property. */
    public function looseinarray(string $code): bool
    {
        return in_array(new Secret(2), [new Secret(1)]);
    }

    /** `!==` of two equal objects. */
    public function notsame(string $code): bool
    {
        $p = new Point(1);
        $q = new Point(1);
        return $p !== $q;
    }

    /** `match` with an object subject and arm. */
    public function matchobj(string $code): int
    {
        $p = new Point(1);
        $q = new Point(1);
        return match ($p) { $q => 1, default => 2 };
    }

    /** Strict array_search() with an equal other object. */
    public function arraysearch(string $code): bool
    {
        $p = new Point(1);
        $q = new Point(1);
        return array_search($q, [$p], true) === false;
    }

    /** Strict array_keys() with an equal other object. */
    public function arraykeys(string $code): int
    {
        $p = new Point(1);
        $q = new Point(1);
        return count(array_keys([$p], $q, true));
    }

    /** Spl_object_id() of two equal objects. */
    public function splid(string $code): bool
    {
        $p = new Point(1);
        $q = new Point(1);
        return spl_object_id($p) === spl_object_id($q);
    }

    /** Spl_object_hash() of two equal objects. */
    public function splhash(string $code): bool
    {
        $p = new Point(1);
        $q = new Point(1);
        return spl_object_hash($p) === spl_object_hash($q);
    }

    /** `<=>` of two objects that differ in a private property. */
    public function spaceship(string $code): int
    {
        $p = new Secret(1);
        $q = new Secret(2);
        return $p <=> $q;
    }

    /** `===` of two array elements, equal objects. */
    public function untypedsame(string $code): bool
    {
        $list = [new Point(1), new Point(1)];
        return $list[0] === $list[1];
    }

    /** `===` of two arrays of equal objects. */
    public function untypedarrays(string $code): bool
    {
        $a = [new Point(1)];
        $b = [new Point(1)];
        return $a === $b;
    }

    /** `=== null` of a nullable object. */
    public function nullsame(string $code): bool
    {
        $k = new OptKeeper;
        return $k->maybe() === null;
    }

    /** A collection's containsStrict() with an equal other object. */
    public function containsstrict(string $code): bool
    {
        $p = new Point(1);
        $q = new Point(1);
        return collect([$p])->containsStrict($q);
    }

    /** A collection's strict search() with an equal other object. */
    public function searchstrict(string $code): bool
    {
        $p = new Point(1);
        $q = new Point(1);
        return collect([$p])->search($q, true) === false;
    }

    /** A collection's uniqueStrict() of two equal objects. */
    public function uniquestrict(string $code): int
    {
        $p = new Point(1);
        $q = new Point(1);
        return collect([$p, $q])->uniqueStrict()->count();
    }

    /** A collection's whereStrict() with an equal other object. */
    public function wherestrict(string $code): int
    {
        $p = new Point(1);
        $q = new Point(1);
        return collect([['p' => $p]])->whereStrict('p', $q)->count();
    }

    /** A collection's contains() of an object that differs in a private property. */
    public function collcontains(string $code): bool
    {
        return collect([new Secret(1)])->contains(new Secret(2));
    }
}
