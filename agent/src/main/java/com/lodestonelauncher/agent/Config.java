package com.lodestonelauncher.agent;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.io.Reader;
import java.nio.charset.Charset;
import java.util.ArrayList;
import java.util.List;
import java.util.Properties;

/**
 * What the launcher tells the agent, read from the properties file named in the agent's arguments:
 * <ul>
 *     <li>{@code output}: the JSON-lines file the agent appends to</li>
 *     <li>{@code root.0}, {@code root.1}, ...: the folders a mod's code is loaded from</li>
 *     <li>{@code flush}: milliseconds between writes (default 2000)</li>
 *     <li>{@code cap}: the most distinct accesses kept (default 50000)</li>
 * </ul>
 */
final class Config {
    final File output;
    final String[] roots;
    final long flushMillis;
    final int cap;

    private Config(File output, String[] roots, long flushMillis, int cap) {
        this.output = output;
        this.roots = roots;
        this.flushMillis = flushMillis;
        this.cap = cap;
    }

    static Config read(String args) throws IOException {
        if (args == null || args.trim().isEmpty()) {
            throw new IOException("no configuration file was given");
        }
        Properties properties = new Properties();
        InputStream stream = new FileInputStream(args.trim());
        try {
            Reader reader = new InputStreamReader(stream, Charset.forName("UTF-8"));
            properties.load(reader);
        } finally {
            stream.close();
        }
        return parse(properties);
    }

    static Config parse(Properties properties) throws IOException {
        String output = properties.getProperty("output");
        if (output == null || output.isEmpty()) {
            throw new IOException("the configuration names no output file");
        }
        List<String> roots = new ArrayList<String>();
        for (int index = 0; ; index++) {
            String root = properties.getProperty("root." + index);
            if (root == null) {
                break;
            }
            if (!root.isEmpty()) {
                roots.add(Locations.root(root));
            }
        }
        long flush = number(properties.getProperty("flush"), 2000L);
        int cap = (int) number(properties.getProperty("cap"), 50000L);
        return new Config(new File(output), roots.toArray(new String[0]), Math.max(100L, flush), Math.max(1, cap));
    }

    private static long number(String text, long fallback) {
        if (text == null) {
            return fallback;
        }
        try {
            return Long.parseLong(text.trim());
        } catch (NumberFormatException ignored) {
            return fallback;
        }
    }
}
