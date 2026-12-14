<?php

declare(strict_types=1);

namespace app\Sync;

/** Checks for user-written text: messages, titles, descriptions and comments. */
final class Text
{
    private function __construct()
    {
    }

    /**
     * 1 to $max characters of valid UTF-8 that are not all white space, with no control characters. Multiline text may
     * also hold line feeds, carriage returns and tabs.
     */
    public static function valid(mixed $text, int $max, bool $multiline = false): bool
    {
        if (!is_string($text) || preg_match('//u', $text) !== 1) {
            return false;
        }

        $length = mb_strlen($text, 'UTF-8');
        if ($length < 1 || $length > $max || trim($text) === '') {
            return false;
        }

        $controls = $multiline ? '/(?![\n\r\t])\p{Cc}/u' : '/\p{Cc}/u';

        return preg_match($controls, $text) !== 1;
    }
}
