<?php

declare(strict_types=1);

namespace app\Sync;

use app\Auth\AuthException;

/**
 * The game a version or change request runs on: the Minecraft version, the loader and the loader's version. A mirror
 * installs the same before it applies a pull, so every upload names them.
 */
final class GameVersion
{
    /** The loaders the launcher installs. */
    public const LOADERS = ['vanilla', 'fabric', 'quilt', 'forge', 'neoforge'];

    public const MESSAGE_MAX_CHARACTERS = 500;

    private function __construct()
    {
    }

    /**
     * The game fields of a request body, checked. A vanilla game has no loader version; every other loader needs one.
     *
     * @param array<string, mixed> $body
     * @return array{minecraft_version: string, loader: string, loader_version: ?string}
     * @throws AuthException invalid_minecraft_version, invalid_loader or invalid_loader_version (400)
     */
    public static function fromBody(array $body): array
    {
        $minecraft = $body['minecraft_version'] ?? null;
        if (!self::validMinecraftVersion($minecraft)) {
            throw new AuthException('invalid_minecraft_version', 400);
        }

        $loader = $body['loader'] ?? null;
        if (!is_string($loader) || !in_array($loader, self::LOADERS, true)) {
            throw new AuthException('invalid_loader', 400);
        }

        $loaderVersion = $body['loader_version'] ?? null;
        if ($loader === 'vanilla' ? $loaderVersion !== null : !self::validLoaderVersion($loaderVersion)) {
            throw new AuthException('invalid_loader_version', 400);
        }

        return ['minecraft_version' => $minecraft, 'loader' => $loader, 'loader_version' => $loaderVersion];
    }

    /** A release, snapshot, pre-release or release candidate id, such as 1.21.1, 24w14a or 1.20.5-rc1. */
    public static function validMinecraftVersion(mixed $version): bool
    {
        return is_string($version) && preg_match('/^[0-9A-Za-z][0-9A-Za-z._+-]{0,31}$/D', $version) === 1;
    }

    /** A loader version such as 0.16.5, 47.3.0 or 21.1.77-beta. */
    public static function validLoaderVersion(mixed $version): bool
    {
        return is_string($version) && preg_match('/^[0-9A-Za-z][0-9A-Za-z._+-]{0,63}$/D', $version) === 1;
    }

    /**
     * An optional message: absent or null, or 1 to 500 characters of valid UTF-8 whose only control characters are line
     * breaks and tabs.
     *
     * @throws AuthException invalid_message (400)
     */
    public static function message(mixed $message): ?string
    {
        if ($message === null) {
            return null;
        }

        if (!Text::valid($message, self::MESSAGE_MAX_CHARACTERS, multiline: true)) {
            throw new AuthException('invalid_message', 400);
        }

        return $message;
    }
}
