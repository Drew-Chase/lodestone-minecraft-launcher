package com.lodestonelauncher.agent;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.concurrent.TimeUnit;
import org.junit.jupiter.api.Test;

/**
 * Runs the stand-in mod under the built agent in a fresh JVM, and checks that each thing it did reached the log with
 * the mod's jar as its source. Set {@code e2e.java} to run it on another Java, such as 8 or 25.
 */
class EndToEndTest {
    @Test
    void recordsWhatTheModDid() throws Exception {
        Path root = Path.of(System.getProperty("e2e.dir"));
        Path mods = root.resolve("instance/mods");
        Path output = root.resolve("out/activity.jsonl");
        Path outside = root.resolve("outside/secret.txt");
        Files.createDirectories(outside.getParent());
        Files.deleteIfExists(output);
        Path config = root.resolve("agent.properties");
        String properties = "output=" + escape(output) + "\nroot.0=" + escape(mods) + "\nflush=200\n";
        Files.writeString(config, properties, StandardCharsets.UTF_8);

        String java = System.getProperty("e2e.java", System.getProperty("java.home") + "/bin/java");
        Process process = new ProcessBuilder(java, "-javaagent:" + System.getProperty("agent.jar") + "=" + config,
                "-cp", System.getProperty("testmod.jar"), "testmod.TestMod", outside.toString())
                .redirectErrorStream(true)
                .start();
        String console = new String(process.getInputStream().readAllBytes(), StandardCharsets.UTF_8);
        assertTrue(process.waitFor(60, TimeUnit.SECONDS), "the test mod did not exit");
        assertEquals(0, process.exitValue(), console);

        List<String> lines = Files.readAllLines(output, StandardCharsets.UTF_8);
        String log = String.join("\n", lines);
        assertTrue(log.contains("\"status\":\"started\""), log);
        assertFalse(log.contains("\"status\":\"skipped\""), log);
        assertFalse(log.contains("\"status\":\"disabled\""), log);

        String file = outside.toAbsolutePath().toString();
        assertRecorded(lines, "file", "write", file);
        assertRecorded(lines, "file", "read", file);
        assertRecorded(lines, "file", "delete", file);
        assertRecorded(lines, "file", "list", outside.getParent().toAbsolutePath().toString());
        assertRecorded(lines, "network", "request", "http://example.invalid/path?…");
        assertRecorded(lines, "network", "resolve", "localhost");
        assertRecorded(lines, "network", "connect", "127.0.0.1:");
        assertRecorded(lines, "process", "start", "-version");
        assertRecorded(lines, "code", "load", "https://example.invalid/code.jar");
        assertRecorded(lines, "native", "load", "lib:lodestone-e2e-missing");
        assertFalse(log.contains("secret@"), "the user name and password were kept: " + log);
        assertFalse(log.contains("token=secret"), "the query was kept: " + log);
        assertFalse(log.contains("lib:extnet") || log.contains("lib:net\""), "the JDK's own library load was credited to the mod: " + log);
        assertFalse(log.contains("java.security"), "the JDK's own settings read was credited to the mod: " + log);
    }

    private static void assertRecorded(List<String> lines, String kind, String operation, String target) {
        String expectedKind = "\"kind\":\"" + kind + "\",\"op\":\"" + operation + "\",\"target\":";
        String jsonTarget = Json.string(target);
        String targetText = jsonTarget.substring(1, jsonTarget.length() - 1);
        for (String line : lines) {
            if (line.contains(expectedKind) && line.contains(targetText) && line.contains("testmod.jar")) {
                return;
            }
        }
        throw new AssertionError("no " + kind + " " + operation + " of " + target + " in\n" + String.join("\n", lines));
    }

    private static String escape(Path path) {
        // Properties files treat a backslash as an escape, so Windows paths go in with forward slashes.
        return path.toAbsolutePath().toString().replace(File.separatorChar, '/');
    }
}
