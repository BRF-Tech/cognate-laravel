<?php

declare(strict_types=1);

namespace Cognate\Bridge;

use BackedEnum;
use DateTimeImmutable;
use DateTimeInterface;
use Illuminate\Database\Eloquent\Model;
use Illuminate\Http\UploadedFile;
use Cognate\Bridge\Schema\MethodDefinition;
use Cognate\Bridge\Schema\TypeNode;
use ReflectionClass;
use stdClass;
use Throwable;

/**
 * Converts between JSON values and the PHP values an exposed method takes and returns, driven
 * by the method's TypeNodes. Arguments are checked strictly (no type juggling: `"1"` is not an
 * int); a mismatch is a 422 with the path of the offending value. Model references load the
 * model the signature names, and only after checking that the reference's `type` is that
 * model's morph alias: the class always comes from the signature, never from the request.
 */
final class Values
{
    private const RFC3339 = '/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,6})?(Z|[+-]\d{2}:\d{2})$/';

    /**
     * @param  array<array-key, mixed>  $args
     * @param  array<string, UploadedFile>  $uploads  the files sent with the call, by part name
     * @return array<string, mixed> named arguments for the method
     */
    public static function arguments(MethodDefinition $method, array $args, array $uploads = []): array
    {
        if ($args !== [] && array_is_list($args)) {
            throw BridgeException::invalidArguments('`args` must be an object of named arguments.');
        }
        foreach (array_keys($args) as $name) {
            if (! isset($method->parameters[(string) $name])) {
                throw BridgeException::invalidArguments("args: unknown argument `{$name}`.");
            }
        }

        $named = [];
        foreach ($method->parameters as $name => $node) {
            if (! array_key_exists($name, $args)) {
                if (in_array($name, $method->optional, true)) {
                    continue;
                }
                throw BridgeException::invalidArguments("args.{$name}: missing required argument.");
            }
            $named[$name] = $node->kind === 'upload'
                ? self::upload($node, $args[$name], "args.{$name}", $uploads)
                : self::decode($node, $args[$name], "args.{$name}");
        }

        return $named;
    }

    public static function decode(TypeNode $node, mixed $value, string $path): mixed
    {
        if ($value === null) {
            if ($node->nullable) {
                return null;
            }
            throw BridgeException::invalidArguments("{$path}: expected ".self::expected($node).', got null.');
        }

        switch ($node->kind) {
            case 'int':
                if (! is_int($value)) {
                    throw self::mismatch($node, $value, $path);
                }

                return $value;
            case 'float':
                if (! is_int($value) && ! is_float($value)) {
                    throw self::mismatch($node, $value, $path);
                }

                return (float) $value;
            case 'string':
                if (! is_string($value)) {
                    throw self::mismatch($node, $value, $path);
                }

                return $value;
            case 'bool':
                if (! is_bool($value)) {
                    throw self::mismatch($node, $value, $path);
                }

                return $value;
            case 'datetime':
                if (! is_string($value) || ! preg_match(self::RFC3339, $value)) {
                    throw BridgeException::invalidArguments("{$path}: expected an RFC 3339 date-time string.");
                }
                try {
                    $class = $node->class === DateTimeInterface::class ? DateTimeImmutable::class : (string) $node->class;

                    return new $class($value);
                } catch (Throwable) {
                    throw BridgeException::invalidArguments("{$path}: invalid date-time.");
                }
            case 'list':
                if (! is_array($value) || ! array_is_list($value)) {
                    throw self::mismatch($node, $value, $path);
                }
                $items = [];
                foreach ($value as $index => $item) {
                    $items[] = self::decode($node->item ?? new TypeNode('null'), $item, "{$path}[{$index}]");
                }

                return $items;
            case 'map':
                if (! is_array($value) || ($value !== [] && array_is_list($value))) {
                    throw self::mismatch($node, $value, $path);
                }
                $map = [];
                foreach ($value as $key => $item) {
                    $map[(string) $key] = self::decode($node->item ?? new TypeNode('null'), $item, "{$path}.{$key}");
                }

                return $map;
            case 'enum':
                if (($node->backing === 'int' && ! is_int($value)) || ($node->backing === 'string' && ! is_string($value))) {
                    throw self::mismatch($node, $value, $path);
                }
                /** @var class-string<BackedEnum> $class */
                $class = (string) $node->class;
                $case = $class::tryFrom($value);
                if ($case === null) {
                    throw BridgeException::invalidArguments("{$path}: `{$value}` is not a valid {$node->defName}.");
                }

                return $case;
            case 'model':
                return self::model($node, $value, $path);
            case 'data':
                return self::data($node, $value, $path);
        }

        throw BridgeException::invalidArguments("{$path}: unsupported type.");
    }

    /**
     * An uploaded file: `{"upload": {"part", "name", "type", "size", "sha256"}}` in the signed
     * body, and the file itself in the multipart part it names. The file must have exactly the
     * signed size and SHA-256, so the signature covers its bytes too.
     *
     * @param  array<string, UploadedFile>  $uploads
     */
    private static function upload(TypeNode $node, mixed $value, string $path, array $uploads): ?\Symfony\Component\HttpFoundation\File\UploadedFile
    {
        if ($value === null) {
            if ($node->nullable) {
                return null;
            }
            throw BridgeException::invalidArguments("{$path}: expected an uploaded file, got null.");
        }
        $reference = is_array($value) && count($value) === 1 && is_array($value['upload'] ?? null) ? $value['upload'] : null;
        $part = $reference['part'] ?? null;
        $size = $reference['size'] ?? null;
        $sha256 = $reference['sha256'] ?? null;
        $name = $reference['name'] ?? null;
        $type = $reference['type'] ?? null;
        if (! is_string($part) || ! is_int($size) || ! is_string($sha256) || ! is_string($name) || ! (is_string($type) || $type === null)) {
            throw BridgeException::invalidArguments("{$path}: expected an {\"upload\": {part, name, type, size, sha256}} reference.");
        }
        $file = $uploads[$part] ?? null;
        if (! $file instanceof \Symfony\Component\HttpFoundation\File\UploadedFile || ! $file->isValid()) {
            throw BridgeException::invalidArguments("{$path}: the call has no valid file in the part `{$part}` (check upload_max_filesize and post_max_size).");
        }
        $real = (string) $file->getRealPath();
        if ($file->getSize() !== $size || ! hash_equals(strtolower($sha256), (string) hash_file('sha256', $real))) {
            throw BridgeException::invalidArguments("{$path}: the uploaded file doesn't match its signed size and SHA-256.");
        }
        // The name and type the Rust app signed, not the ones in the part's headers.
        $test = ! is_uploaded_file($real);
        if ((string) $node->class === UploadedFile::class) {
            return new UploadedFile($real, self::fileName($name), $type ?? 'application/octet-stream', UPLOAD_ERR_OK, $test);
        }

        return new \Symfony\Component\HttpFoundation\File\UploadedFile($real, self::fileName($name), $type ?? 'application/octet-stream', UPLOAD_ERR_OK, $test);
    }

    private static function fileName(string $name): string
    {
        $name = basename(str_replace('\\', '/', $name));

        return $name === '' || $name === '.' || $name === '..' ? 'upload' : $name;
    }

    private static function model(TypeNode $node, mixed $value, string $path): Model
    {
        if (! is_array($value) || count($value) !== 2 || ! array_key_exists('type', $value) || ! array_key_exists('id', $value)) {
            throw BridgeException::invalidArguments("{$path}: expected a {\"type\": \"{$node->alias}\", \"id\": ...} reference.");
        }
        if ($value['type'] !== $node->alias) {
            throw BridgeException::invalidArguments("{$path}: expected a `{$node->alias}` reference.");
        }
        $id = $value['id'];
        if (($node->keyType === 'int' && ! is_int($id)) || ($node->keyType === 'string' && ! is_string($id))) {
            throw BridgeException::invalidArguments("{$path}.id: expected ".($node->keyType === 'int' ? 'an integer' : 'a string').'.');
        }

        /** @var class-string<Model> $class */
        $class = (string) $node->class;
        $model = $class::query()->whereKey($id)->first();
        if ($model === null) {
            throw new BridgeException(404, 'model_not_found', "{$path}: no `{$node->alias}` with this id.");
        }

        return $model;
    }

    private static function data(TypeNode $node, mixed $value, string $path): object
    {
        if (! is_array($value) || ($value !== [] && array_is_list($value))) {
            throw self::mismatch($node, $value, $path);
        }
        foreach (array_keys($value) as $key) {
            if (! isset($node->properties[(string) $key])) {
                throw BridgeException::invalidArguments("{$path}: unknown property `{$key}`.");
            }
        }
        $named = [];
        foreach ($node->properties as $name => $property) {
            if (! array_key_exists($name, $value)) {
                if (in_array($name, $node->optional, true)) {
                    continue;
                }
                throw BridgeException::invalidArguments("{$path}.{$name}: missing required property.");
            }
            $named[$name] = self::decode($property, $value[$name], "{$path}.{$name}");
        }

        return (new ReflectionClass((string) $node->class))->newInstanceArgs($named);
    }

    /**
     * The JSON value of a method's result. A value that doesn't match the declared type (a list
     * holding something else than its PHPDoc says, an unsaved model) is the method's bug, so it
     * fails with `result_not_serializable` instead of sending something the Rust types reject.
     */
    public static function encode(TypeNode $node, mixed $value, string $path = 'result'): mixed
    {
        if ($value === null) {
            if ($node->nullable || $node->kind === 'null') {
                return null;
            }
            throw self::badResult($path, 'is null, but the declared type is not nullable');
        }

        switch ($node->kind) {
            case 'null':
                return null;
            case 'int':
                return is_int($value) ? $value : throw self::badResult($path, 'is not an int');
            case 'float':
                return is_int($value) || is_float($value) ? (float) $value : throw self::badResult($path, 'is not a float');
            case 'string':
                return is_string($value) ? $value : throw self::badResult($path, 'is not a string');
            case 'bool':
                return is_bool($value) ? $value : throw self::badResult($path, 'is not a bool');
            case 'datetime':
                return $value instanceof DateTimeInterface ? $value->format(DateTimeInterface::RFC3339_EXTENDED) : throw self::badResult($path, 'is not a date');
            case 'list':
                if (! is_iterable($value)) {
                    throw self::badResult($path, 'is not a list');
                }
                $items = [];
                $index = 0;
                foreach ($value as $item) {
                    $items[] = self::encode($node->item ?? new TypeNode('null'), $item, "{$path}[{$index}]");
                    $index++;
                }

                return $items;
            case 'map':
                if (! is_iterable($value)) {
                    throw self::badResult($path, 'is not a map');
                }
                $map = new stdClass;
                foreach ($value as $key => $item) {
                    $map->{(string) $key} = self::encode($node->item ?? new TypeNode('null'), $item, "{$path}.{$key}");
                }

                return $map;
            case 'enum':
                return $value instanceof BackedEnum && $value instanceof $node->class ? $value->value : throw self::badResult($path, "is not a {$node->defName}");
            case 'model':
                if (! $value instanceof Model || ! $value instanceof $node->class || $value->getKey() === null) {
                    throw self::badResult($path, "is not a saved {$node->alias} model");
                }

                return ['type' => $node->alias, 'id' => $value->getKey()];
            case 'data':
                if (! $value instanceof $node->class) {
                    throw self::badResult($path, "is not a {$node->defName}");
                }
                $object = new stdClass;
                foreach ($node->properties as $name => $property) {
                    $object->{$name} = self::encode($property, $value->{$name}, "{$path}.{$name}");
                }

                return $object;
        }

        throw self::badResult($path, 'has an unsupported type');
    }

    private static function mismatch(TypeNode $node, mixed $value, string $path): BridgeException
    {
        return BridgeException::invalidArguments("{$path}: expected ".self::expected($node).', got '.self::jsonType($value).'.');
    }

    private static function expected(TypeNode $node): string
    {
        return match ($node->kind) {
            'int' => 'an integer',
            'float' => 'a number',
            'string' => 'a string',
            'bool' => 'a boolean',
            'list' => 'an array',
            'map', 'data' => 'an object',
            'enum' => "a {$node->defName} value",
            'model' => "a `{$node->alias}` reference",
            'datetime' => 'a date-time string',
            default => $node->kind,
        };
    }

    private static function jsonType(mixed $value): string
    {
        return match (true) {
            is_int($value) => 'an integer',
            is_float($value) => 'a number',
            is_string($value) => 'a string',
            is_bool($value) => 'a boolean',
            is_array($value) && array_is_list($value) && $value !== [] => 'an array',
            is_array($value) => 'an object',
            default => get_debug_type($value),
        };
    }

    private static function badResult(string $path, string $problem): BridgeException
    {
        return new BridgeException(500, 'result_not_serializable', "The exposed method's {$path} {$problem}.");
    }
}
