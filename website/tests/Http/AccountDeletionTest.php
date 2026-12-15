<?php

declare(strict_types=1);

namespace tests\Http;

use app\Auth\JwtIssuer;
use app\Auth\PasswordHasher;
use app\Auth\RefreshTokens;
use app\Config\Config;
use app\Mail\MemoryMailer;
use app\Mail\Outbox;
use app\Users\AccountDeletion;
use app\Users\UserRepository;
use Psr\Http\Message\ResponseInterface;
use Slim\App;
use Slim\Psr7\Factory\ServerRequestFactory;
use Slim\Psr7\Factory\StreamFactory;
use tests\Billing\FakeStripeHttpClient;
use tests\Support\DatabaseTestCase;
use tests\Sync\SyncFixtures;

/** POST /api/account/delete, the restore a sign-in makes, and the purge 30 days later. */
final class AccountDeletionTest extends DatabaseTestCase
{
    use SyncFixtures;

    private const PASSWORD = 'correct horse battery staple';
    private const EMAIL = 'ada@example.test';

    private static ?App $app = null;
    private FakeStripeHttpClient $stripe;
    private int $user;

    protected function setUp(): void
    {
        parent::setUp();

        MemoryMailer::reset();
        Outbox::reset();
        Config::set('STRIPE_SECRET_KEY', 'sk_test_fake');
        $this->stripe = new FakeStripeHttpClient();
        $this->stripe->install();

        $users = new UserRepository();
        $this->user = $users->create(self::EMAIL, (new PasswordHasher())->hash(self::PASSWORD), null);
        $users->markVerified($this->user);
        $users->setUsername($this->user, 'Ada_L');
    }

    protected function tearDown(): void
    {
        FakeStripeHttpClient::uninstall();
        Config::reset();

        parent::tearDown();
    }

    public function test_a_wrong_password_changes_nothing(): void
    {
        $session = $this->login();

        $this->assertError($this->send('POST', '/api/account/delete', ['password' => 'wrong'], $session), 401, 'invalid_credentials');
        $this->assertError($this->send('POST', '/api/account/delete', [], $session), 401, 'invalid_credentials');
        $this->assertSame(200, $this->send('GET', '/api/me', token: $session)->getStatusCode());
    }

    public function test_deletion_disables_the_account_cancels_billing_and_a_sign_in_restores_it(): void
    {
        $this->pdo()->prepare(
            "INSERT INTO subscriptions (user_id, stripe_customer_id, stripe_subscription_id, plan, billing_interval, status)
             VALUES (?, 'cus_1', 'sub_1', 'solo', 'monthly', 'active')"
        )->execute([$this->user]);
        $this->stripe->setSubscription('sub_1', ['object' => 'subscription', 'id' => 'sub_1', 'status' => 'active']);
        $session = $this->login();

        $deleted = $this->send('POST', '/api/account/delete', ['password' => self::PASSWORD], $session);
        $this->assertSame(202, $deleted->getStatusCode(), (string) $deleted->getBody());
        $purgeAt = new \DateTimeImmutable($this->body($deleted)['deletion_purge_at']);
        self::assertEqualsWithDelta(time() + 30 * 86400, $purgeAt->getTimestamp(), 120);

        self::assertContains(['method' => 'delete', 'path' => '/v1/subscriptions/sub_1', 'params' => []], $this->stripe->calls());
        self::assertSame('canceled', $this->pdo()->query("SELECT status FROM subscriptions WHERE user_id = {$this->user}")->fetchColumn());
        $this->assertError($this->send('GET', '/api/me', token: $session), 401, 'unauthorized');
        self::assertSame(0, (int) $this->pdo()->query("SELECT COUNT(*) FROM refresh_tokens WHERE user_id = {$this->user} AND revoked_at IS NULL")->fetchColumn());
        self::assertStringContainsString('will be deleted', $this->mail()[0]['subject']);

        $again = $this->login();
        $this->assertSame(200, $this->send('GET', '/api/me', token: $again)->getStatusCode());
        self::assertNull($this->pdo()->query("SELECT deletion_requested_at FROM users WHERE id = {$this->user}")->fetchColumn());
        self::assertStringContainsString('restored', $this->mail()[1]['subject']);
    }

    public function test_an_account_without_a_password_needs_a_recent_sign_in(): void
    {
        $users = new UserRepository();
        $sso = $users->create('grace@example.test', null, null);
        $users->markVerified($sso);
        $family = (new RefreshTokens())->issue($sso, 'web')['family_id'];
        $token = JwtIssuer::fromConfig()->issue($sso, $family)['token'];

        $this->pdo()->prepare('UPDATE refresh_tokens SET created_at = DATE_SUB(NOW(6), INTERVAL 1 HOUR) WHERE family_id = ?')->execute([$family]);
        $this->assertError($this->send('POST', '/api/account/delete', [], $token), 403, 'reauth_required');

        $this->pdo()->prepare('UPDATE refresh_tokens SET created_at = NOW(6) WHERE family_id = ?')->execute([$family]);
        $this->assertSame(202, $this->send('POST', '/api/account/delete', [], $token)->getStatusCode());
    }

    public function test_the_purge_deletes_the_account_and_its_instances_after_30_days(): void
    {
        $friend = $this->member('linus@example.test', 'Linus', true, 'solo');
        $mine = $this->instance($this->user, 'Mine');
        $this->share($mine, $friend, 'editor');
        $theirs = $this->instance($friend, 'Theirs');
        $this->insertVersion($theirs, $this->user, [['path' => 'mods/a.jar', 'sha256' => $this->digest('a'), 'size' => 1]]);
        $this->insertVersion($mine, $this->user, [['path' => 'mods/b.jar', 'sha256' => $this->digest('b'), 'size' => 1]]);

        $this->assertSame(202, $this->send('POST', '/api/account/delete', ['password' => self::PASSWORD], $this->login())->getStatusCode());
        self::assertSame(0, AccountDeletion::purge());

        $this->pdo()->exec("UPDATE users SET deletion_purge_at = DATE_SUB(NOW(6), INTERVAL 1 MINUTE) WHERE id = {$this->user}");
        $this->assertError($this->send('POST', '/api/auth/login', ['email' => self::EMAIL, 'password' => self::PASSWORD]), 401, 'unauthorized');
        self::assertSame(1, AccountDeletion::purge());

        self::assertSame(0, (int) $this->pdo()->query("SELECT COUNT(*) FROM users WHERE id = {$this->user}")->fetchColumn());
        self::assertSame([$theirs], array_map('intval', $this->pdo()->query('SELECT id FROM instances')->fetchAll(\PDO::FETCH_COLUMN)));
        // The friend's instance keeps the version this account wrote, credited to its owner.
        self::assertSame($friend, (int) $this->pdo()->query("SELECT pushed_by FROM instance_versions WHERE instance_id = $theirs")->fetchColumn());
        self::assertSame(0, (int) $this->pdo()->query("SELECT COUNT(*) FROM audit_events WHERE user_id = {$this->user} AND ip IS NOT NULL")->fetchColumn());
    }

    private function login(): string
    {
        $response = $this->send('POST', '/api/auth/login', ['email' => self::EMAIL, 'password' => self::PASSWORD]);
        $this->assertSame(200, $response->getStatusCode(), (string) $response->getBody());

        return $this->body($response)['access_token'];
    }

    /** @return list<array{to: string, subject: string, text: string, html: string}> */
    private function mail(): array
    {
        Outbox::flush(static fn () => new MemoryMailer());

        return array_values(array_filter(MemoryMailer::sent(), static fn (array $m): bool => $m['to'] === self::EMAIL));
    }

    /** @param array<string, mixed>|null $json */
    private function send(string $method, string $path, ?array $json = null, ?string $token = null): ResponseInterface
    {
        $request = (new ServerRequestFactory())->createServerRequest($method, $path, ['REMOTE_ADDR' => '198.51.100.44']);
        if ($json !== null) {
            $request = $request
                ->withHeader('Content-Type', 'application/json')
                ->withBody((new StreamFactory())->createStream(json_encode((object) $json, JSON_THROW_ON_ERROR)));
        }
        if ($token !== null) {
            $request = $request->withHeader('Authorization', 'Bearer ' . $token);
        }

        if (self::$app === null) {
            self::$app = require dirname(__DIR__, 2) . '/api/bootstrap.php';
        }

        return self::$app->handle($request);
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
