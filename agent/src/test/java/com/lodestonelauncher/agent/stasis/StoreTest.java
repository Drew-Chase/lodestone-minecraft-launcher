package com.lodestonelauncher.agent.stasis;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

class StoreTest {
    @TempDir
    Path folder;

    private static void write(File file, String text) throws IOException {
        File parent = file.getParentFile();
        if (!parent.isDirectory()) {
            assertTrue(parent.mkdirs());
        }
        Files.write(file.toPath(), text.getBytes(StandardCharsets.UTF_8));
    }

    private static String read(File file) throws IOException {
        return new String(Files.readAllBytes(file.toPath()), StandardCharsets.UTF_8);
    }

    @Test
    void beginLeavesAnEmptyStagingFolderAndRemovesAnEarlierOne() throws IOException {
        Store store = new Store(folder.toFile());
        write(new File(store.staging(), "left-behind.bin"), "old");
        store.begin();
        assertTrue(store.staging().isDirectory());
        assertFalse(new File(store.staging(), "left-behind.bin").exists(), "an unfinished run's captures are gone");
        assertFalse(store.hasLive());
    }

    @Test
    void commitPutsTheCapturesAndTheManifestInPlaceOfTheLiveCache() throws IOException {
        Store store = new Store(folder.toFile());
        store.begin();
        write(store.file("atlas/blocks.bin"), "pixels");
        store.commit("{\"format\":1}\n");

        assertTrue(store.hasLive());
        assertEquals("pixels", read(new File(store.live(), "atlas/blocks.bin")));
        assertEquals("{\"format\":1}\n", read(new File(store.live(), Store.MANIFEST)));
        assertFalse(store.staging().exists(), "staging is renamed over live, not copied");
    }

    @Test
    void commitReplacesAnOlderCache() throws IOException {
        Store store = new Store(folder.toFile());
        store.begin();
        write(store.file("old.bin"), "old");
        store.commit("{\"format\":1,\"fingerprint\":\"old\"}\n");

        store.begin();
        write(store.file("new.bin"), "new");
        store.commit("{\"format\":1,\"fingerprint\":\"new\"}\n");

        assertFalse(new File(store.live(), "old.bin").exists(), "the previous cache is gone");
        assertEquals("new", read(new File(store.live(), "new.bin")));
        assertTrue(read(new File(store.live(), Store.MANIFEST)).contains("\"new\""));
        assertFalse(new File(folder.toFile(), "live.previous").exists(), "the moved-aside copy is removed");
    }

    @Test
    void discardRemovesTheStagingFolderAndKeepsTheLiveCache() throws IOException {
        Store store = new Store(folder.toFile());
        store.begin();
        write(store.file("keep.bin"), "keep");
        store.commit("{\"format\":1}\n");

        store.begin();
        write(store.file("drop.bin"), "drop");
        store.discard();

        assertFalse(store.staging().exists());
        assertEquals("keep", read(new File(store.live(), "keep.bin")));
    }

    @Test
    void discardWithoutAStagingFolderIsNotAnError() throws IOException {
        Store store = new Store(folder.toFile());
        store.discard();
        assertFalse(store.staging().exists());
    }

    @Test
    void captureNamesCannotLeaveTheStagingFolder() throws IOException {
        Store store = new Store(folder.toFile());
        store.begin();
        assertThrows(IOException.class, () -> store.file("../escape.bin"));
        assertThrows(IOException.class, () -> store.file("a/../../escape.bin"));
        assertFalse(new File(folder.toFile(), "escape.bin").exists());
    }

    @Test
    void manifestTextIsWrittenAsGiven() throws IOException {
        Store store = new Store(folder.toFile());
        store.begin();
        String manifest = "{\"format\":1,\"fingerprint\":\"ab\"}\n";
        store.commit(manifest);
        assertArrayEquals(manifest.getBytes(StandardCharsets.UTF_8),
                Files.readAllBytes(new File(store.live(), Store.MANIFEST).toPath()));
    }
}
