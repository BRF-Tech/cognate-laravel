<?php

declare(strict_types=1);

namespace App\Services\Handles;

/** An object changed through another object's property, or given to two places at once. */
final class Nested
{
    public function hit(Counter $c): int
    {
        return $c->bump();
    }

    private function both(Counter $a, Counter $b): int
    {
        $a->bump();
        return $b->count();
    }

    private function plus(Counter $c, int $n): int
    {
        return $c->bump() + $n;
    }

    private function idle(Idle $i): int
    {
        return $i->n();
    }

    private function deepen(Crate $h): int
    {
        return $h->inner->bump();
    }

    /** `$h->inner->bump()`. */
    public function deep(string $code): int
    {
        $h = new Crate(new Counter);
        $h->inner->bump();
        return $h->inner->count();
    }

    /** `$this->hit($h->inner)`. */
    public function deeparg(string $code): int
    {
        $h = new Crate(new Counter);
        $this->hit($h->inner);
        return $h->inner->count();
    }

    /** `$o->crate->inner->bump()`. */
    public function deeper(string $code): int
    {
        $o = new Outer(new Crate(new Counter));
        $o->crate->inner->bump();
        return $o->crate->inner->count();
    }

    /** `$b->inner->bump()` of an interface property. */
    public function deepiface(string $code): int
    {
        $b = new TallyBox(new Meter);
        $b->inner->bump();
        return $b->inner->count();
    }

    /** `$h->inner->bump()` of a parameter. */
    public function deepparam(string $code): int
    {
        $h = new Crate(new Counter);
        $this->deepen($h);
        return $h->inner->count();
    }

    /** `$this->push($this->c)`: the caller isn't known to change $this. */
    public function viaarg(string $code): int
    {
        $r = new Relay;
        return $r->viaArg();
    }

    /** `(new Counter)->bump()`. */
    public function tempcall(string $code): int
    {
        return (new Counter)->bump();
    }

    /** `($x ? $a : $b)->bump()`. */
    public function ternarycall(string $code): int
    {
        $a = new Counter;
        $b = new Counter;
        ($code !== '' ? $a : $b)->bump();
        return $a->count();
    }

    /** `$this->hit($x ? $a : $b)`. */
    public function ternaryarg(string $code): int
    {
        $a = new Counter;
        $b = new Counter;
        $this->hit($code !== '' ? $a : $b);
        return $a->count();
    }

    /** `$list[0]->bump()`. */
    public function elementcall(string $code): int
    {
        $c = new Counter;
        $list = [$c];
        $list[0]->bump();
        return $c->count();
    }

    /** One object as two arguments, one of them changed. */
    public function sameargs(string $code): int
    {
        $c = new Counter;
        return $this->both($c, $c);
    }

    /** A property the constructor's body makes, changed from outside. */
    public function madeinside(string $code): int
    {
        $d = new Made;
        $d->c->bump();
        return $d->c->count();
    }

    /** The same property given to a method that changes it. */
    public function madeinsidearg(string $code): int
    {
        $d = new Made;
        $this->hit($d->c);
        return $d->c->count();
    }

    /** An object and a read of it in one call. */
    public function argorder(string $code): int
    {
        $c = new Counter;
        return $this->plus($c, $c->count());
    }

    /** An object nothing changes, its class could (array element to a parameter). */
    public function onlyread(string $code): int
    {
        $list = [new Idle];
        return $this->idle($list[0]);
    }

    /** A constructor keeps an interface's object. */
    public function printed(string $code): string
    {
        return (new Pressed(new Card))->show();
    }
}
