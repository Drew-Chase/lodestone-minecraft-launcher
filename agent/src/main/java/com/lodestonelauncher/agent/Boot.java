package com.lodestonelauncher.agent;

import com.lodestonelauncher.agent.stasis.Stasis;

import java.lang.instrument.Instrumentation;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Set;

/**
 * The agent's start, run from the boot loader (see {@link Agent}). The order matters: the JDK's modules must be able
 * to see the hooks before any method that calls them runs, and the recorder must be open before the hooks record.
 */
public final class Boot {
    private Boot() {
    }

    public static void start(Instrumentation instrumentation, String args, String agentVersion) throws Exception {
        Config config = Config.read(args);
        Attribution.init(config.roots);
        if (config.stasisDir != null) {
            // Stasis needs no module edges: its hooks are called from the game's own classes, not from the JDK's.
            // A failure here must not stop the activity recorder, so it is reported and passed over.
            try {
                Stasis.start(instrumentation, config.stasisDir, config.stasisMode, config.stasisInputs,
                        config.stasisMinecraft, agentVersion == null ? "unknown" : agentVersion);
            } catch (Throwable failure) {
                System.err.println("[Lodestone] Stasis did not start: " + failure);
            }
        }
        if (config.output == null) {
            return;
        }
        Recorder.start(config);
        Recorder.status("started", System.getProperty("java.version", "") + " " + System.getProperty("java.vendor", ""));

        Modules modules = Modules.open(instrumentation);
        if (!modules.base) {
            // Without the edge, changed JDK code would fail to reach the hooks, so nothing is changed at all.
            Recorder.status("disabled", "java.base cannot see the agent's hooks");
            Recorder.flush();
            return;
        }
        Transformer transformer = new Transformer(Targets.all(modules.http));
        instrumentation.addTransformer(transformer, true);

        List<Class<?>> loaded = new ArrayList<Class<?>>();
        for (Class<?> type : instrumentation.getAllLoadedClasses()) {
            if (transformer.watches(type.getName().replace('.', '/')) && instrumentation.isModifiableClass(type)) {
                loaded.add(type);
            }
        }
        for (Class<?> type : loaded) {
            try {
                instrumentation.retransformClasses(type);
            } catch (Throwable failure) {
                Recorder.status("skipped", type.getName() + ": " + failure);
            }
        }
        Recorder.begin();
    }

    /**
     * Read edges from the JDK's modules to the boot loader's unnamed module, which holds the hooks. Java 8 has no
     * modules, so there every class can already see them.
     */
    static final class Modules {
        final boolean base;
        final boolean http;

        private Modules(boolean base, boolean http) {
            this.base = base;
            this.http = http;
        }

        static Modules open(Instrumentation instrumentation) {
            Method getModule;
            try {
                getModule = Class.class.getMethod("getModule");
            } catch (NoSuchMethodException java8) {
                return new Modules(true, false);
            }
            try {
                Class<?> moduleClass = Class.forName("java.lang.Module");
                Method redefine = Instrumentation.class.getMethod("redefineModule", moduleClass, Set.class, Map.class,
                        Map.class, Set.class, Map.class);
                Object hooks = getModule.invoke(Hooks.class);
                boolean base = read(instrumentation, redefine, getModule.invoke(Object.class), hooks);
                boolean http = false;
                try {
                    Class<?> client = Class.forName("java.net.http.HttpClient", false, ClassLoader.getSystemClassLoader());
                    http = read(instrumentation, redefine, getModule.invoke(client), hooks);
                } catch (ClassNotFoundException absent) {
                    // A runtime without java.net.http has no client to watch.
                }
                return new Modules(base, http);
            } catch (Throwable failure) {
                Recorder.status("modules", String.valueOf(failure));
                return new Modules(false, false);
            }
        }

        private static boolean read(Instrumentation instrumentation, Method redefine, Object module, Object hooks) {
            try {
                redefine.invoke(instrumentation, module, Collections.singleton(hooks), Collections.emptyMap(),
                        Collections.emptyMap(), Collections.emptySet(), Collections.emptyMap());
                return true;
            } catch (Throwable failure) {
                Recorder.status("modules", String.valueOf(failure));
                return false;
            }
        }
    }
}
