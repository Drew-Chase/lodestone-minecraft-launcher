package com.lodestonelauncher.agent.stasis;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

class ProbeTest {
    @Test
    void aSpecificationNamesItsSites() {
        Probe.Site[] sites = Probe.parse("net/a|lambda$run$1|atlas.decode; net/b|<init>|models.load ;bad|only-two");
        assertEquals(2, sites.length, "a malformed site is skipped");
        assertEquals("net/a", sites[0].owner);
        assertEquals("lambda$run$1", sites[0].method);
        assertEquals("atlas.decode", sites[0].name);
        assertEquals("<init>", sites[1].method);
        assertEquals("models.load", sites[1].name);
    }

    @Test
    void withoutASpecificationTheDefaultsAreUsed() {
        assertEquals(5, Probe.parse(null).length);
        assertEquals(5, Probe.parse("   ").length);
        assertTrue(Probe.parse(null)[0].owner.startsWith("net/minecraft/"));
    }
}
