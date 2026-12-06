package com.lodestonelauncher.agent;

import java.io.ByteArrayOutputStream;
import java.nio.charset.Charset;
import java.util.Locale;

/**
 * Code-source locations, as the loaders give them: {@code file:/.../mods/a.jar} from Fabric and Quilt,
 * {@code union:/.../mods/a.jar%23123!/} from Forge and NeoForge, {@code jar:file:/...!/} from others. A location is
 * compared with the mod folders in one form: percent-decoded, forward slashes, and lower case on Windows, whose paths
 * ignore case.
 */
final class Locations {
    private static final boolean WINDOWS =
            System.getProperty("os.name", "").toLowerCase(Locale.ROOT).startsWith("windows");
    private static final Charset UTF8 = Charset.forName("UTF-8");

    private Locations() {
    }

    /** A mod folder in the form locations are compared in, ending in a slash so a sibling folder never matches. */
    static String root(String folder) {
        String root = comparable(folder);
        return root.endsWith("/") ? root : root + "/";
    }

    /** True when {@code location}, already decoded, is inside one of {@code roots}. */
    static boolean inside(String location, String[] roots) {
        String comparable = comparable(location);
        for (String root : roots) {
            if (comparable.contains(root)) {
                return true;
            }
        }
        return false;
    }

    static String comparable(String text) {
        String slashes = text.replace('\\', '/');
        return WINDOWS ? slashes.toLowerCase(Locale.ROOT) : slashes;
    }

    /**
     * {@code text} with each {@code %XX} escape replaced by its byte, read as UTF-8. A {@code +} stays a plus, unlike
     * {@link java.net.URLDecoder}, since these are paths and not form data. A broken escape is kept as it is.
     */
    static String decode(String text) {
        if (text.indexOf('%') < 0) {
            return text;
        }
        ByteArrayOutputStream bytes = new ByteArrayOutputStream(text.length());
        int index = 0;
        while (index < text.length()) {
            char c = text.charAt(index);
            if (c == '%' && index + 2 < text.length()) {
                int high = Character.digit(text.charAt(index + 1), 16);
                int low = Character.digit(text.charAt(index + 2), 16);
                if (high >= 0 && low >= 0) {
                    bytes.write((high << 4) | low);
                    index += 3;
                    continue;
                }
            }
            // A character outside the basic plane is two chars, encoded together.
            int width = Character.charCount(text.codePointAt(index));
            byte[] encoded = text.substring(index, index + width).getBytes(UTF8);
            bytes.write(encoded, 0, encoded.length);
            index += width;
        }
        return new String(bytes.toByteArray(), UTF8);
    }
}
