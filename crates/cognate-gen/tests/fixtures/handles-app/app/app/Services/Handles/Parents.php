<?php

declare(strict_types=1);

namespace App\Services\Handles;

/** An object of a class the app extends, or of an interface. */
final class Parents
{
    private function readTally(Tally $t): int
    {
        return 7;
    }

    private function named(Shape $s): string
    {
        return $s->name();
    }

    private function maybeNamed(?Shape $s): string
    {
        return $s?->name() ?? 'none';
    }

    private function shape(): Shape
    {
        $list = [new Square];
        return $list[0];
    }

    private function square(): Shape
    {
        return new Square;
    }

    private function heard(Sound $s): string
    {
        return $s->heard();
    }

    public function fromList(): string
    {
        $list = [new Square];
        return $this->named($list[0]);
    }

    public function lose(): string
    {
        throw new Deeper('gone');
    }

    private function total(\Countable $c): int
    {
        return count($c);
    }

    /** An untyped value into a parameter of its parent class. */
    public function subparam(string $code): string
    {
        $list = [new Square];
        return $this->named($list[0]);
    }

    /** `new Square` into a parameter of its parent class. */
    public function subdirect(string $code): string
    {
        return $this->named(new Square);
    }

    /** An untyped value into a `?Shape` parameter. */
    public function subnull(string $code): string
    {
        $list = [new Square];
        return $this->maybeNamed($list[0]);
    }

    /** An untyped value returned as its parent class. */
    public function subreturn(string $code): string
    {
        return $this->shape()->name();
    }

    /** `new Square` returned as its parent class. */
    public function subdirectret(string $code): string
    {
        return $this->square()->name();
    }

    /** An untyped value into a property of its parent class. */
    public function subprop(string $code): string
    {
        $f = new Frame;
        $f->fill([new Square]);
        return $f->name();
    }

    /** An untyped value into a closure's parameter of its parent class. */
    public function subclosure(string $code): string
    {
        return implode(',', array_map(fn (Shape $s): string => $s->name(), [new Square]));
    }

    /** `instanceof` the parent class. */
    public function subinst(string $code): bool
    {
        $list = [new Square];
        $s = $list[0];
        return $s instanceof Shape;
    }

    /** The parameter case inside `try {} catch (\TypeError)`. */
    public function subcaught(string $code): string
    {
        $list = [new Square];
        try { return $this->named($list[0]);
        } catch (\TypeError $e) { return 'caught';
        }
    }

    /** An untyped value into an interface parameter. */
    public function subiface(string $code): int
    {
        $list = [new Meter];
        return $this->readTally($list[0]);
    }

    /** `instanceof` the parent class, the object typed. */
    public function subinsttyped(string $code): bool
    {
        $s = new Square;
        return $s instanceof Shape;
    }

    /** An array element `instanceof` an interface of its class. */
    public function instiface(string $code): bool
    {
        $list = [new Meter];
        return $list[0] instanceof Tally;
    }

    /** `instanceof` an interface the class implements through another. */
    public function instdeep(string $code): bool
    {
        $list = [new Horn];
        return $list[0] instanceof Sound;
    }

    /** The same with a typed object. */
    public function instdeeptyped(string $code): bool
    {
        $h = new Horn;
        return $h instanceof Sound;
    }

    /** An array element into a parameter of that interface. */
    public function ifacedeep(string $code): string
    {
        $list = [new Horn];
        return $this->heard($list[0]);
    }

    /** An enum case from an array into an interface parameter. */
    public function ifaceenum(string $code): string
    {
        $list = [Siren::Loud];
        return $this->heard($list[0]);
    }

    /** `instanceof` an interface of PHP's. */
    public function instframework(string $code): bool
    {
        $list = [new Pile];
        return $list[0] instanceof \Countable;
    }

    /** Is_a() of an array element and its parent class. */
    public function isa(string $code): bool
    {
        $list = [new Square];
        return is_a($list[0], Shape::class);
    }

    /** Is_subclass_of() of an array element and its parent class. */
    public function issub(string $code): bool
    {
        $list = [new Square];
        return is_subclass_of($list[0], Shape::class);
    }

    /** A typed object `instanceof` an interface of its class. */
    public function insttypediface(string $code): bool
    {
        $m = new Meter;
        return $m instanceof Tally;
    }

    /** A typed object `instanceof` an interface its class doesn't have. */
    public function insttypedother(string $code): bool
    {
        $s = new Square;
        return $s instanceof Tally;
    }

    /** An array element into a parameter of an interface of PHP's. */
    public function phpinterface(string $code): int
    {
        $list = [new Pile];
        return $this->total($list[0]);
    }

    /** A typed object tested against an unrelated concrete class. */
    public function insttypedclass(string $code): bool
    {
        $s = new Square;
        return $s instanceof Meter;
    }
}
