<?php

declare(strict_types=1);

namespace app\Mail;

/**
 * The text of the lifecycle emails: a lapsed plan's notices, a deletion request and a restored account. Every value placed
 * in the HTML body is escaped.
 */
final class LifecycleMail
{
    private function __construct()
    {
    }

    /**
     * @param string $deletesAt ISO 8601
     * @return array{subject: string, text: string, html: string}
     */
    public static function lapseNotice(string $appUrl, string $deletesAt): array
    {
        $date = self::date($deletesAt);
        $billing = rtrim($appUrl, '/') . '/dashboard/billing';

        return self::message(
            'Your Lodestone cloud instances will be deleted on ' . $date,
            'Your Lodestone plan has ended, so your cloud instances are frozen: they take no new versions, and you and your '
            . "friends can still download them. On $date they will be deleted from the cloud. Copies on your computers are not "
            . 'touched.',
            "To keep them, choose a plan at $billing before then.",
            $billing,
        );
    }

    /**
     * @param string $purgeAt ISO 8601
     * @return array{subject: string, text: string, html: string}
     */
    public static function deletionScheduled(string $appUrl, string $purgeAt): array
    {
        $date = self::date($purgeAt);
        $login = rtrim($appUrl, '/') . '/login';

        return self::message(
            'Your Lodestone account will be deleted on ' . $date,
            "You asked to delete your Lodestone account. It is disabled now, every sign-in has ended, and any subscription has "
            . "been cancelled. On $date the account is deleted with its cloud instances, friendships and shares. Friends keep "
            . 'their own copies of instances you shared.',
            "Changed your mind? Sign in at $login before then to restore the account. If you did not ask for this, sign in and change your password.",
            $login,
        );
    }

    /** @return array{subject: string, text: string, html: string} */
    public static function restored(string $appUrl): array
    {
        $billing = rtrim($appUrl, '/') . '/dashboard/billing';

        return self::message(
            'Your Lodestone account has been restored',
            'You signed in, so your account will not be deleted. Its subscription was cancelled when you asked for deletion, '
            . 'and your cloud instances stay frozen until you choose a plan again.',
            "Choose a plan at $billing.",
            $billing,
        );
    }

    /**
     * @return array{subject: string, text: string, html: string}
     */
    private static function message(string $subject, string $body, string $action, string $link): array
    {
        $escape = static fn (string $text): string => htmlspecialchars($text, ENT_QUOTES | ENT_SUBSTITUTE, 'UTF-8');
        $linked = str_replace($escape($link), '<a href="' . $escape($link) . '">' . $escape($link) . '</a>', $escape($action));

        return [
            'subject' => $subject,
            'text' => "$body\n\n$action\n",
            'html' => '<!DOCTYPE html><html><head><meta charset="utf-8"><title>' . $escape($subject) . '</title></head>'
                . '<body style="font-family:sans-serif;"><p>' . $escape($body) . '</p><p>' . $linked . '</p></body></html>',
        ];
    }

    /** An ISO time as a date in words, such as "15 March 2027" (UTC). */
    private static function date(string $iso): string
    {
        return (new \DateTimeImmutable($iso))->setTimezone(new \DateTimeZone('UTC'))->format('j F Y');
    }
}
