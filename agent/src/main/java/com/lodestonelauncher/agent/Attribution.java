package com.lodestonelauncher.agent;

import java.lang.reflect.Method;
import java.net.URL;
import java.security.CodeSource;
import java.security.ProtectionDomain;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Iterator;
import java.util.List;
import java.util.function.Function;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.stream.Stream;

/**
 * Which mods are on the current thread's stack. A class is a mod's when its code source sits in one of the mod
 * folders the launcher named. Minecraft, the loaders and the libraries live in the launcher's shared folders, and the
 * JDK has no code source, so neither is ever counted. The answer for each class is kept in a {@link ClassValue}.
 *
 * <p>Mixin code is merged into Minecraft's classes, so its frames carry Minecraft's code source. Fabric's Mixin names a
 * handler {@code handler$zza000$modid$name}, and on Java 9 and newer a frame with such a name counts as that mod, as
 * {@code mixin:modid}. Java 8's stack gives no method names cheaply, so there Mixin frames go unseen.
 */
final class Attribution {
    /** The most distinct sources kept for one access: the mod that made it, then the mods that called into it. */
    static final int MAX_SOURCES = 4;

    private static final Pattern MIXIN = Pattern.compile("^[a-zA-Z]+\\$[0-9a-z]{6}\\$([a-z][a-z0-9_]*(?:[-.][a-z0-9_]+)*)\\$");
    private static final String[] NONE = new String[0];

    private static volatile String[] roots = NONE;

    private static final ClassValue<String> SOURCES = new ClassValue<String>() {
        @Override
        protected String computeValue(Class<?> type) {
            return sourceOf(type);
        }
    };

    private static Walker walker;

    private Attribution() {
    }

    static void init(String[] modRoots) {
        roots = modRoots.clone();
        walker = StackWalkerWalker.create();
        if (walker == null) {
            walker = new ContextWalker();
        }
    }

    /**
     * The mods on the current stack, innermost first, with no repeats. Empty when no mod is on it. With {@code direct},
     * also empty when the hooked method's caller is the JDK itself: the JDK loads its own libraries on a caller's behalf
     * (a socket option, a font), and those are not the caller's doing.
     */
    static String[] sources(boolean direct) {
        Walker current = walker;
        if (current == null) {
            return NONE;
        }
        List<String> found = current.walk(direct);
        return found.isEmpty() ? NONE : found.toArray(new String[0]);
    }

    /** The mod location of {@code type}, or an empty string when it is not a mod's. */
    static String sourceOf(Class<?> type) {
        try {
            if (type.getClassLoader() == null) {
                return "";
            }
            ProtectionDomain domain = type.getProtectionDomain();
            CodeSource source = domain == null ? null : domain.getCodeSource();
            URL location = source == null ? null : source.getLocation();
            if (location == null) {
                return "";
            }
            String decoded = Locations.decode(location.toString());
            return Locations.inside(decoded, roots) ? decoded : "";
        } catch (Throwable ignored) {
            return "";
        }
    }

    /** The mod id a Mixin handler's name carries, or null. */
    static String mixinMod(String method) {
        if (method == null || method.indexOf('$') < 0) {
            return null;
        }
        Matcher matcher = MIXIN.matcher(method);
        return matcher.find() ? matcher.group(1) : null;
    }

    static void add(List<String> found, String source) {
        if (!source.isEmpty() && found.size() < MAX_SOURCES && !found.contains(source)) {
            found.add(source);
        }
    }

    private static boolean minecraft(String className) {
        return className.startsWith("net.minecraft.") || className.startsWith("com.mojang.");
    }

    /** True for the JDK's own classes: those of the boot and platform loaders. */
    static boolean jdk(Class<?> type) {
        ClassLoader loader = type.getClassLoader();
        return loader == null || loader == PLATFORM;
    }

    private static final ClassLoader PLATFORM = platformLoader();

    private static ClassLoader platformLoader() {
        try {
            return (ClassLoader) ClassLoader.class.getMethod("getPlatformClassLoader").invoke(null);
        } catch (Throwable java8) {
            ClassLoader system = ClassLoader.getSystemClassLoader();
            return system == null ? null : system.getParent();
        }
    }

    private interface Walker {
        List<String> walk(boolean direct);
    }

    /** Java 9 and newer: {@code StackWalker}, reached by reflection since the agent is compiled for Java 8. */
    private static final class StackWalkerWalker implements Walker {
        private final Object stackWalker;
        private final Method walk;
        private final Method declaringClass;
        private final Method methodName;

        private StackWalkerWalker(Object stackWalker, Method walk, Method declaringClass, Method methodName) {
            this.stackWalker = stackWalker;
            this.walk = walk;
            this.declaringClass = declaringClass;
            this.methodName = methodName;
        }

        @SuppressWarnings({"unchecked", "rawtypes"})
        static Walker create() {
            try {
                Class<?> walkerClass = Class.forName("java.lang.StackWalker");
                Class<? extends Enum> option = (Class<? extends Enum>) Class.forName("java.lang.StackWalker$Option");
                Object retain = Enum.valueOf(option, "RETAIN_CLASS_REFERENCE");
                Object instance = walkerClass.getMethod("getInstance", java.util.Set.class)
                        .invoke(null, Collections.singleton(retain));
                Method walk = walkerClass.getMethod("walk", Function.class);
                Class<?> frame = Class.forName("java.lang.StackWalker$StackFrame");
                return new StackWalkerWalker(instance, walk, frame.getMethod("getDeclaringClass"),
                        frame.getMethod("getMethodName"));
            } catch (Throwable unavailable) {
                return null;
            }
        }

        @Override
        @SuppressWarnings("unchecked")
        public List<String> walk(final boolean direct) {
            final List<String> found = new ArrayList<String>(2);
            Function<Stream<Object>, Object> visit = new Function<Stream<Object>, Object>() {
                @Override
                public Object apply(Stream<Object> frames) {
                    Iterator<Object> iterator = frames.iterator();
                    boolean caller = direct;
                    while (iterator.hasNext() && found.size() < MAX_SOURCES) {
                        Object frame = iterator.next();
                        if (caller) {
                            Class<?> type = classOf(frame);
                            if (type == null || hookFrame(type)) {
                                continue;
                            }
                            caller = false;
                            if (jdk(type)) {
                                return null;
                            }
                        }
                        visitFrame(frame, found);
                    }
                    return null;
                }
            };
            try {
                walk.invoke(stackWalker, visit);
            } catch (Throwable ignored) {
                // A stack that cannot be walked names no mod.
            }
            return found;
        }

        private Class<?> classOf(Object frame) {
            try {
                return (Class<?>) declaringClass.invoke(frame);
            } catch (Throwable ignored) {
                return null;
            }
        }

        /** Adds the frame's mod, if it has one. */
        private void visitFrame(Object frame, List<String> found) {
            try {
                Class<?> type = (Class<?>) declaringClass.invoke(frame);
                String source = SOURCES.get(type);
                if (!source.isEmpty()) {
                    add(found, source);
                } else if (!jdk(type) && minecraft(type.getName())) {
                    String mod = mixinMod((String) methodName.invoke(frame));
                    if (mod != null) {
                        add(found, "mixin:" + mod);
                    }
                }
            } catch (Throwable ignored) {
                // One unreadable frame does not stop the walk.
            }
        }
    }

    /** The agent's own frames and the method a direct-caller check is about, which come before its caller. */
    static boolean hookFrame(Class<?> type) {
        String name = type.getName();
        return name.startsWith("com.lodestonelauncher.agent.") || "java.lang.System".equals(name)
                || "java.lang.Runtime".equals(name);
    }

    /** Java 8: the class context a security manager sees, which needs no manager installed. */
    private static final class ContextWalker extends SecurityManager implements Walker {
        @Override
        public List<String> walk(boolean direct) {
            List<String> found = new ArrayList<String>(2);
            boolean caller = direct;
            Class<?>[] context = getClassContext();
            if (context == null) {
                return found;
            }
            for (Class<?> type : context) {
                if (found.size() >= MAX_SOURCES) {
                    break;
                }
                if (caller) {
                    if (hookFrame(type)) {
                        continue;
                    }
                    caller = false;
                    if (jdk(type)) {
                        return found;
                    }
                }
                add(found, SOURCES.get(type));
            }
            return found;
        }
    }
}
