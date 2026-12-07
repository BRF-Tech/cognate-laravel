<?php

declare(strict_types=1);

namespace Cognate\Bridge\Callback;

use BackedEnum;
use DateTimeInterface;
use Illuminate\Contracts\Container\Container;
use Illuminate\Contracts\Events\Dispatcher;
use Illuminate\Database\Eloquent\Model;
use ReflectionObject;
use ReflectionProperty;

/**
 * Package events the Rust app wants to hear about, from `cognate-bridge.callback.events`:
 *
 *     'events' => [
 *         Spatie\MediaLibrary\Conversions\Events\ConversionHasBeenCompletedEvent::class => [
 *             'name' => 'media.converted',
 *             'payload' => Cognate\Bridge\Callback\Payloads\MediaConversion::class,
 *         ],
 *         App\Events\InvoicePaid::class => 'invoice.paid',   // the default payload
 *     ],
 *
 * The listener always queues the callback (RustCallback::queue): a package event fires wherever
 * the package runs, including inside a request the Rust app forwarded or a bridge call it waits
 * for, and a synchronous callback there would be re-entry. Queued, the request answers as usual
 * and the callback follows from a worker.
 *
 * The default payload is the event's public properties as plain data: models as
 * `{"type": morph alias, "id": key}`, backed enums as their value, dates as RFC 3339, scalars,
 * and arrays of those; anything else is left out. A payload class (EventPayload) chooses its own.
 */
final class EventCallbacks
{
    public static function register(Container $app, Dispatcher $events, array $definitions): void
    {
        foreach ($definitions as $event => $definition) {
            if (! is_string($event)) {
                continue;
            }
            $name = is_array($definition) ? ($definition['name'] ?? null) : $definition;
            $payload = is_array($definition) ? ($definition['payload'] ?? null) : null;
            if (! is_string($name) || ! CallbackClient::validName($name)) {
                throw new \InvalidArgumentException("cognate-bridge.callback.events: `{$event}` needs a callback name.");
            }
            $events->listen($event, static function (object $fired) use ($app, $name, $payload): void {
                $data = is_string($payload)
                    ? $app->make($payload)->payload($fired)
                    : self::defaultPayload($fired);
                RustCallback::queue($name, $data);
            });
        }
    }

    /**
     * @return array<string, mixed>
     */
    public static function defaultPayload(object $event): array
    {
        $data = [];
        foreach ((new ReflectionObject($event))->getProperties(ReflectionProperty::IS_PUBLIC) as $property) {
            if ($property->isStatic() || ! $property->isInitialized($event)) {
                continue;
            }
            $value = self::plain($property->getValue($event));
            if ($value !== self::SKIP) {
                $data[$property->getName()] = $value;
            }
        }

        return $data;
    }

    private const SKIP = "\0skip";

    private static function plain(mixed $value, int $depth = 0): mixed
    {
        return match (true) {
            $value === null, is_scalar($value) => $value,
            $value instanceof Model => $value->getKey() === null ? self::SKIP : ['type' => $value->getMorphClass(), 'id' => $value->getKey()],
            $value instanceof BackedEnum => $value->value,
            $value instanceof DateTimeInterface => $value->format(DateTimeInterface::RFC3339_EXTENDED),
            is_array($value) && $depth < 4 => self::plainArray($value, $depth),
            default => self::SKIP,
        };
    }

    /**
     * @param  array<array-key, mixed>  $value
     */
    private static function plainArray(array $value, int $depth): array
    {
        $plain = [];
        foreach ($value as $key => $item) {
            $item = self::plain($item, $depth + 1);
            if ($item !== self::SKIP) {
                $plain[$key] = $item;
            }
        }

        return $plain;
    }
}
