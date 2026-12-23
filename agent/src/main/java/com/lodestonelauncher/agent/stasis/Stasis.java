package com.lodestonelauncher.agent.stasis;

import java.io.File;
import java.io.IOException;
import java.lang.instrument.Instrumentation;
import java.lang.management.ManagementFactory;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;

import com.lodestonelauncher.agent.Json;

/**
 * Stasis: the game's asset pipeline output (stitched atlases, baked models) is kept on a quit from the main menu and
 * replayed on the next start. This class owns the run's lifecycle: it watches for the title screen, and at exit it
 * commits the captures (record) or leaves the live cache alone (replay). It never fails the launch.
 */
public final class Stasis {
    public static final String RECORD = "record";
    public static final String REPLAY = "replay";

    /** The manifest's format. A cache written in another format is ignored. */
    static final int FORMAT = 1;

    private final Store store;
    private final String mode;
    private final String inputs;
    private final String minecraft;
    private final String agent;
    private final long jvmStart;
    private final TitleWatch.Stamp stamp;
    private volatile String disabled;

    private Stasis(Store store, String mode, String inputs, String minecraft, String agent, long jvmStart,
                   TitleWatch.Stamp stamp) {
        this.store = store;
        this.mode = mode;
        this.inputs = inputs;
        this.minecraft = minecraft;
        this.agent = agent;
        this.jvmStart = jvmStart;
        this.stamp = stamp;
    }

    /**
     * Starts Stasis for one run. {@code mode} is {@link #RECORD} or {@link #REPLAY}; {@code inputs} is the fingerprint the
     * launcher computed. The game version and the agent's version are written into the manifest as they are given.
     */
    public static void start(Instrumentation instrumentation, File directory, String mode, String inputs,
                             String minecraft, String agent) throws IOException {
        if (!RECORD.equals(mode) && !REPLAY.equals(mode)) {
            throw new IOException("unknown Stasis mode: " + mode);
        }
        long jvmStart = ManagementFactory.getRuntimeMXBean().getStartTime();
        TitleWatch.Stamp stamp = TitleWatch.install();
        final Stasis stasis = new Stasis(new Store(directory), mode, inputs, minecraft, agent, jvmStart, stamp);
        if (RECORD.equals(mode)) {
            stasis.store.begin();
        }
        final TitleWatch.Transformer title = new TitleWatch.Transformer();
        instrumentation.addTransformer(title);
        // Spike diagnostics: wall-clock spans of the asset pipeline's calls, written at exit as probes.json. The
        // property turns them off, so the cost of the agent's other hooks can be measured on its own.
        if (System.getProperty("lodestone.stasis.noprobe") == null) {
            Probe.install();
            instrumentation.addTransformer(new Probe.Transformer());
        }
        Runtime.getRuntime().addShutdownHook(new Thread("lodestone-stasis-exit") {
            @Override
            public void run() {
                stasis.exit(title);
            }
        });
        Thread reporter = new Thread("lodestone-stasis-title") {
            @Override
            public void run() {
                stasis.reportFirstTitle();
            }
        };
        reporter.setDaemon(true);
        reporter.start();
    }

    /**
     * Waits for the first title-screen frame and writes its time at once, so the launcher can read the load time while
     * the game is still running. Polls the stamp, so the render thread never does any I/O.
     */
    private void reportFirstTitle() {
        while (stamp.firstSeen() == 0L) {
            try {
                Thread.sleep(10L);
            } catch (InterruptedException stop) {
                return;
            }
        }
        long firstTitle = stamp.firstSeen();
        String json = "{\"mode\":" + Json.string(mode) + ",\"jvmStart\":" + jvmStart + ",\"firstTitle\":" + firstTitle
                + ",\"loadMillis\":" + (firstTitle - jvmStart) + "}\n";
        write(new File(store.root(), "first-title.json"), json);
    }

    /** Stops the run from keeping anything: the adapters call this when the game does not match what they expect. */
    public void disable(String reason) {
        disabled = reason;
    }

    /** The reason Stasis stopped for this run, or null while it works. */
    public String disabledReason() {
        return disabled;
    }

    /** Decides what the exit leaves on disk, and writes a short account of the run beside the cache. */
    void exit(TitleWatch.Transformer title) {
        long now = System.currentTimeMillis();
        boolean fromMenu = TitleWatch.quitFromMenu(now, stamp.lastSeen());
        boolean committed = false;
        String outcome = "";
        try {
            if (RECORD.equals(mode)) {
                if (fromMenu && disabled == null && stamp.firstSeen() != 0L) {
                    store.commit(manifest(now));
                    committed = true;
                } else {
                    store.discard();
                }
            }
        } catch (IOException failure) {
            outcome = String.valueOf(failure);
            disabled = disabled == null ? outcome : disabled;
        }
        Probe.write(new File(store.root(), "probes.json"), jvmStart);
        writeRun(now, fromMenu, committed, outcome, title.failure);
    }

    /** The manifest a committed cache carries: what it was built from, and how long the load took to reach the menu. */
    String manifest(long now) {
        long firstTitle = stamp.firstSeen();
        return "{\"format\":" + FORMAT
                + ",\"fingerprint\":" + Json.string(inputs)
                + ",\"minecraft\":" + Json.string(minecraft)
                + ",\"agent\":" + Json.string(agent)
                + ",\"loadMillis\":" + (firstTitle - jvmStart)
                + ",\"createdAt\":" + now + "}\n";
    }

    private void writeRun(long now, boolean fromMenu, boolean committed, String outcome, String titleFailure) {
        String json = "{\"mode\":" + Json.string(mode)
                + ",\"jvmStart\":" + jvmStart
                + ",\"firstTitle\":" + stamp.firstSeen()
                + ",\"exit\":" + now
                + ",\"fromMenu\":" + fromMenu
                + ",\"committed\":" + committed
                + ",\"disabled\":" + Json.string(disabled)
                + ",\"outcome\":" + Json.string(outcome)
                + ",\"titleFailure\":" + Json.string(titleFailure) + "}\n";
        write(new File(store.root(), "last-run.json"), json);
    }

    /** Writes a small run record. Losing one never matters to the game, so a failure is passed over. */
    static void write(File file, String json) {
        try {
            File folder = file.getAbsoluteFile().getParentFile();
            if (folder.isDirectory() || folder.mkdirs()) {
                Files.write(file.toPath(), json.getBytes(StandardCharsets.UTF_8));
            }
        } catch (IOException ignored) {
            // The run record is for the launcher and for diagnosis; losing it never matters to the game.
        }
    }
}
