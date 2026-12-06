package com.lodestonelauncher.agent;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;
import java.util.Set;
import org.junit.jupiter.api.Test;

class UnitTest {
    @Test
    void escapesJsonStrings() {
        assertEquals("\"a\\\"b\\\\c\\nd\"", Json.string("a\"b\\c\nd"));
        assertEquals("\"\\u0001\"", Json.string("\u0001"));
        assertEquals("\"\uD83D\uDE00\"", Json.string("\uD83D\uDE00"));
        assertEquals("\"\\ud83d\"", Json.string("\uD83D"));
        assertEquals("null", Json.string(null));
    }

    @Test
    void decodesLocations() {
        assertEquals("file:/home/a b/mods/x+y.jar", Locations.decode("file:/home/a%20b/mods/x+y.jar"));
        assertEquals("union:/m/mods/a.jar#12!/", Locations.decode("union:/m/mods/a.jar%2312!/"));
        assertEquals("caf\u00e9", Locations.decode("caf%C3%A9"));
        assertEquals("100%", Locations.decode("100%"));
        assertEquals("%zz", Locations.decode("%zz"));
    }

    @Test
    void matchesModFolders() {
        String[] roots = {Locations.root("/games/inst/mods")};
        assertTrue(Locations.inside("file:/games/inst/mods/sodium.jar", roots));
        assertTrue(Locations.inside("union:/games/inst/mods/jei.jar#3!/", roots));
        assertFalse(Locations.inside("file:/games/inst/modsextra/a.jar", roots));
        assertFalse(Locations.inside("file:/games/meta/libraries/org/lwjgl/lwjgl.jar", roots));
    }

    @Test
    void readsMixinHandlerNames() {
        assertEquals("sodium", Attribution.mixinMod("handler$zza000$sodium$onRender"));
        assertEquals("fabric-api", Attribution.mixinMod("redirect$bcd123$fabric-api$tick"));
        assertNull(Attribution.mixinMod("render"));
        assertNull(Attribution.mixinMod("lambda$render$0"));
    }

    @Test
    void stripsCredentialsAndQueries() {
        assertEquals("https://h.example/p?\u2026", Hooks.address("https://u:p@h.example/p?a=1#f"));
        assertEquals("https://h.example/p", Hooks.address("https://h.example/p"));
        assertEquals("https://h.example", Hooks.address("https://user@h.example"));
    }

    @Test
    void onlyNetworkProtocolsCountAsRequests() {
        assertTrue(Hooks.network("https"));
        assertTrue(Hooks.network("http"));
        assertFalse(Hooks.network("union"));
        assertFalse(Hooks.network("jar"));
        assertFalse(Hooks.network("file"));
    }

    @Test
    void readsOpenOptions() {
        assertTrue(Hooks.writes(Set.of(java.nio.file.StandardOpenOption.WRITE)));
        assertTrue(Hooks.writes(Set.of(java.nio.file.StandardOpenOption.CREATE_NEW)));
        assertFalse(Hooks.writes(Set.of(java.nio.file.StandardOpenOption.READ)));
        assertFalse(Hooks.writes(null));
    }

    @Test
    void matchesTargetsByPrefixAndCount() {
        List<Targets.Target> client = Targets.all(true).get(Targets.HTTP_CLIENT);
        Targets.Target send = client.get(0);
        assertTrue(send.matches("sendAsync", "(Ljava/net/http/HttpRequest;Ljava/net/http/HttpResponse$BodyHandler;"
                + "Ljava/net/http/HttpResponse$PushPromiseHandler;Ljava/util/concurrent/Executor;)"
                + "Ljava/util/concurrent/CompletableFuture;"));
        assertFalse(send.matches("sendAsync", "(Ljava/net/http/HttpRequest;Ljava/net/http/HttpResponse$BodyHandler;)"
                + "Ljava/util/concurrent/CompletableFuture;"));
        assertNull(Targets.all(false).get(Targets.HTTP_CLIENT));
    }
}
