package com.lodestonelauncher.agent;

import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * The JDK methods the agent watches, and the call each one gets at its start. A target names its method by name and
 * descriptor, or by a descriptor prefix where JDK versions differ in the rest. Classes a JDK does not have, such as the
 * Windows file system provider on Linux, are simply never seen.
 */
final class Targets {
    static final String HOOKS = "com/lodestonelauncher/agent/Hooks";

    /** The classes in {@code java.net.http}, which the agent changes only when that module can see the hooks. */
    static final String HTTP_CLIENT = "jdk/internal/net/http/HttpClientImpl";

    private Targets() {
    }

    /** Writes the call to make at the start of a matched method, whose argument types are {@code arguments}. */
    interface Advice {
        void emit(MethodVisitor visitor, boolean isStatic, Type[] arguments);
    }

    static final class Target {
        final String name;
        final String descriptorPrefix;
        final int arguments;
        final Advice advice;

        Target(String name, String descriptorPrefix, int arguments, Advice advice) {
            this.name = name;
            this.descriptorPrefix = descriptorPrefix;
            this.arguments = arguments;
            this.advice = advice;
        }

        boolean matches(String method, String descriptor) {
            if (!name.equals(method) || !descriptor.startsWith(descriptorPrefix)) {
                return false;
            }
            return arguments < 0 || Type.getArgumentTypes(descriptor).length == arguments;
        }
    }

    /** Every watched class, by internal name. {@code http} says whether the HTTP client may be changed. */
    static Map<String, List<Target>> all(boolean http) {
        Map<String, List<Target>> targets = new HashMap<String, List<Target>>();

        add(targets, "java/io/FileInputStream", new Target("<init>", "(Ljava/io/File;)V", -1,
                call("fileRead", "(Ljava/io/File;)V", 1)));
        add(targets, "java/io/FileOutputStream", new Target("<init>", "(Ljava/io/File;Z)V", -1,
                call("fileWrite", "(Ljava/io/File;)V", 1)));
        add(targets, "java/io/RandomAccessFile", new Target("<init>", "(Ljava/io/File;Ljava/lang/String;)V", -1,
                call("fileRandom", "(Ljava/io/File;Ljava/lang/String;)V", 1, 2)));
        add(targets, "java/io/File", new Target("delete", "()Z", -1, call("fileDelete", "(Ljava/io/File;)V", 0)));
        add(targets, "java/io/File", new Target("renameTo", "(Ljava/io/File;)Z", -1,
                call("fileRename", "(Ljava/io/File;Ljava/io/File;)V", 0, 1)));
        add(targets, "java/io/File", new Target("list", "()[Ljava/lang/String;", -1,
                call("fileList", "(Ljava/io/File;)V", 0)));
        add(targets, "java/io/File", new Target("listFiles", "()[Ljava/io/File;", -1,
                call("fileList", "(Ljava/io/File;)V", 0)));

        // Path-based IO. The Unix provider also serves macOS, whose own provider extends it.
        for (String provider : new String[] {"sun/nio/fs/UnixFileSystemProvider", "sun/nio/fs/WindowsFileSystemProvider"}) {
            add(targets, provider, new Target("newByteChannel", "(Ljava/nio/file/Path;Ljava/util/Set;", -1, nio("open", 1, 2)));
            add(targets, provider, new Target("newFileChannel", "(Ljava/nio/file/Path;Ljava/util/Set;", -1, nio("open", 1, 2)));
            add(targets, provider, new Target("newDirectoryStream", "(Ljava/nio/file/Path;", -1, nio("list", 1, -1)));
            add(targets, provider, new Target("implDelete", "(Ljava/nio/file/Path;Z)", -1, nio("delete", 1, -1)));
            add(targets, provider, new Target("copy", "(Ljava/nio/file/Path;Ljava/nio/file/Path;", -1, nio("copy", 1, 2)));
            add(targets, provider, new Target("move", "(Ljava/nio/file/Path;Ljava/nio/file/Path;", -1, nio("move", 1, 2)));
        }

        add(targets, "java/net/URL", new Target("openConnection", "(", -1, call("url", "(Ljava/net/URL;)V", 0)));
        add(targets, "java/net/Socket", new Target("connect", "(Ljava/net/SocketAddress;I)V", -1,
                call("connect", "(Ljava/net/SocketAddress;)V", 1)));
        add(targets, "sun/nio/ch/SocketChannelImpl", new Target("connect", "(Ljava/net/SocketAddress;)Z", -1,
                call("connect", "(Ljava/net/SocketAddress;)V", 1)));
        add(targets, "java/net/InetAddress", new Target("getAllByName", "(Ljava/lang/String;)", 1,
                call("resolve", "(Ljava/lang/String;)V", 0)));
        if (http) {
            // The four-argument form is the one every send and sendAsync goes through, so each request counts once.
            add(targets, HTTP_CLIENT, new Target("sendAsync", "(Ljava/net/http/HttpRequest;", 4,
                    call("http", "(Ljava/lang/Object;)V", 1)));
        }

        add(targets, "java/lang/ProcessBuilder", new Target("start", "()Ljava/lang/Process;", -1,
                call("process", "(Ljava/lang/ProcessBuilder;)V", 0)));
        add(targets, "java/lang/System", new Target("load", "(Ljava/lang/String;)V", -1, nativeLoad(true)));
        add(targets, "java/lang/System", new Target("loadLibrary", "(Ljava/lang/String;)V", -1, nativeLoad(false)));
        add(targets, "java/net/URLClassLoader", new Target("<init>", "(", -1, urlArray()));
        return targets;
    }

    private static void add(Map<String, List<Target>> targets, String owner, Target target) {
        List<Target> list = targets.get(owner);
        if (list == null) {
            list = new ArrayList<Target>();
            targets.put(owner, list);
        }
        list.add(target);
    }

    /** A call to {@code Hooks.method} with the given locals. Slot 0 is {@code this} in an instance method. */
    private static Advice call(final String method, final String descriptor, final int... slots) {
        return new Advice() {
            @Override
            public void emit(MethodVisitor visitor, boolean isStatic, Type[] arguments) {
                for (int slot : slots) {
                    visitor.visitVarInsn(Opcodes.ALOAD, slot);
                }
                visitor.visitMethodInsn(Opcodes.INVOKESTATIC, HOOKS, method, descriptor, false);
            }
        };
    }

    /** {@code Hooks.nio(kind, first, second)}, with null for a missing second argument. */
    private static Advice nio(final String kind, final int first, final int second) {
        return new Advice() {
            @Override
            public void emit(MethodVisitor visitor, boolean isStatic, Type[] arguments) {
                visitor.visitLdcInsn(kind);
                visitor.visitVarInsn(Opcodes.ALOAD, first);
                if (second < 0) {
                    visitor.visitInsn(Opcodes.ACONST_NULL);
                } else {
                    visitor.visitVarInsn(Opcodes.ALOAD, second);
                }
                visitor.visitMethodInsn(Opcodes.INVOKESTATIC, HOOKS, "nio",
                        "(Ljava/lang/String;Ljava/lang/Object;Ljava/lang/Object;)V", false);
            }
        };
    }

    private static Advice nativeLoad(final boolean path) {
        return new Advice() {
            @Override
            public void emit(MethodVisitor visitor, boolean isStatic, Type[] arguments) {
                visitor.visitVarInsn(Opcodes.ALOAD, 0);
                visitor.visitInsn(path ? Opcodes.ICONST_1 : Opcodes.ICONST_0);
                visitor.visitMethodInsn(Opcodes.INVOKESTATIC, HOOKS, "nativeLoad", "(Ljava/lang/String;Z)V", false);
            }
        };
    }

    /** A class loader constructor: the hook gets its {@code URL[]} argument, wherever the constructor has it. */
    private static Advice urlArray() {
        return new Advice() {
            @Override
            public void emit(MethodVisitor visitor, boolean isStatic, Type[] arguments) {
                int slot = isStatic ? 0 : 1;
                for (Type argument : arguments) {
                    if ("[Ljava/net/URL;".equals(argument.getDescriptor())) {
                        visitor.visitVarInsn(Opcodes.ALOAD, slot);
                        visitor.visitMethodInsn(Opcodes.INVOKESTATIC, HOOKS, "classLoader", "([Ljava/net/URL;)V", false);
                        return;
                    }
                    slot += argument.getSize();
                }
            }
        };
    }
}
