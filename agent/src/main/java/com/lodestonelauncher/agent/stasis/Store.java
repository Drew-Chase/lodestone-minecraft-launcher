package com.lodestonelauncher.agent.stasis;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.FileVisitResult;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.SimpleFileVisitor;
import java.nio.file.attribute.BasicFileAttributes;

/**
 * The cache folder of one instance. A run writes its captures to {@code staging/}. Only a run that ends at the main
 * menu commits them: the manifest goes in, the old {@code live/} gives way and {@code staging/} takes its place. Any
 * other exit deletes {@code staging/}, so a cache is never half a run.
 */
final class Store {
    static final String STAGING = "staging";
    static final String LIVE = "live";
    static final String MANIFEST = "manifest.json";
    private static final String PREVIOUS = "live.previous";

    private final File root;

    Store(File root) {
        this.root = root;
    }

    File root() {
        return root;
    }

    File staging() {
        return new File(root, STAGING);
    }

    File live() {
        return new File(root, LIVE);
    }

    /** A new, empty staging folder. A staging folder an earlier run left behind is removed first. */
    void begin() throws IOException {
        deleteTree(staging());
        if (!staging().mkdirs()) {
            throw new IOException("cannot create " + staging());
        }
    }

    /** The staged file for {@code relativePath}, with its folders made. Paths must stay inside the staging folder. */
    File file(String relativePath) throws IOException {
        File file = new File(staging(), relativePath).getAbsoluteFile();
        Path base = staging().getAbsoluteFile().toPath().normalize();
        if (!file.toPath().normalize().startsWith(base)) {
            throw new IOException("a capture may not leave the cache folder: " + relativePath);
        }
        File parent = file.getParentFile();
        if (parent != null && !parent.isDirectory() && !parent.mkdirs()) {
            throw new IOException("cannot create " + parent);
        }
        return file;
    }

    /** True when a committed cache is kept. */
    boolean hasLive() {
        return new File(live(), MANIFEST).isFile();
    }

    /**
     * Writes the manifest into the staged captures and puts them in place of the live cache. The old cache is moved
     * aside first, so a failed move gives it back rather than leaving no cache at all.
     */
    void commit(String manifestJson) throws IOException {
        Files.write(new File(staging(), MANIFEST).toPath(), manifestJson.getBytes(StandardCharsets.UTF_8));
        File previous = new File(root, PREVIOUS);
        deleteTree(previous);
        boolean hadLive = live().exists();
        if (hadLive) {
            Files.move(live().toPath(), previous.toPath());
        }
        try {
            Files.move(staging().toPath(), live().toPath());
        } catch (IOException failed) {
            if (hadLive) {
                Files.move(previous.toPath(), live().toPath());
            }
            throw failed;
        }
        deleteTree(previous);
    }

    /** Deletes the staged captures: the run did not end at the menu, so they are not kept. */
    void discard() throws IOException {
        deleteTree(staging());
    }

    /** Deletes a file or a whole folder tree. A missing path is not an error. Links are removed, never followed. */
    static void deleteTree(File file) throws IOException {
        if (!file.exists() && !Files.isSymbolicLink(file.toPath())) {
            return;
        }
        Files.walkFileTree(file.toPath(), new SimpleFileVisitor<Path>() {
            @Override
            public FileVisitResult visitFile(Path path, BasicFileAttributes attributes) throws IOException {
                Files.delete(path);
                return FileVisitResult.CONTINUE;
            }

            @Override
            public FileVisitResult postVisitDirectory(Path directory, IOException failure) throws IOException {
                if (failure != null) {
                    throw failure;
                }
                Files.delete(directory);
                return FileVisitResult.CONTINUE;
            }
        });
    }
}
