package testmod;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Files;

/**
 * A stand-in mod for the end-to-end test. Run under the agent from a jar in a "mods" folder, it does one of each thing
 * the agent watches. The first argument is a file outside the mods folder to write, read and delete.
 */
public final class TestMod {
    private TestMod() {
    }

    public static void main(String[] args) throws Exception {
        File outside = new File(args[0]);
        new FileOutputStream(outside).close();
        new FileInputStream(outside).close();
        Files.readAllBytes(outside.toPath());
        outside.getParentFile().list();
        if (!outside.delete()) {
            throw new IllegalStateException("could not delete " + outside);
        }

        // Opening a connection object sends nothing; the agent records the address all the same.
        new URL("http://user:secret@example.invalid/path?token=secret").openConnection();
        InetAddress.getAllByName("localhost");
        ServerSocket server = new ServerSocket(0);
        try {
            new Socket("127.0.0.1", server.getLocalPort()).close();
        } finally {
            server.close();
        }

        String java = System.getProperty("java.home") + File.separator + "bin" + File.separator + "java";
        Process process = new ProcessBuilder(java, "-version").redirectErrorStream(true).start();
        while (process.getInputStream().read() >= 0) {
            // Drained so the child can exit.
        }
        process.waitFor();

        new URLClassLoader(new URL[] {new URL("https://example.invalid/code.jar")}).close();
        try {
            System.loadLibrary("lodestone-e2e-missing");
        } catch (UnsatisfiedLinkError expected) {
            // The load is recorded before the JDK looks for the library.
        }
    }
}
