<?php

declare(strict_types=1);

namespace Cognate\Diff;

use DateTimeImmutable;
use Throwable;

/**
 * The input of a smoke request to a route that validates (smoke.php): one deterministic value
 * per field that satisfies the rules Laravel's validator applied to the route. smoke.php sends a
 * request without input first; when the validator rejects it, the rules come from that
 * validator (a form request's `rules()` and an inline `$request->validate([...])` alike), and
 * the request is sent again with the input built here.
 *
 * Needs no Laravel: smoke.php turns rule objects into `[Name, params]` pairs (`in`, `exists`,
 * `unique` and `Enum` objects included) and looks values up in the database through a callback.
 * The same rules give the same input: no clock (except for a date rule relative to `now`, see
 * `date()`), no randomness.
 */
final class SmokeInput
{
    /** Rules that make a field necessary whatever the other fields hold. */
    private const NEEDED = ['Required', 'Present', 'Filled', 'Accepted', 'Declined', 'RequiredArrayKeys'];

    /** Rules that keep a field out of the input. */
    private const LEFT_OUT = ['Prohibited', 'Missing', 'Exclude'];

    private const NUMERIC = ['Integer', 'Numeric', 'Decimal', 'Digits', 'DigitsBetween', 'MinDigits', 'MaxDigits', 'MultipleOf'];

    private const DATES = ['Date', 'DateFormat', 'After', 'AfterOrEqual', 'Before', 'BeforeOrEqual', 'DateEquals'];

    private const FILES = ['File', 'Image', 'Mimes', 'Mimetypes', 'Extensions', 'Dimensions'];

    /** A fixed day for date rules, so the same rules give the same input. */
    public const DAY = '2000-01-03 00:00:00';

    /**
     * `required|max:40` or `in:"a","b"` as Laravel's ValidationRuleParser reads it: the rule's
     * name in StudlyCase and its parameters (`regex` keeps its one parameter whole).
     *
     * @return array{0: string, 1: list<string>}
     */
    public static function parse(string $rule): array
    {
        $parameters = [];
        if (str_contains($rule, ':')) {
            [$rule, $parameter] = explode(':', $rule, 2);
            $parameters = in_array(strtolower(trim($rule)), ['regex', 'not_regex', 'notregex'], true)
                ? [$parameter]
                : array_map(static fn (?string $p): string => (string) $p, str_getcsv($parameter, ',', '"', '\\'));
        }

        return [self::studly(trim($rule)), $parameters];
    }

    public static function studly(string $name): string
    {
        return str_replace(' ', '', ucwords(str_replace(['-', '_'], ' ', $name)));
    }

    /**
     * Builds the input.
     *
     * @param array<string, list<array{0: string, 1: list<string>}>> $rules field (Laravel's
     *        dotted name, `*` for every element of a list) => parsed rules. A rule smoke.php
     *        couldn't read is `['Custom', [class]]`.
     * @param callable(string, string, string, ?string): mixed $lookup `('exists', table, column,
     *        null)` gives the column's first value in the table (null when it has no row),
     *        `('taken', table, column, value)` whether a row holds the value
     * @param bool $json the request's body is JSON (booleans and numbers keep their type);
     *        otherwise a form or a query string (everything is text)
     * @return array{0: array<string, mixed>|null, 1: list<string>, 2: list<string>} the input
     *         (null when a field the rules need has no value), the reasons why not, and notes
     *         about fields left out or guessed
     */
    public static function build(array $rules, callable $lookup, bool $json): array
    {
        $input = [];
        $problems = [];
        $notes = [];
        $built = [];
        $fields = array_keys($rules);
        foreach ($rules as $field => $list) {
            $field = (string) $field;
            $names = array_map(static fn (array $r): string => $r[0], $list);
            if (array_intersect($names, self::LEFT_OUT) !== []) {
                continue;
            }
            $needed = array_intersect($names, self::NEEDED) !== [];
            $parent = false;
            foreach ($fields as $other) {
                if (str_starts_with((string) $other, $field.'.')) {
                    $parent = true;

                    break;
                }
            }
            if ($parent) {
                // Its elements' rules fill it; an `array:a,b` parent keeps only those keys.
                continue;
            }
            try {
                [$ok, $value, $why] = self::value($field, $list, $lookup, $json);
            } catch (Throwable $e) {
                [$ok, $value, $why] = [false, null, $e::class.': '.$e->getMessage()];
            }
            if (! $ok) {
                if ($needed) {
                    $problems[] = $field.': '.$why;
                } else {
                    $notes[] = $field.' left out: '.$why;
                }

                continue;
            }
            foreach ($list as [$name, $params]) {
                if ($name === 'Custom') {
                    $notes[] = $field.': the rule '.($params[0] ?? '?').' isn\'t read, the value is a guess';
                }
            }
            $built[$field] = $value;
            self::set($input, $field, $value);
            foreach ($list as [$name, $params]) {
                if ($name === 'Confirmed') {
                    $other = ($params[0] ?? '') !== '' ? $params[0] : $field.'_confirmation';
                    $built[$other] = $value;
                    self::set($input, $other, $value);
                }
            }
        }
        // `same:other` copies a field's value, `different:other` changes it.
        foreach ($rules as $field => $list) {
            foreach ($list as [$name, $params]) {
                $other = $params[0] ?? null;
                if ($name === 'Same' && is_string($other) && array_key_exists($other, $built) && array_key_exists((string) $field, $built)) {
                    self::set($input, (string) $field, $built[$other]);
                }
                if ($name === 'Different' && is_string($other) && array_key_exists($other, $built) && array_key_exists((string) $field, $built) && $built[$other] === $built[(string) $field] && is_string($built[(string) $field])) {
                    self::set($input, (string) $field, $built[(string) $field].'-other');
                }
            }
        }

        return [$problems === [] ? $input : null, $problems, $notes];
    }

    /**
     * One field's value.
     *
     * @param list<array{0: string, 1: list<string>}> $list
     * @return array{0: bool, 1: mixed, 2: string}
     */
    private static function value(string $field, array $list, callable $lookup, bool $json): array
    {
        $rules = [];
        foreach ($list as [$name, $params]) {
            $rules[$name] ??= $params;
        }
        $has = static fn (string ...$names): bool => array_intersect($names, array_keys($rules)) !== [];
        $numeric = $has(...self::NUMERIC);
        foreach (self::FILES as $name) {
            if (isset($rules[$name])) {
                return [false, null, 'the `'.strtolower($name).'` rule needs an uploaded file'];
            }
        }
        if ($has('CurrentPassword')) {
            return [false, null, 'the `current_password` rule needs the user\'s password'];
        }
        if ($has('ActiveUrl')) {
            return [false, null, 'the `active_url` rule needs a DNS lookup'];
        }
        if ($has('Email') && array_intersect(array_map('strtolower', $rules['Email']), ['dns']) !== []) {
            return [false, null, 'the `email:dns` rule needs a DNS lookup'];
        }

        if ($has('Enum')) {
            if (($rules['Enum'] ?? []) === []) {
                return [false, null, 'the enum allows no case'];
            }
            $value = $rules['Enum'][0];

            // An int-backed enum (smoke.php adds `EnumInt`): a JSON body sends the number.
            return [true, $json && $has('EnumInt') ? (int) $value : $value, ''];
        }
        if ($has('In')) {
            $choices = array_values(array_filter($rules['In'], static fn (string $c): bool => ! in_array($c, $rules['NotIn'] ?? [], true)));
            if ($choices === []) {
                return [false, null, 'the `in` rule allows no value'];
            }

            return [true, self::typed($choices[0], $numeric, $json), ''];
        }
        if ($has('Exists')) {
            $table = $rules['Exists'][0] ?? '';
            $column = ($rules['Exists'][1] ?? '') !== '' && strtoupper($rules['Exists'][1]) !== 'NULL' ? $rules['Exists'][1] : self::column($field);
            $value = $lookup('exists', $table, $column, null);
            if ($value === null) {
                return [false, null, 'no row in '.$table.' for the `exists` rule'];
            }
            if (is_bool($value)) {
                $value = $value ? 1 : 0;
            }

            return [true, $json ? $value : (string) $value, ''];
        }
        if ($has('Boolean', 'Accepted', 'AcceptedIf')) {
            return [true, $json ? true : '1', ''];
        }
        if ($has('Declined', 'DeclinedIf')) {
            return [true, $json ? false : '0', ''];
        }
        if ($has('Array', 'List')) {
            $keys = array_values(array_filter($rules['Array'] ?? [], static fn (string $k): bool => $k !== ''));
            if ($keys !== []) {
                $value = [];
                foreach ($keys as $key) {
                    $value[$key] = 'smoke';
                }

                return [true, $value, ''];
            }
            $count = max(1, (int) ($rules['Min'][0] ?? $rules['Size'][0] ?? $rules['Between'][0] ?? 1));

            return [true, array_fill(0, $count, 'smoke'), ''];
        }
        if ($numeric) {
            return self::number($rules, $json, $field, $lookup);
        }
        if ($has(...self::DATES)) {
            return self::date($rules);
        }

        $special = match (true) {
            $has('Email') => 'smoke@example.com',
            $has('Url') => 'https://example.com/smoke',
            $has('Uuid') => '00000000-0000-4000-8000-000000000000',
            $has('Ulid') => '01ARZ3NDEKTSV4RRFFQ69G5FAV',
            $has('Ipv6') => '2001:db8::1',
            $has('Ip', 'Ipv4') => '192.0.2.1',
            $has('MacAddress') => '00:00:5e:00:53:01',
            $has('Json') => '{}',
            $has('Timezone') => 'UTC',
            $has('HexColor') => '#000000',
            $has('Password') => 'Smoke-Passw0rd!',
            default => null,
        };
        $text = $special ?? 'smoke';
        if ($special === null) {
            if ($has('Uppercase')) {
                $text = strtoupper($text);
            }
            $prefix = (string) ($rules['StartsWith'][0] ?? '');
            $suffix = (string) ($rules['EndsWith'][0] ?? '');
            $text = $prefix.$text.$suffix;
            $min = isset($rules['Size']) ? (int) $rules['Size'][0] : (isset($rules['Min']) ? (int) $rules['Min'][0] : (isset($rules['Between']) ? (int) $rules['Between'][0] : null));
            $max = isset($rules['Size']) ? (int) $rules['Size'][0] : (isset($rules['Max']) ? (int) $rules['Max'][0] : (isset($rules['Between']) ? (int) ($rules['Between'][1] ?? 0) : null));
            if ($min !== null && mb_strlen($text) < $min) {
                $text = $prefix.str_pad('smoke', $min - mb_strlen($prefix) - mb_strlen($suffix), 'x').$suffix;
            }
            if ($max !== null && $max >= 1 && mb_strlen($text) > $max) {
                $text = mb_substr($text, 0, $max);
            }
        }
        if (isset($rules['NotIn']) && in_array($text, $rules['NotIn'], true)) {
            $text .= 'x';
        }
        foreach (['Regex' => true, 'NotRegex' => false] as $name => $must) {
            if (isset($rules[$name]) && (@preg_match((string) $rules[$name][0], $text) === 1) !== $must) {
                return [false, null, 'no value of its own for the `'.($must ? 'regex' : 'not_regex').'` rule '.$rules[$name][0]];
            }
        }
        if ($has('Unique')) {
            $table = $rules['Unique'][0] ?? '';
            $column = ($rules['Unique'][1] ?? '') !== '' && strtoupper($rules['Unique'][1]) !== 'NULL' ? $rules['Unique'][1] : self::column($field);
            $candidate = $text;
            for ($n = 2; $lookup('taken', $table, $column, $candidate) === true; $n++) {
                if ($n > 20) {
                    return [false, null, 'every value tried is taken in '.$table.'.'.$column];
                }
                $candidate = $special === 'smoke@example.com' ? 'smoke'.$n.'@example.com' : $text.'-'.$n;
            }
            $text = $candidate;
        }

        return [true, $text, ''];
    }

    /**
     * @param array<string, list<string>> $rules
     * @return array{0: bool, 1: mixed, 2: string}
     */
    private static function number(array $rules, bool $json, string $field, callable $lookup): array
    {
        $min = null;
        $max = null;
        $bound = static function (?string $p): ?float {
            return $p !== null && is_numeric($p) ? (float) $p : null;
        };
        foreach (['Min', 'Gte'] as $n) {
            if (($v = $bound($rules[$n][0] ?? null)) !== null) {
                $min = max($min ?? $v, $v);
            }
        }
        if (($v = $bound($rules['Gt'][0] ?? null)) !== null) {
            $min = max($min ?? $v + 1, $v + 1);
        }
        foreach (['Max', 'Lte'] as $n) {
            if (($v = $bound($rules[$n][0] ?? null)) !== null) {
                $max = min($max ?? $v, $v);
            }
        }
        if (($v = $bound($rules['Lt'][0] ?? null)) !== null) {
            $max = min($max ?? $v - 1, $v - 1);
        }
        if (isset($rules['Between'])) {
            $min = $bound($rules['Between'][0] ?? null) ?? $min;
            $max = $bound($rules['Between'][1] ?? null) ?? $max;
        }
        if (isset($rules['Size'])) {
            $min = $max = $bound($rules['Size'][0] ?? null);
        }
        $value = 1.0;
        foreach (['Digits', 'DigitsBetween', 'MinDigits'] as $n) {
            if (isset($rules[$n][0]) && (int) $rules[$n][0] >= 1) {
                $value = (float) (10 ** ((int) $rules[$n][0] - 1));
            }
        }
        if ($min !== null && $value < $min) {
            $value = ceil($min);
        }
        if ($max !== null && $value > $max) {
            $value = floor($max);
        }
        if (isset($rules['MultipleOf'][0]) && is_numeric($rules['MultipleOf'][0]) && (float) $rules['MultipleOf'][0] > 0) {
            $m = (float) $rules['MultipleOf'][0];
            $value = $m * ceil($value / $m);
        }
        if ($min !== null && $max !== null && $min > $max) {
            return [false, null, 'no number between '.$min.' and '.$max];
        }
        if (isset($rules['Unique'])) {
            $table = $rules['Unique'][0] ?? '';
            $column = ($rules['Unique'][1] ?? '') !== '' ? $rules['Unique'][1] : self::column($field);
            for ($n = 0; $lookup('taken', $table, $column, (string) (int) $value) === true; $n++) {
                if ($n > 20 || ($max !== null && $value + 1 > $max)) {
                    return [false, null, 'every number tried is taken in '.$table.'.'.$column];
                }
                $value++;
            }
        }
        if (isset($rules['Decimal'])) {
            $places = (int) ($rules['Decimal'][0] ?? 0);
            $text = number_format($value, $places, '.', '');

            return [true, $text, ''];
        }

        return [true, $json ? (int) $value : (string) (int) $value, ''];
    }

    /**
     * A date: the fixed day `DAY`, moved past an `after`/`before` bound. A bound that is a date
     * moves it from that date; one relative to now (`after:today`) reads the clock, which the
     * replay freezes at the recorded time, so the replayed request still passes.
     *
     * @param array<string, list<string>> $rules
     * @return array{0: bool, 1: mixed, 2: string}
     */
    private static function date(array $rules): array
    {
        $day = new DateTimeImmutable(self::DAY);
        foreach (['After' => '+1 day', 'AfterOrEqual' => '+0 day', 'Before' => '-1 day', 'BeforeOrEqual' => '-0 day', 'DateEquals' => '+0 day'] as $name => $step) {
            if (! isset($rules[$name][0])) {
                continue;
            }
            try {
                $from = (new DateTimeImmutable($rules[$name][0]))->setTime(0, 0);
            } catch (Throwable) {
                // Another field's name: that field's own rules decide; keep the fixed day.
                continue;
            }
            if ($name === 'After' && $day > $from || $name === 'AfterOrEqual' && $day >= $from || $name === 'Before' && $day < $from || $name === 'BeforeOrEqual' && $day <= $from) {
                continue;
            }
            $day = $from->modify($step);
        }
        $format = $rules['DateFormat'][0] ?? 'Y-m-d';

        return [true, $day->format($format), ''];
    }

    private static function typed(string $value, bool $numeric, bool $json): mixed
    {
        if ($json && $numeric && is_numeric($value)) {
            return str_contains($value, '.') ? (float) $value : (int) $value;
        }

        return $value;
    }

    /** The column an `exists`/`unique` rule without one checks: the field's last name. */
    private static function column(string $field): string
    {
        $parts = array_values(array_filter(explode('.', $field), static fn (string $p): bool => $p !== '*'));

        return (string) end($parts);
    }

    /**
     * Sets a dotted field, `*` taking the first element of a list.
     *
     * @param array<string, mixed> $input
     */
    private static function set(array &$input, string $field, mixed $value): void
    {
        $at = &$input;
        $parts = explode('.', $field);
        foreach ($parts as $i => $part) {
            $key = $part === '*' ? 0 : $part;
            if ($i === count($parts) - 1) {
                $at[$key] = $value;

                return;
            }
            if (! isset($at[$key]) || ! is_array($at[$key])) {
                $at[$key] = [];
            }
            $at = &$at[$key];
        }
    }
}
