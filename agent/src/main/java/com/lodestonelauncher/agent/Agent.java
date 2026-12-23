package com.lodestonelauncher.agent;

import java.io.File;
import java.lang.instrument.Instrumentation;
import java.util.jar.JarFile;

/**
 * The agent's entry point. The JVM loads this class on the system class path, but the hooks it puts into the JDK must
 * be visible to the JDK's own classes, so the jar is first added to the bootstrap search path. From then on every other
 * class of the agent resolves through the boot loader, since class loaders ask their parent first, and this class only
 * reaches them by name.
 */
public final class Agent {
    private Agent() {
    }

    public static void premain(String args, Instrumentation instrumentation) {
        start(args, instrumentation);
    }

    public static void agentmain(String args, Instrumentation instrumentation) {
        start(args, instrumentation);
    }

    private static void start(String args, Instrumentation instrumentation) {
        try {
            File jar = new File(Agent.class.getProtectionDomain().getCodeSource().getLocation().toURI());
            instrumentation.appendToBootstrapClassLoaderSearch(new JarFile(jar));
            Class<?> boot = Class.forName("com.lodestonelauncher.agent.Boot", true, null);
            Package agent = Agent.class.getPackage();
            String version = agent == null ? null : agent.getImplementationVersion();
            boot.getMethod("start", Instrumentation.class, String.class, String.class)
                    .invoke(null, instrumentation, args, version);
        } catch (Throwable failure) {
            // The game must start whatever happens here: the access log is a view, never a gate.
            System.err.println("[Lodestone] The activity agent did not start: " + failure);
        }
    }
}
