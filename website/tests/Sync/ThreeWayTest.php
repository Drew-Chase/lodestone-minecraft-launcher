<?php

declare(strict_types=1);

namespace tests\Sync;

use app\Auth\AuthException;
use app\Sync\ThreeWay;
use PHPUnit\Framework\TestCase;

/** The file-level three-way merge rule of decision 0.1. No database is needed. */
final class ThreeWayTest extends TestCase
{
    public function test_changes_on_different_paths_merge(): void
    {
        $base = ['a' => $this->f('1'), 'b' => $this->f('2'), 'c' => $this->f('3')];
        $head = ['a' => $this->f('1h'), 'b' => $this->f('2'), 'c' => $this->f('3')];
        $request = ['a' => $this->f('1'), 'b' => $this->f('2r'), 'd' => $this->f('4')];

        $merged = ThreeWay::files($base, $head, $request);

        self::assertSame([], $merged['conflicts']);
        self::assertSame(['a' => '1h', 'b' => '2r', 'd' => '4'], $this->digests($merged['files']));
    }

    public function test_the_same_change_on_both_sides_is_kept_once(): void
    {
        $base = ['a' => $this->f('1'), 'gone' => $this->f('2')];
        $both = ['a' => $this->f('1x'), 'new' => $this->f('3')];

        $merged = ThreeWay::files($base, $both, $both);

        self::assertSame([], $merged['conflicts']);
        self::assertSame(['a' => '1x', 'new' => '3'], $this->digests($merged['files']));
    }

    public function test_different_changes_to_one_path_conflict(): void
    {
        $base = ['a' => $this->f('1'), 'b' => $this->f('2')];
        $head = ['a' => $this->f('1h'), 'b' => $this->f('2'), 'n' => $this->f('head-new')];
        $request = ['a' => $this->f('1r'), 'b' => $this->f('2'), 'n' => $this->f('request-new')];

        $merged = ThreeWay::files($base, $head, $request);

        self::assertSame(['a', 'n'], $merged['conflicts']);
        self::assertSame(['b' => '2'], $this->digests($merged['files']));
    }

    public function test_a_delete_against_a_modify_conflicts_both_ways(): void
    {
        $base = ['a' => $this->f('1'), 'b' => $this->f('2')];
        $head = ['a' => $this->f('1h')];
        $request = ['b' => $this->f('2r')];

        self::assertSame(['a', 'b'], ThreeWay::files($base, $head, $request)['conflicts']);
    }

    public function test_a_delete_on_one_side_is_taken(): void
    {
        $base = ['a' => $this->f('1'), 'b' => $this->f('2')];
        $head = ['b' => $this->f('2')];
        $request = ['a' => $this->f('1')];

        $merged = ThreeWay::files($base, $head, $request);

        self::assertSame([], $merged['conflicts']);
        self::assertSame([], $merged['files']);
    }

    public function test_resolutions_keep_the_chosen_side_and_ignore_paths_without_a_conflict(): void
    {
        $base = ['a' => $this->f('1'), 'b' => $this->f('2'), 'c' => $this->f('3')];
        $head = ['a' => $this->f('1h'), 'b' => $this->f('2h'), 'c' => $this->f('3')];
        $request = ['a' => $this->f('1r'), 'c' => $this->f('3r')];

        $merged = ThreeWay::files($base, $head, $request, ['a' => 'request', 'b' => 'request', 'c' => 'head']);

        self::assertSame([], $merged['conflicts']);
        // b: the request deleted it against the head's change, and the owner kept the request's side.
        // c: no conflict, so the resolution is ignored and the request's change is taken.
        self::assertSame(['a' => '1r', 'c' => '3r'], $this->digests($merged['files']));
    }

    public function test_a_kept_file_carries_its_sides_size_and_time(): void
    {
        $merged = ThreeWay::files([], ['h' => $this->f('x', 7, 11)], ['r' => $this->f('y', 9, 13)]);

        self::assertSame([
            ['path' => 'h', 'sha256' => 'x', 'size' => 7, 'mtime_ms' => 11],
            ['path' => 'r', 'sha256' => 'y', 'size' => 9, 'mtime_ms' => 13],
        ], $merged['files']);
    }

    public function test_a_path_of_digits_only_keeps_its_string_form(): void
    {
        $merged = ThreeWay::files([], ['10' => $this->f('a')], ['9' => $this->f('b')]);

        self::assertSame(['10', '9'], array_column($merged['files'], 'path'));
    }

    public function test_the_game_merges_as_one_unit(): void
    {
        $base = $this->game('1.21.1', 'fabric', '0.16.5');
        $updated = $this->game('1.21.1', 'fabric', '0.16.9');
        $other = $this->game('1.21.4', 'fabric', '0.16.9');

        self::assertSame('head', ThreeWay::game($base, $updated, $base));
        self::assertSame('request', ThreeWay::game($base, $base, $updated));
        self::assertSame('head', ThreeWay::game($base, $updated, $updated));
        self::assertNull(ThreeWay::game($base, $updated, $other));
        self::assertSame('request', ThreeWay::game($base, $updated, $other, 'request'));
    }

    public function test_resolutions_are_checked(): void
    {
        self::assertSame(['files' => [], 'game' => null], ThreeWay::resolutions(null));
        self::assertSame(['files' => [], 'game' => null], ThreeWay::resolutions($this->json('{}')));
        self::assertSame(
            ['files' => ['mods/a.jar' => 'head', '10' => 'request'], 'game' => 'request'],
            ThreeWay::resolutions($this->json('{"files": {"mods/a.jar": "head", "10": "request"}, "game": "request"}')),
        );

        $bad = ['"head"', '["head"]', '{"files": "head"}', '{"files": ["head"]}', '{"files": {"a": "mine"}}', '{"game": "both"}', '{"other": {}}', '{"files": {"a": null}}'];
        foreach ($bad as $resolve) {
            try {
                ThreeWay::resolutions($this->json($resolve));
                self::fail("accepted $resolve");
            } catch (AuthException $e) {
                self::assertSame('invalid_resolution', $e->errorCode);
            }
        }
    }

    /** Decodes JSON the way Body::parse does: objects as stdClass. */
    private function json(string $json): mixed
    {
        return json_decode($json, false, 64, JSON_THROW_ON_ERROR);
    }

    /** @return array{sha256: string, size: int, mtime_ms: int} */
    private function f(string $sha256, int $size = 1, int $mtime = 1): array
    {
        return ['sha256' => $sha256, 'size' => $size, 'mtime_ms' => $mtime];
    }

    /** @return array{minecraft_version: string, loader: string, loader_version: string} */
    private function game(string $minecraft, string $loader, string $version): array
    {
        return ['minecraft_version' => $minecraft, 'loader' => $loader, 'loader_version' => $version];
    }

    /**
     * @param list<array{path: string, sha256: string}> $files
     * @return array<string, string>
     */
    private function digests(array $files): array
    {
        return array_column($files, 'sha256', 'path');
    }
}
