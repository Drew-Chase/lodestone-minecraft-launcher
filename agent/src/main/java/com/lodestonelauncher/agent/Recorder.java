package com.lodestonelauncher.agent;

import java.io.BufferedWriter;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStreamWriter;
import java.io.Writer;
import java.nio.charset.Charset;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Counts each distinct access (its mods, kind, operation and target) and appends the ones that changed to the output
 * file, one JSON object a line, every few seconds and once more as the JVM exits. A later line for the same access holds
 * its running totals, so the reader keeps the last line it sees for each.
 *
 * <p>The thread that writes, and any thread inside a hook, is marked busy, so the agent's own file and stack work is
 * never recorded and a hook never runs inside itself.
 */
final class Recorder {
    private static final ThreadLocal<int[]> DEPTH = new ThreadLocal<int[]>() {
        @Override
        protected int[] initialValue() {
            return new int[1];
        }
    };
    private static final ConcurrentHashMap<String, Entry> ENTRIES = new ConcurrentHashMap<String, Entry>();
    private static final ConcurrentLinkedQueue<String> STATUS = new ConcurrentLinkedQueue<String>();
    private static final AtomicLong DROPPED = new AtomicLong();

    private static volatile boolean ready;
    private static int cap = 50000;
    private static Writer out;
    private static long droppedWritten;

    private Recorder() {
    }

    static final class Entry {
        final String[] sources;
        final String kind;
        final String operation;
        final String target;
        final long first;
        final AtomicLong count = new AtomicLong();
        volatile long last;
        volatile boolean dirty;

        Entry(String[] sources, String kind, String operation, String target, long first) {
            this.sources = sources;
            this.kind = kind;
            this.operation = operation;
            this.target = target;
            this.first = first;
        }
    }

    /** Opens the output and starts the writer. Hooks record nothing until {@link #begin} is called. */
    static void start(Config config) throws IOException {
        cap = config.cap;
        File parent = config.output.getAbsoluteFile().getParentFile();
        if (parent != null && !parent.isDirectory() && !parent.mkdirs()) {
            throw new IOException("cannot create " + parent);
        }
        out = new BufferedWriter(new OutputStreamWriter(new FileOutputStream(config.output, true), Charset.forName("UTF-8")));
        final long interval = config.flushMillis;
        Thread writer = new Thread(new Runnable() {
            @Override
            public void run() {
                enter();
                while (true) {
                    try {
                        Thread.sleep(interval);
                    } catch (InterruptedException stop) {
                        return;
                    }
                    flush();
                }
            }
        }, "lodestone-activity");
        writer.setDaemon(true);
        writer.start();
        Runtime.getRuntime().addShutdownHook(new Thread(new Runnable() {
            @Override
            public void run() {
                enter();
                ready = false;
                flush();
            }
        }, "lodestone-activity-exit"));
    }

    static void begin() {
        ready = true;
    }

    private static final String[] JDK_FOLDERS = jdkFolders();

    /** The Java home, and the real folder of its settings, which some systems keep elsewhere (/etc on Arch). */
    private static String[] jdkFolders() {
        String home = System.getProperty("java.home", "");
        if (home.isEmpty()) {
            return new String[0];
        }
        File folder = new File(home).getAbsoluteFile();
        String conf;
        try {
            conf = new File(folder, "conf").getCanonicalPath();
        } catch (IOException unreadable) {
            conf = new File(folder, "conf").getAbsolutePath();
        }
        return new String[] {folder.getPath() + File.separator, conf + File.separator};
    }

    static boolean jdkFile(String path) {
        for (String folder : JDK_FOLDERS) {
            if (path.startsWith(folder)) {
                return true;
            }
        }
        return false;
    }

    /** True when the current thread may record: the agent is ready and the thread is not already inside a hook. */
    static boolean enter() {
        int[] depth = DEPTH.get();
        depth[0]++;
        return ready && depth[0] == 1;
    }

    static void exit() {
        DEPTH.get()[0]--;
    }

    /**
     * Notes one access by the mods on the current stack. Accesses no mod made are not kept, and neither are the JDK's
     * reads of its own files, which it makes lazily on behalf of whichever code first needs them. {@code direct} asks
     * that the hooked method's own caller be outside the JDK (see {@link Attribution#sources}).
     */
    static void record(String kind, String operation, String target, boolean direct) {
        if (target == null || Hooks.FILE.equals(kind) && jdkFile(target)) {
            return;
        }
        String[] sources = Attribution.sources(direct);
        if (sources.length == 0) {
            return;
        }
        StringBuilder key = new StringBuilder(target.length() + 64);
        for (String source : sources) {
            key.append(source).append('\u0001');
        }
        key.append(kind).append('\u0001').append(operation).append('\u0001').append(target);
        String text = key.toString();
        long now = System.currentTimeMillis();
        Entry entry = ENTRIES.get(text);
        if (entry == null) {
            if (ENTRIES.size() >= cap) {
                DROPPED.incrementAndGet();
                return;
            }
            Entry created = new Entry(sources, kind, operation, target, now);
            entry = ENTRIES.putIfAbsent(text, created);
            if (entry == null) {
                entry = created;
            }
        }
        entry.count.incrementAndGet();
        entry.last = now;
        entry.dirty = true;
    }

    /** Queues a line about the agent itself, such as a class it could not change. */
    static void status(String name, String detail) {
        STATUS.add("{\"status\":" + Json.string(name) + ",\"detail\":" + Json.string(detail)
                + ",\"at\":" + System.currentTimeMillis() + "}");
    }

    static synchronized void flush() {
        Writer writer = out;
        if (writer == null) {
            return;
        }
        try {
            String line;
            while ((line = STATUS.poll()) != null) {
                writer.write(line);
                writer.write('\n');
            }
            for (Entry entry : ENTRIES.values()) {
                if (!entry.dirty) {
                    continue;
                }
                entry.dirty = false;
                writer.write(line(entry));
                writer.write('\n');
            }
            long dropped = DROPPED.get();
            if (dropped != droppedWritten) {
                droppedWritten = dropped;
                writer.write("{\"status\":\"dropped\",\"detail\":\"" + dropped + "\",\"at\":" + System.currentTimeMillis() + "}\n");
            }
            writer.flush();
        } catch (IOException ignored) {
            // A full or vanished disk loses the log, never the game.
        }
    }

    static String line(Entry entry) {
        StringBuilder line = new StringBuilder(entry.target.length() + 128);
        line.append("{\"src\":[");
        for (int index = 0; index < entry.sources.length; index++) {
            if (index > 0) {
                line.append(',');
            }
            line.append(Json.string(entry.sources[index]));
        }
        line.append("],\"kind\":").append(Json.string(entry.kind));
        line.append(",\"op\":").append(Json.string(entry.operation));
        line.append(",\"target\":").append(Json.string(entry.target));
        line.append(",\"count\":").append(entry.count.get());
        line.append(",\"first\":").append(entry.first);
        line.append(",\"last\":").append(entry.last);
        line.append('}');
        return line.toString();
    }
}
