<?php

declare(strict_types=1);

namespace tests\Http;

use app\Auth\JwtIssuer;
use app\Auth\Tokens;
use Psr\Http\Message\ResponseInterface;
use Slim\App;
use Slim\Psr7\Factory\ServerRequestFactory;
use Slim\Psr7\Factory\StreamFactory;
use tests\Storage\FakeBlobStore;

/**
 * HTTP helpers for the version and change-request tests: signed-in calls into the app, uploads whose blobs the fake
 * store receives, and decoded bodies. The using class keeps a FakeBlobStore in $blobs.
 */
trait SyncCalls
{
    private static ?App $syncApp = null;

    private FakeBlobStore $blobs;

    /** @return array{minecraft_version: string, loader: string, loader_version: string} */
    private static function game(): array
    {
        return ['minecraft_version' => '1.21.1', 'loader' => 'fabric', 'loader_version' => '0.16.5'];
    }

    /**
     * A manifest entry for a seed. The digest is the SHA-256 of the seed, so two entries with one seed share a blob.
     *
     * @return array{path: string, sha256: string, size: int, mtime_ms: int}
     */
    private function file(string $path, string $seed, int $size): array
    {
        return ['path' => $path, 'sha256' => hash('sha256', $seed), 'size' => $size, 'mtime_ms' => 1700000000000];
    }

    /**
     * Begins an upload at $path, stores each blob it asked for the way the client's PUT would, and commits.
     *
     * @param array<string, mixed> $body
     */
    private function uploadAndCommit(int $instance, string $path, array $body, int $as): ResponseInterface
    {
        $started = $this->call('POST', $path, $body, as: $as);
        $this->assertSame(201, $started->getStatusCode(), (string) $started->getBody());
        $started = $this->body($started);

        foreach ($started['uploads'] as $upload) {
            $this->blobs->put($upload['sha256'], $upload['size']);
        }

        return $this->call('POST', "/api/instances/$instance/uploads/{$started['upload_id']}/commit", as: $as);
    }

    /**
     * Pushes a version to the main line and returns it.
     *
     * @param list<array<string, mixed>> $files
     * @param array<string, mixed> $extra
     * @return array<string, mixed>
     */
    private function pushVersion(int $instance, int $as, array $files, array $extra = []): array
    {
        $response = $this->uploadAndCommit(
            $instance,
            "/api/instances/$instance/uploads",
            ['files' => $files, ...self::game(), 'base_version_id' => $this->head($instance), ...$extra],
            $as,
        );
        $this->assertSame(201, $response->getStatusCode(), (string) $response->getBody());

        return $this->body($response)['version'];
    }

    /** @param array<string, mixed>|null $json */
    private function call(string $method, string $path, ?array $json = null, ?int $as = null): ResponseInterface
    {
        $request = (new ServerRequestFactory())->createServerRequest($method, $path, ['REMOTE_ADDR' => '198.51.100.91']);

        if ($json !== null) {
            $request = $request
                ->withHeader('Content-Type', 'application/json')
                ->withBody((new StreamFactory())->createStream(json_encode($json, JSON_THROW_ON_ERROR)));
        }

        $query = parse_url($path, PHP_URL_QUERY);
        if (is_string($query)) {
            parse_str($query, $params);
            $request = $request->withQueryParams($params);
        }

        if ($as !== null) {
            $token = JwtIssuer::fromConfig()->issue($as, Tokens::familyId())['token'];
            $request = $request->withHeader('Authorization', 'Bearer ' . $token);
        }

        if (self::$syncApp === null) {
            self::$syncApp = require dirname(__DIR__, 2) . '/api/bootstrap.php';
        }

        return self::$syncApp->handle($request);
    }

    /** @return array<string, mixed> */
    private function body(ResponseInterface $response): array
    {
        $decoded = json_decode((string) $response->getBody(), true, 512, JSON_THROW_ON_ERROR);
        $this->assertIsArray($decoded);

        return $decoded;
    }

    private function assertError(ResponseInterface $response, int $status, string $code): void
    {
        $this->assertSame($status, $response->getStatusCode(), (string) $response->getBody());
        $this->assertSame($code, $this->body($response)['error'] ?? null);
    }
}
