package com.lodestonelauncher.agent;

import java.io.File;
import java.lang.reflect.Method;
import java.net.InetSocketAddress;
import java.net.SocketAddress;
import java.net.URI;
import java.net.URL;
import java.nio.file.Path;
import java.util.Collection;
import java.util.List;

/**
 * The calls the agent puts at the start of the JDK methods it watches (see {@link Targets}). They run inside the JDK's
 * own code, so each one catches everything and returns: a hook must never change what the method does.
 */
public final class Hooks {
    static final String FILE = "file";
    static final String NETWORK = "network";
    static final String PROCESS = "process";
    static final String NATIVE = "native";
    static final String CODE = "code";

    /** The longest command line or address kept. */
    private static final int MAX_TARGET = 2048;

    private Hooks() {
    }

    public static void fileRead(File file) {
        file(file, "read");
    }

    public static void fileWrite(File file) {
        file(file, "write");
    }

    public static void fileRandom(File file, String mode) {
        file(file, mode != null && mode.indexOf('w') >= 0 ? "write" : "read");
    }

    public static void fileDelete(File file) {
        file(file, "delete");
    }

    public static void fileList(File file) {
        file(file, "list");
    }

    public static void fileRename(File from, File to) {
        if (!Recorder.enter()) {
            Recorder.exit();
            return;
        }
        try {
            Recorder.record(FILE, "move", path(from), false);
            Recorder.record(FILE, "write", path(to), false);
        } catch (Throwable ignored) {
            // See the class comment.
        } finally {
            Recorder.exit();
        }
    }

    /**
     * A file system provider method: {@code method} is {@code open}, {@code list}, {@code delete}, {@code copy} or
     * {@code move}. For {@code open}, {@code second} is the set of open options; for a copy or move it is the target.
     */
    public static void nio(String method, Object first, Object second) {
        if (!Recorder.enter()) {
            Recorder.exit();
            return;
        }
        try {
            String path = path(first);
            if ("open".equals(method)) {
                Recorder.record(FILE, writes(second) ? "write" : "read", path, false);
            } else if ("copy".equals(method)) {
                Recorder.record(FILE, "read", path, false);
                Recorder.record(FILE, "write", path(second), false);
            } else if ("move".equals(method)) {
                Recorder.record(FILE, "move", path, false);
                Recorder.record(FILE, "write", path(second), false);
            } else {
                Recorder.record(FILE, method, path, false);
            }
        } catch (Throwable ignored) {
            // See the class comment.
        } finally {
            Recorder.exit();
        }
    }

    public static void url(URL url) {
        if (!Recorder.enter()) {
            Recorder.exit();
            return;
        }
        try {
            if (url != null) {
                String protocol = url.getProtocol();
                // Only network protocols count. Class and resource loading opens jar:, file: and jrt: addresses all the time, and
                // mod loaders add their own (Forge's union:, for one), none of which leave the computer.
                if (network(protocol)) {
                    Recorder.record(NETWORK, "request", address(url.toExternalForm()), false);
                }
            }
        } catch (Throwable ignored) {
            // See the class comment.
        } finally {
            Recorder.exit();
        }
    }

    public static void http(Object request) {
        if (!Recorder.enter()) {
            Recorder.exit();
            return;
        }
        try {
            Object uri = uriOf(request);
            if (uri instanceof URI) {
                Recorder.record(NETWORK, "request", address(uri.toString()), false);
            }
        } catch (Throwable ignored) {
            // See the class comment.
        } finally {
            Recorder.exit();
        }
    }

    public static void connect(SocketAddress address) {
        if (!Recorder.enter()) {
            Recorder.exit();
            return;
        }
        try {
            if (address instanceof InetSocketAddress) {
                InetSocketAddress inet = (InetSocketAddress) address;
                String host = inet.getHostString();
                String shown = host.indexOf(':') >= 0 ? "[" + host + "]" : host;
                Recorder.record(NETWORK, "connect", shown + ":" + inet.getPort(), false);
            }
        } catch (Throwable ignored) {
            // See the class comment.
        } finally {
            Recorder.exit();
        }
    }

    public static void resolve(String host) {
        if (!Recorder.enter()) {
            Recorder.exit();
            return;
        }
        try {
            if (host != null && !host.isEmpty()) {
                Recorder.record(NETWORK, "resolve", host, false);
            }
        } catch (Throwable ignored) {
            // See the class comment.
        } finally {
            Recorder.exit();
        }
    }

    public static void process(ProcessBuilder builder) {
        if (!Recorder.enter()) {
            Recorder.exit();
            return;
        }
        try {
            List<String> command = builder.command();
            StringBuilder line = new StringBuilder();
            for (String part : command) {
                if (line.length() > 0) {
                    line.append(' ');
                }
                line.append(part.indexOf(' ') >= 0 ? "\"" + part + "\"" : part);
            }
            Recorder.record(PROCESS, "start", clip(line.toString()), false);
        } catch (Throwable ignored) {
            // See the class comment.
        } finally {
            Recorder.exit();
        }
    }

    public static void nativeLoad(String name, boolean path) {
        if (!Recorder.enter()) {
            Recorder.exit();
            return;
        }
        try {
            if (name != null) {
                Recorder.record(NATIVE, "load", path ? name : "lib:" + name, true);
            }
        } catch (Throwable ignored) {
            // See the class comment.
        } finally {
            Recorder.exit();
        }
    }

    /** A class loader over {@code urls}. Only remote addresses are kept: loading code from the network. */
    public static void classLoader(URL[] urls) {
        if (!Recorder.enter()) {
            Recorder.exit();
            return;
        }
        try {
            if (urls != null) {
                for (URL url : urls) {
                    String protocol = url == null ? "" : url.getProtocol();
                    if ("http".equals(protocol) || "https".equals(protocol) || "ftp".equals(protocol)) {
                        Recorder.record(CODE, "load", address(url.toExternalForm()), false);
                    }
                }
            }
        } catch (Throwable ignored) {
            // See the class comment.
        } finally {
            Recorder.exit();
        }
    }

    /** True for the protocols that reach the network. */
    static boolean network(String protocol) {
        return "http".equals(protocol) || "https".equals(protocol) || "ftp".equals(protocol) || "ws".equals(protocol)
                || "wss".equals(protocol);
    }

    private static void file(File file, String operation) {
        if (!Recorder.enter()) {
            Recorder.exit();
            return;
        }
        try {
            Recorder.record(FILE, operation, path(file), false);
        } catch (Throwable ignored) {
            // See the class comment.
        } finally {
            Recorder.exit();
        }
    }

    static String path(Object value) {
        if (value instanceof File) {
            return ((File) value).getAbsolutePath();
        }
        if (value instanceof Path) {
            return ((Path) value).toAbsolutePath().toString();
        }
        return value == null ? null : value.toString();
    }

    /** True when a set of open options asks to write. Options are compared by name, so any provider's enum fits. */
    static boolean writes(Object options) {
        if (!(options instanceof Collection)) {
            return false;
        }
        for (Object option : (Collection<?>) options) {
            String name = String.valueOf(option);
            if ("WRITE".equals(name) || "APPEND".equals(name) || "CREATE".equals(name) || "CREATE_NEW".equals(name)
                    || "DELETE_ON_CLOSE".equals(name)) {
                return true;
            }
        }
        return false;
    }

    /**
     * An address with its user name, password, query and fragment taken out, since those can carry tokens. A query is
     * shown as {@code ?…}, so a reader still sees that one was sent.
     */
    static String address(String text) {
        String address = text;
        int hash = address.indexOf('#');
        if (hash >= 0) {
            address = address.substring(0, hash);
        }
        int query = address.indexOf('?');
        boolean hadQuery = query >= 0;
        if (hadQuery) {
            address = address.substring(0, query);
        }
        int scheme = address.indexOf("://");
        if (scheme >= 0) {
            int start = scheme + 3;
            int slash = address.indexOf('/', start);
            int end = slash < 0 ? address.length() : slash;
            int at = address.lastIndexOf('@', end - 1);
            if (at >= start) {
                address = address.substring(0, start) + address.substring(at + 1);
            }
        }
        return clip(hadQuery ? address + "?…" : address);
    }

    private static String clip(String text) {
        return text.length() <= MAX_TARGET ? text : text.substring(0, MAX_TARGET) + "…";
    }

    private static volatile Method uri;

    /** {@code HttpRequest.uri()}, found on the public class so the module system allows the call. */
    private static Object uriOf(Object request) throws Exception {
        if (request == null) {
            return null;
        }
        Method method = uri;
        if (method == null) {
            for (Class<?> type = request.getClass(); type != null; type = type.getSuperclass()) {
                if ("java.net.http.HttpRequest".equals(type.getName())) {
                    method = type.getMethod("uri");
                    uri = method;
                    break;
                }
            }
        }
        return method == null ? null : method.invoke(request);
    }
}
