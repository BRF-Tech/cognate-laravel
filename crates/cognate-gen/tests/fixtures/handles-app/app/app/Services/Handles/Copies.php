<?php

declare(strict_types=1);

namespace App\Services\Handles;

/** An object under a second name, one of them changed. */
final class Copies
{
    public function hit(Counter $c): int
    {
        return $c->bump();
    }

    public function hitTray(Tray $t): int
    {
        return $t->bump();
    }

    public static function hitStatic(Counter $c): int
    {
        return $c->bump();
    }

    private function read(Counter $c): int
    {
        return $c->count();
    }

    private function same(Counter $c): Counter
    {
        return $c;
    }

    private function newOne(): Counter
    {
        return new Counter;
    }

    private function madeOne(): Counter
    {
        $c = new Counter;
        $c->bump();
        return $c;
    }

    /** Kept by a promoted constructor parameter, then the original changes. */
    public function stored(string $code): int
    {
        $c = new Counter;
        $h = new Crate($c);
        $c->bump();
        return $h->inner->count();
    }

    /** Kept by a constructor's assignment, then the original changes. */
    public function bodykept(string $code): int
    {
        $c = new Counter;
        $k = new BodyKeeper($c);
        $c->bump();
        return $k->count();
    }

    /** Kept by a setter, then the original changes. */
    public function setter(string $code): int
    {
        $c = new Counter;
        $k = new Keeper(new Counter);
        $k->set($c);
        $c->bump();
        return $k->count();
    }

    /** Kept in a nullable property, then the original changes. */
    public function optkept(string $code): int
    {
        $c = new Counter;
        $k = new OptKeeper;
        $k->put($c);
        $c->bump();
        return $k->seen();
    }

    /** The holder changes it, the original is read. */
    public function holderhit(string $code): int
    {
        $c = new Counter;
        $k = new Keeper($c);
        $k->hit();
        return $c->count();
    }

    /** Two holders of one object, one changes it. */
    public function twoholders(string $code): int
    {
        $c = new Counter;
        $a = new Keeper($c);
        $b = new Keeper($c);
        $a->hit();
        return $b->count();
    }

    /** Kept by a class that never changes it, then the original changes. */
    public function viewer(string $code): int
    {
        $c = new Counter;
        $v = new Viewer($c);
        $c->bump();
        return $v->seen();
    }

    /** Kept in an interface property, then the original changes. */
    public function ifacekept(string $code): int
    {
        $m = new Meter;
        $b = new TallyBox($m);
        $m->bump();
        return $b->inner->count();
    }

    /** A local from another object's property changes. */
    public function counted(string $code): int
    {
        $h = new Crate(new Counter);
        $c = $h->inner;
        $c->bump();
        return $h->inner->count();
    }

    /** `$d = $c`, then $d changes. */
    public function alias(string $code): int
    {
        $c = new Counter;
        $d = $c;
        $d->bump();
        return $c->count();
    }

    /** A local from $this's property changes. */
    public function vialocal(string $code): int
    {
        $k = new Keeper(new Counter);
        return $k->viaLocal();
    }

    /** `$d = $x ? $c : new`, then $d changes. */
    public function ternary(string $code): int
    {
        $c = new Counter;
        $d = $code !== '' ? $c : new Counter;
        $d->bump();
        return $c->count();
    }

    /** `$d = match ..`, then $d changes. */
    public function matched(string $code): int
    {
        $c = new Counter;
        $d = match ($code) { '' => new Counter, default => $c };
        $d->bump();
        return $c->count();
    }

    /** `$d = $c ?: new`, then $d changes. */
    public function elvis(string $code): int
    {
        $c = new Counter;
        $d = $c ?: new Counter;
        $d->bump();
        return $c->count();
    }

    /** `$d = $k->maybe() ?? new`, then $d changes. */
    public function coalesced(string $code): int
    {
        $c = new Counter;
        $k = new OptKeeper;
        $k->put($c);
        $d = $k->maybe() ?? new Counter;
        $d->bump();
        return $c->count();
    }

    /** Returned from a getter and kept, then it changes. */
    public function returned(string $code): int
    {
        $k = new Keeper(new Counter);
        $c = $k->get();
        $c->bump();
        return $k->count();
    }

    /** A getter's result changes in the same expression. */
    public function chained(string $code): int
    {
        $k = new Keeper(new Counter);
        $k->get()->bump();
        return $k->count();
    }

    /** A getter's result given to a method that changes it. */
    public function passreturned(string $code): int
    {
        $k = new Keeper(new Counter);
        $this->hit($k->get());
        return $k->count();
    }

    /** A parameter returned as it is, then it changes. */
    public function identity(string $code): int
    {
        $c = new Counter;
        $d = $this->same($c);
        $d->bump();
        return $c->count();
    }

    /** `return $this` twice in a chain. */
    public function fluent(string $code): int
    {
        $c = new Counter;
        $c->bumped()->bumped();
        return $c->count();
    }

    /** `return $this` kept, then it changes. */
    public function fluentkept(string $code): int
    {
        $c = new Counter;
        $d = $c->bumped();
        $d->bump();
        return $c->count();
    }

    /** `return $this` read at the end of a chain (nothing else is read). */
    public function fluentread(string $code): int
    {
        return (new Counter)->bumped()->bumped()->count();
    }

    /** Passed to a method that changes it. */
    public function passed(string $code): int
    {
        $c = new Counter;
        $this->hit($c);
        return $c->count();
    }

    /** Passed to a static method that changes it. */
    public function passedstatic(string $code): int
    {
        $c = new Counter;
        self::hitStatic($c);
        return $c->count();
    }

    /** Passed to a constructor that changes it and doesn't keep it. */
    public function toucher(string $code): int
    {
        $c = new Counter;
        $t = new Toucher($c);
        return $c->count() * 10 + $t->seen;
    }

    /** Put into an array, then the original changes. */
    public function arraylate(string $code): int
    {
        $c = new Counter;
        $list = [$c];
        $c->bump();
        return $this->read($list[0]);
    }

    /** An element given to a method that changes it, the original read. */
    public function arrayhit(string $code): int
    {
        $c = new Counter;
        $list = [$c];
        $this->hit($list[0]);
        return $c->count();
    }

    /** An element given to a method that changes it, the element read. */
    public function arraytwice(string $code): int
    {
        $list = [new Counter];
        $this->hit($list[0]);
        return $this->read($list[0]);
    }

    /** `foreach` over objects that changes each. */
    public function arrayloop(string $code): int
    {
        $c = new Counter;
        foreach ([$c, $c] as $x) { $x->bump();
        } return $c->count();
    }

    /** Kept in an array property, then the original changes. */
    public function bag(string $code): int
    {
        $c = new Counter;
        $b = new Bag;
        $b->add($c);
        $c->bump();
        return $b->first()->count();
    }

    /** An array property's object changes through a getter. */
    public function baghit(string $code): int
    {
        $b = new Bag;
        $b->add(new Counter);
        $b->first()->bump();
        return $b->first()->count();
    }

    /** `[$a, $b] = [$c, $c]`, one given to a method that changes it. */
    public function listed(string $code): int
    {
        $c = new Counter;
        [$a, $b] = [$c, $c];
        $this->hit($a);
        return $this->read($b);
    }

    /** Captured by an arrow function that changes it. */
    public function closurecap(string $code): int
    {
        $c = new Counter;
        $x = array_map(fn ($v) => $c->bump(), [1, 2]);
        return $c->count();
    }

    /** Captured by a closure, then the original changes. */
    public function closurelate(string $code): int
    {
        $c = new Counter;
        $f = fn () => $c->count();
        $c->bump();
        return $f();
    }

    /** A closure's typed parameter changes. */
    public function closureparam(string $code): int
    {
        $c = new Counter;
        $x = array_map(fn (Counter $o) => $o->bump(), [$c]);
        return $c->count();
    }

    /** A static property. */
    public function staticprop(string $code): int
    {
        Pool::$one = new Counter;
        $c = Pool::$one;
        $c->bump();
        return Pool::$one->count();
    }

    /** A container singleton read twice in a service. */
    public function singleton(string $code): int
    {
        app(Tray::class)->bump();
        return app(Tray::class)->count();
    }

    /** `clone`. */
    public function cloned(string $code): int
    {
        $c = new Counter;
        $d = clone $c;
        $d->bump();
        return $c->count();
    }

    /** A readonly object under two names. */
    public function readonly(string $code): int
    {
        $p = new Point(1);
        $q = $p;
        return $p->x + $q->x;
    }

    /** An enum case under two names. */
    public function enumshare(string $code): string
    {
        $a = Tone::Low;
        $b = $a;
        return $a->value . $b->value;
    }

    /** A new object given straight to a constructor. */
    public function fresh(string $code): int
    {
        $h = new Crate(new Counter);
        return $h->inner->count();
    }

    /** Kept, and the original never used again. */
    public function moved(string $code): int
    {
        $c = new Counter;
        $c->bump();
        $h = new Crate($c);
        return $h->inner->count();
    }

    /** `$o->n = 5` from outside. */
    public function propwrite(string $code): int
    {
        $o = new Open;
        $o->n = 5;
        return $o->n;
    }

    /** `$o->n++` from outside. */
    public function propinc(string $code): int
    {
        $o = new Open;
        $o->n++;
        return $o->n;
    }

    /** `$o->list[] = 1` from outside. */
    public function propappend(string $code): int
    {
        $o = new OpenList;
        $o->list[] = 1;
        return count($o->list);
    }

    /** Captured with `use` by a closure that changes it. */
    public function closureuse(string $code): int
    {
        $c = new Counter;
        $x = array_map(function ($v) use ($c) { return $c->bump();
        }, [1, 2]);
        return $c->count();
    }

    /** A foreach value given to a method that changes it. */
    public function foreachhit(string $code): int
    {
        $c = new Counter;
        foreach ([$c] as $x) { $this->hit($x);
        } return $c->count();
    }

    /** Kept two objects deep, then the original changes. */
    public function heldtwo(string $code): int
    {
        $c = new Counter;
        $o = new Outer(new Crate($c));
        $c->bump();
        return $o->crate->inner->count();
    }

    /** Changed by a trait's method. */
    public function traitbump(string $code): int
    {
        $t = new Traited;
        $b = new TraitBox($t);
        $t->up();
        return $b->t->n();
    }

    /** Changed by a parent's method. */
    public function parentbump(string $code): int
    {
        $s = new SubCounter;
        $b = new SubBox($s);
        $s->up();
        return $b->s->n();
    }

    /** A constructor keeps one parameter in two properties. */
    public function keptboth(string $code): int
    {
        return (new Pair(new Counter))->run();
    }

    /** A constructor keeps a parameter, then changes it. */
    public function keptchanged(string $code): int
    {
        return (new Late(new Counter))->count();
    }

    /** A constructor keeps a parameter and gives it to another object that keeps it. */
    public function sharer(string $code): int
    {
        return (new Sharer(new Counter))->run();
    }

    /** A constructor gives `$this` to an object that keeps it. */
    public function registers(string $code): int
    {
        $club = new Club;
        $m = new Member($club);
        $m->call();
        return $club->headCalls();
    }

    /** The same, kept in an array. */
    public function registerslist(string $code): int
    {
        $club = new Club;
        $m = new Member($club);
        $club->add($m);
        $m->call();
        return $club->firstCalls();
    }

    /** A constructor keeps `$this` in a static property. */
    public function registersstatic(string $code): int
    {
        $g = new Guest;
        $g->call();
        return Guest::$last->calls();
    }

    /** A getter hands out a fresh object its holder keeps, the caller changes it. */
    public function getterwrite(string $code): int
    {
        $k = new Keeper(new Counter);
        $c = $k->get();
        $k->hit();
        return $c->count();
    }

    /** A constructor gets a method's new object. */
    public function freshresult(string $code): int
    {
        $h = new Crate($this->newOne());
        return $h->inner->count();
    }

    /** A method returns the object its local names. */
    public function freshlocal(string $code): int
    {
        $c = $this->madeOne();
        $c->bump();
        return $c->count();
    }
}
