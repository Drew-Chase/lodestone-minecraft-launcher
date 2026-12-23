package com.lodestonelauncher.agent.stasis;

import java.lang.instrument.ClassFileTransformer;
import java.security.ProtectionDomain;
import java.util.function.LongConsumer;

import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/**
 * Notices the title screen. Its class is found by two constants it alone carries together, and each of its methods is
 * given a call that stamps the clock at the start, so every frame the title screen draws records the time. An exit that
 * follows a stamp within {@link #MENU_WINDOW_MILLIS} is a quit from the main menu, whichever button or window close
 * caused it.
 *
 * <p>The game's own classes never name a class of the agent. Fabric refuses to load one from the game's loader, so the
 * stamp is reached through the JVM's system properties: the agent keeps a {@link Stamp} there, under {@link #PROPERTY},
 * and the instrumented call only uses JDK types ({@link LongConsumer} is the JDK's).
 */
public final class TitleWatch {
    /**
     * Constants that the title screen has, one set per layout: 1.20.1 holds the copyright line's text, and 26.1 holds its
     * translation key. The menu's quit key alone is shared with the pause menu.
     */
    static final String[][] MARKER_SETS = {
        {"menu.quit", "Copyright Mojang"},
        {"menu.quit", "title.credits"},
    };

    /** How recent the last title-screen frame must be for an exit to count as a quit from the main menu. */
    static final long MENU_WINDOW_MILLIS = 1000L;

    /** The system property the stamp is published under. */
    public static final String PROPERTY = "com.lodestonelauncher.stasis.title";

    private static final String CONSUMER = "java/util/function/LongConsumer";

    private TitleWatch() {
    }

    /** The clock the title screen stamps: when the first frame came, and when the latest did. */
    public static final class Stamp implements LongConsumer {
        private volatile long firstSeen;
        private volatile long lastSeen;

        /** Called from the title screen's methods, once per call, with the current time in milliseconds. */
        @Override
        public void accept(long now) {
            if (firstSeen == 0L) {
                firstSeen = now;
            }
            lastSeen = now;
        }

        /** Epoch milliseconds of the first title-screen call, or 0 before one. */
        public long firstSeen() {
            return firstSeen;
        }

        /** Epoch milliseconds of the latest title-screen call, or 0 before one. */
        public long lastSeen() {
            return lastSeen;
        }
    }

    /** Creates a stamp and publishes it, so the instrumented title screen finds it. Replaces any earlier one. */
    static Stamp install() {
        Stamp stamp = new Stamp();
        System.getProperties().put(PROPERTY, stamp);
        return stamp;
    }

    /** True when the class file is the title screen's. */
    static boolean isTitleScreen(byte[] classFile) {
        for (String[] markers : MARKER_SETS) {
            if (Markers.containsAll(classFile, markers)) {
                return true;
            }
        }
        return false;
    }

    /**
     * True for a frame method: an instance method that draws a screen, taking a graphics object, the mouse position and
     * the partial tick, as every version's {@code render} does. The shape is the same whatever the mapping names the types.
     */
    static boolean isFrame(String descriptor) {
        return descriptor.startsWith("(L") && descriptor.endsWith(";IIF)V");
    }

    /** True when an exit at {@code now} follows a title-screen call within the window: a quit from the main menu. */
    static boolean quitFromMenu(long now, long lastSeenMillis) {
        return lastSeenMillis != 0L && now >= lastSeenMillis && now - lastSeenMillis <= MENU_WINDOW_MILLIS;
    }

    /**
     * Adds the call to the frame methods of a title-screen class: the instance methods that draw the screen (see
     * {@link #isFrame}). Other methods are not stamped. Some of the screen's other instance methods, and its static
     * preload, run while the game is still loading, so only a draw means the screen is on show. Returns null when
     * nothing changed.
     */
    static byte[] instrument(byte[] classFile) {
        ClassReader reader = new ClassReader(classFile);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        final boolean[] changed = {false};
        reader.accept(new ClassVisitor(Opcodes.ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String descriptor, String signature,
                                             String[] exceptions) {
                MethodVisitor visitor = super.visitMethod(access, name, descriptor, signature, exceptions);
                if ((access & (Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE | Opcodes.ACC_STATIC)) != 0
                        || "<init>".equals(name) || "<clinit>".equals(name) || !isFrame(descriptor)) {
                    return visitor;
                }
                changed[0] = true;
                return new MethodVisitor(Opcodes.ASM9, visitor) {
                    @Override
                    public void visitCode() {
                        super.visitCode();
                        stamp(this);
                    }
                };
            }
        }, 0);
        return changed[0] ? writer.toByteArray() : null;
    }

    /**
     * Emits {@code System.getProperties().get(PROPERTY)} as a {@link LongConsumer}, then {@code accept(currentTimeMillis)}.
     * The stack is empty again afterwards, so the class's frames stay valid.
     */
    static void stamp(MethodVisitor visitor) {
        visitor.visitMethodInsn(Opcodes.INVOKESTATIC, "java/lang/System", "getProperties",
                "()Ljava/util/Properties;", false);
        visitor.visitLdcInsn(PROPERTY);
        visitor.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/util/Properties", "get",
                "(Ljava/lang/Object;)Ljava/lang/Object;", false);
        visitor.visitTypeInsn(Opcodes.CHECKCAST, CONSUMER);
        visitor.visitMethodInsn(Opcodes.INVOKESTATIC, "java/lang/System", "currentTimeMillis", "()J", false);
        visitor.visitMethodInsn(Opcodes.INVOKEINTERFACE, CONSUMER, "accept", "(J)V", true);
    }

    /** Instruments the title screen as its class loads. Every other class passes through untouched. */
    static final class Transformer implements ClassFileTransformer {
        /** Set when the title screen was found but could not be instrumented. */
        volatile String failure;

        @Override
        public byte[] transform(ClassLoader loader, String className, Class<?> redefined, ProtectionDomain domain,
                                byte[] classFile) {
            if (className == null || classFile == null || skip(className) || !isTitleScreen(classFile)) {
                return null;
            }
            try {
                return instrument(classFile);
            } catch (Throwable unreadable) {
                // The game starts without Stasis's clock for this screen; the launch itself is never failed.
                failure = className + ": " + unreadable;
                return null;
            }
        }

        /** Library and JDK classes never hold the title screen, so they are not scanned. */
        static boolean skip(String className) {
            return className.startsWith("java/") || className.startsWith("jdk/") || className.startsWith("sun/")
                    || className.startsWith("com/sun/") || className.startsWith("org/lwjgl/")
                    || className.startsWith("com/lodestonelauncher/");
        }
    }
}
