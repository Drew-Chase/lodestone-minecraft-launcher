<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;
use stdClass;

/**
 * The file-level three-way merge of decision 0.1, with no database. Each path is compared by digest across the base the
 * request was made on, the current head and the request:
 *
 * - unchanged by the request: the head's side is kept;
 * - unchanged on the head: the request's side is taken, a removal included;
 * - the same change on both sides: kept once;
 * - anything else is a conflict, until the owner keeps one side for that path.
 *
 * There is no text merging. The game (Minecraft version, loader and loader version) merges by the same rule as one unit,
 * with its own resolution.
 */
final class ThreeWay
{
    public const HEAD = 'head';
    public const REQUEST = 'request';

    private function __construct()
    {
    }

    /**
     * Checks the owner's resolutions: {"files": {path: "head"|"request"}, "game": "head"|"request"}, both optional.
     *
     * @return array{files: array<string, 'head'|'request'>, game: 'head'|'request'|null}
     * @throws AuthException invalid_resolution (400)
     */
    public static function resolutions(mixed $resolve): array
    {
        if ($resolve === null) {
            return ['files' => [], 'game' => null];
        }

        // Body::parse decodes nested JSON objects as stdClass, so a list or a bare string is told apart here.
        if (!$resolve instanceof stdClass) {
            throw new AuthException('invalid_resolution', 400);
        }
        $fields = get_object_vars($resolve);
        if (array_diff(array_keys($fields), ['files', 'game']) !== []) {
            throw new AuthException('invalid_resolution', 400);
        }

        $files = $fields['files'] ?? new stdClass();
        if (!$files instanceof stdClass) {
            throw new AuthException('invalid_resolution', 400);
        }

        $checked = [];
        foreach (get_object_vars($files) as $path => $side) {
            if (!self::isSide($side)) {
                throw new AuthException('invalid_resolution', 400);
            }
            // A path of digits only is an integer key in a PHP array.
            $checked[(string) $path] = $side;
        }

        $game = $fields['game'] ?? null;
        if ($game !== null && !self::isSide($game)) {
            throw new AuthException('invalid_resolution', 400);
        }

        return ['files' => $checked, 'game' => $game];
    }

    /**
     * Merges the three file maps, keyed by path. A file taken from a side keeps that side's size and modified time.
     *
     * @param array<array-key, array{sha256: string, size: int, mtime_ms: int}> $base
     * @param array<array-key, array{sha256: string, size: int, mtime_ms: int}> $head
     * @param array<array-key, array{sha256: string, size: int, mtime_ms: int}> $request
     * @param array<string, 'head'|'request'> $resolve The owner's side per conflicting path.
     * @return array{files: list<array{path: string, sha256: string, size: int, mtime_ms: int}>, conflicts: list<string>}
     *         Files sorted by path; conflicts are the unresolved paths, sorted.
     */
    public static function files(array $base, array $head, array $request, array $resolve = []): array
    {
        $paths = [];
        foreach ([$base, $head, $request] as $side) {
            foreach (array_keys($side) as $path) {
                // A path of digits only is an integer key in a PHP array.
                $paths[(string) $path] = true;
            }
        }
        $paths = array_map('strval', array_keys($paths));
        sort($paths, SORT_STRING);

        $files = [];
        $conflicts = [];
        foreach ($paths as $path) {
            $b = $base[$path] ?? null;
            $h = $head[$path] ?? null;
            $r = $request[$path] ?? null;

            $choice = self::choose(self::digest($b), self::digest($h), self::digest($r), $resolve[$path] ?? null);
            if ($choice === null) {
                $conflicts[] = $path;
                continue;
            }

            $kept = $choice === self::HEAD ? $h : $r;
            if ($kept !== null) {
                $files[] = ['path' => $path, 'sha256' => $kept['sha256'], 'size' => $kept['size'], 'mtime_ms' => $kept['mtime_ms']];
            }
        }

        return ['files' => $files, 'conflicts' => $conflicts];
    }

    /**
     * Merges the game fields as one unit. Returns the side to keep, or null for an unresolved conflict.
     *
     * @param array{minecraft_version: ?string, loader: ?string, loader_version: ?string} $base
     * @param array{minecraft_version: ?string, loader: ?string, loader_version: ?string} $head
     * @param array{minecraft_version: ?string, loader: ?string, loader_version: ?string} $request
     * @param 'head'|'request'|null $resolve The owner's side if the game conflicts.
     * @return 'head'|'request'|null
     */
    public static function game(array $base, array $head, array $request, ?string $resolve = null): ?string
    {
        return self::choose(self::gameKey($base), self::gameKey($head), self::gameKey($request), $resolve);
    }

    /**
     * The rule for one item, given each side's identity (null when absent).
     *
     * @param 'head'|'request'|null $resolution
     * @return 'head'|'request'|null
     */
    private static function choose(?string $base, ?string $head, ?string $request, ?string $resolution): ?string
    {
        if ($request === $base || $head === $request) {
            return self::HEAD;
        }

        if ($head === $base) {
            return self::REQUEST;
        }

        return $resolution;
    }

    private static function isSide(mixed $side): bool
    {
        return $side === self::HEAD || $side === self::REQUEST;
    }

    /** @param array{sha256: string}|null $file */
    private static function digest(?array $file): ?string
    {
        return $file === null ? null : $file['sha256'];
    }

    /** @param array{minecraft_version: ?string, loader: ?string, loader_version: ?string} $game */
    private static function gameKey(array $game): string
    {
        return json_encode(
            [$game['minecraft_version'] ?? null, $game['loader'] ?? null, $game['loader_version'] ?? null],
            JSON_THROW_ON_ERROR,
        );
    }
}
