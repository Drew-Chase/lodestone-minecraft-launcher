package com.lodestonelauncher.agent.stasis;

import java.io.ByteArrayInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.util.HashSet;
import java.util.Set;

/**
 * Finds marker strings in a class file's constant pool, without parsing the rest of the class. Minecraft keeps its log
 * messages and translation keys as string constants, and those survive obfuscation, so a class is recognised by them
 * on every loader and mapping. A marker matches a constant that contains it, so {@code Copyright Mojang} finds the
 * title screen's {@code Copyright Mojang AB. Do not distribute!}.
 */
final class Markers {
    private Markers() {
    }

    /** Returns the subset of {@code markers} that some UTF-8 constant of the class contains. Malformed input yields none. */
    static Set<String> in(byte[] classFile, String... markers) {
        Set<String> found = new HashSet<String>();
        if (classFile == null || markers.length == 0) {
            return found;
        }
        try {
            DataInputStream in = new DataInputStream(new ByteArrayInputStream(classFile));
            if (in.readInt() != 0xCAFEBABE) {
                return found;
            }
            in.readUnsignedShort();
            in.readUnsignedShort();
            int count = in.readUnsignedShort();
            for (int index = 1; index < count; index++) {
                int tag = in.readUnsignedByte();
                switch (tag) {
                    case 1: // Utf8
                        note(in.readUTF(), markers, found);
                        break;
                    case 3: case 4: // Integer, Float
                    case 9: case 10: case 11: case 12: case 17: case 18: // refs, NameAndType, Dynamic, InvokeDynamic
                        in.readInt();
                        break;
                    case 5: case 6: // Long, Double: two constant pool slots
                        in.readLong();
                        index++;
                        break;
                    case 7: case 8: case 16: case 19: case 20: // Class, String, MethodType, Module, Package
                        in.readUnsignedShort();
                        break;
                    case 15: // MethodHandle
                        in.readUnsignedByte();
                        in.readUnsignedShort();
                        break;
                    default:
                        return found;
                }
            }
        } catch (IOException truncated) {
            // A class the scan cannot read is simply not a match.
        }
        return found;
    }

    /** True when the class contains every one of {@code markers}, each in some constant. */
    static boolean containsAll(byte[] classFile, String... markers) {
        return in(classFile, markers).size() == markers.length;
    }

    private static void note(String constant, String[] markers, Set<String> found) {
        for (String marker : markers) {
            if (constant.contains(marker)) {
                found.add(marker);
            }
        }
    }
}
