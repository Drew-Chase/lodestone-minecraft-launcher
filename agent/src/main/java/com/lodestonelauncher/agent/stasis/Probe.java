package com.lodestonelauncher.agent.stasis;

import java.io.File;
import java.lang.instrument.ClassFileTransformer;
import java.security.ProtectionDomain;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Deque;
import java.util.List;
import java.util.function.LongConsumer;

import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;

/**
 * Spike diagnostics, not part of the cache: the wall-clock span and total time of a few calls in the asset pipeline,
 * so Phase 0 can say how much of a start those calls take. The probed methods come from the system property
 * {@code lodestone.stasis.probes} (sites separated by {@code ;}, each {@code owner|method|name}), or from the 1.20.1
 * Fabric defaults when it is not set. The totals are written beside the cache at exit as {@code probes.json}.
 *
 * <p>Like {@link TitleWatch}, the probed calls reach the agent only through system properties and JDK types.
 */
public final class Probe {
    /** The property that names the probed methods. */
    static final String PROPERTY = "lodestone.stasis.probes";

    /** One probed method: the runtime class and method, and the name the report uses. */
    static final class Site {
        final String owner;
        final String method;
        final String name;
        private final ThreadLocal<Deque<Long>> starts = new ThreadLocal<Deque<Long>>() {
            @Override
            protected Deque<Long> initialValue() {
                return new ArrayDeque<Long>();
            }
        };
        private long count;
        private long nanos;
        private long firstWall;
        private long lastWall;

        Site(String owner, String method, String name) {
            this.owner = owner;
            this.method = method;
            this.name = name;
        }

        synchronized void entered(long nanoTime) {
            count++;
            starts.get().push(nanoTime);
            long now = System.currentTimeMillis();
            if (firstWall == 0L) {
                firstWall = now;
            }
        }

        synchronized void left(long nanoTime) {
            Deque<Long> stack = starts.get();
            if (stack.isEmpty()) {
                return;
            }
            nanos += nanoTime - stack.pop();
            lastWall = System.currentTimeMillis();
        }
    }

    /** The probed methods when no property names them: the 1.20.1 Fabric runtime's intermediary names. */
    private static final String[] DEFAULT_SITES = {
        "net/minecraft/class_7766|method_45829|atlas.decode",
        "net/minecraft/class_7766|method_47663|atlas.stitch",
        "net/minecraft/class_1059|method_45848|atlas.upload",
        "net/minecraft/class_1088|method_45876|models.bake",
        "net/minecraft/class_1088|<init>|models.load",
    };

    static volatile Site[] SITES = parse(null);

    private static final String CONSUMER = "java/util/function/LongConsumer";
    private static final String KEY_PREFIX = "com.lodestonelauncher.stasis.probe.";

    private Probe() {
    }

    /** Reads the sites from a specification, or the defaults when it is null or empty. Malformed sites are skipped. */
    static Site[] parse(String specification) {
        List<String> parts = new ArrayList<String>();
        if (specification == null || specification.trim().isEmpty()) {
            for (String site : DEFAULT_SITES) {
                parts.add(site);
            }
        } else {
            for (String site : specification.split(";")) {
                parts.add(site.trim());
            }
        }
        List<Site> sites = new ArrayList<Site>();
        for (String part : parts) {
            String[] fields = part.split("\\|", -1);
            if (fields.length == 3 && !fields[0].trim().isEmpty() && !fields[1].trim().isEmpty()) {
                sites.add(new Site(fields[0].trim(), fields[1].trim(), fields[2].trim()));
            }
        }
        return sites.toArray(new Site[0]);
    }

    /** Reads the sites named by the property, then publishes the entry and exit hooks the probed methods will find. */
    static void install() {
        Site[] sites = parse(System.getProperty(PROPERTY));
        SITES = sites;
        for (int index = 0; index < sites.length; index++) {
            final Site site = sites[index];
            System.getProperties().put(enterKey(index), new LongConsumer() {
                @Override
                public void accept(long nanoTime) {
                    site.entered(nanoTime);
                }
            });
            System.getProperties().put(leaveKey(index), new LongConsumer() {
                @Override
                public void accept(long nanoTime) {
                    site.left(nanoTime);
                }
            });
        }
    }

    private static String enterKey(int index) {
        return KEY_PREFIX + index + ".enter";
    }

    private static String leaveKey(int index) {
        return KEY_PREFIX + index + ".leave";
    }

    /** Writes the totals as JSON. Times are milliseconds since the JVM started, so they line up with the title time. */
    static void write(File file, long jvmStart) {
        Site[] sites = SITES;
        StringBuilder json = new StringBuilder("{\"sites\":[");
        for (int index = 0; index < sites.length; index++) {
            Site site = sites[index];
            if (index > 0) {
                json.append(',');
            }
            long count;
            long nanos;
            long first;
            long last;
            synchronized (site) {
                count = site.count;
                nanos = site.nanos;
                first = site.firstWall;
                last = site.lastWall;
            }
            json.append("{\"name\":\"").append(site.name).append("\",\"owner\":\"").append(site.owner)
                    .append("\",\"method\":\"").append(site.method).append("\",\"count\":").append(count)
                    .append(",\"totalMillis\":").append(nanos / 1000000L)
                    .append(",\"firstMillis\":").append(count > 0 ? first - jvmStart : -1)
                    .append(",\"lastMillis\":").append(count > 0 ? last - jvmStart : -1).append('}');
        }
        json.append("]}\n");
        Stasis.write(file, json.toString());
    }

    /** Instruments the probed methods of the runtime's classes as they load. */
    static final class Transformer implements ClassFileTransformer {
        @Override
        public byte[] transform(ClassLoader loader, String className, Class<?> redefined, ProtectionDomain domain,
                                byte[] classFile) {
            if (className == null || !className.startsWith("net/")) {
                return null;
            }
            boolean wanted = false;
            for (Site site : SITES) {
                wanted |= site.owner.equals(className);
            }
            if (!wanted) {
                return null;
            }
            try {
                return instrument(classFile, className);
            } catch (Throwable unreadable) {
                return null;
            }
        }

        static byte[] instrument(byte[] classFile, final String className) {
            ClassReader reader = new ClassReader(classFile);
            ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
            final boolean[] changed = {false};
            reader.accept(new ClassVisitor(Opcodes.ASM9, writer) {
                @Override
                public MethodVisitor visitMethod(int access, final String name, String descriptor, String signature,
                                                 String[] exceptions) {
                    MethodVisitor visitor = super.visitMethod(access, name, descriptor, signature, exceptions);
                    if ((access & (Opcodes.ACC_ABSTRACT | Opcodes.ACC_NATIVE)) != 0) {
                        return visitor;
                    }
                    final int index = siteOf(className, name);
                    if (index < 0) {
                        return visitor;
                    }
                    changed[0] = true;
                    return new MethodVisitor(Opcodes.ASM9, visitor) {
                        @Override
                        public void visitCode() {
                            super.visitCode();
                            hook(this, enterKey(index));
                        }

                        @Override
                        public void visitInsn(int opcode) {
                            if (opcode >= Opcodes.IRETURN && opcode <= Opcodes.RETURN) {
                                hook(this, leaveKey(index));
                            }
                            super.visitInsn(opcode);
                        }
                    };
                }
            }, 0);
            return changed[0] ? writer.toByteArray() : null;
        }

        /** Emits {@code System.getProperties().get(key)} as a LongConsumer, given {@code System.nanoTime()}. */
        private static void hook(MethodVisitor visitor, String key) {
            visitor.visitMethodInsn(Opcodes.INVOKESTATIC, "java/lang/System", "getProperties",
                    "()Ljava/util/Properties;", false);
            visitor.visitLdcInsn(key);
            visitor.visitMethodInsn(Opcodes.INVOKEVIRTUAL, "java/util/Properties", "get",
                    "(Ljava/lang/Object;)Ljava/lang/Object;", false);
            visitor.visitTypeInsn(Opcodes.CHECKCAST, CONSUMER);
            visitor.visitMethodInsn(Opcodes.INVOKESTATIC, "java/lang/System", "nanoTime", "()J", false);
            visitor.visitMethodInsn(Opcodes.INVOKEINTERFACE, CONSUMER, "accept", "(J)V", true);
        }

        private static int siteOf(String className, String method) {
            Site[] sites = SITES;
            for (int index = 0; index < sites.length; index++) {
                if (sites[index].owner.equals(className) && sites[index].method.equals(method)) {
                    return index;
                }
            }
            return -1;
        }
    }
}
