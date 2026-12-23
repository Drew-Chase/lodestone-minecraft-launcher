package com.lodestonelauncher.agent.stasis;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.util.Set;
import org.junit.jupiter.api.Test;

class MarkersTest {
    private static final String USED = "lodestone-marker-used";
    /** Built at run time, so the class never holds it as a constant. */
    private static String absent() {
        return new StringBuilder("lodestone-marker-").append("absent").toString();
    }

    private static String touch() {
        return USED + "!";
    }

    @Test
    void findsOnlyTheMarkersAClassNames() throws Exception {
        touch();
        byte[] bytes = ownBytes();
        Set<String> found = Markers.in(bytes, USED, absent());
        assertTrue(found.contains(USED), "a string the class uses is in its constant pool");
        assertEquals(1, found.size());
    }

    @Test
    void matchesAConstantThatContainsTheMarker() throws Exception {
        // The constant is "lodestone-marker-used!", so the shorter marker is found inside it.
        touch();
        Set<String> found = Markers.in(ownBytes(), "marker-used!");
        assertTrue(found.contains("marker-used!"));
    }

    @Test
    void containsAllNeedsEveryMarker() throws Exception {
        touch();
        byte[] bytes = ownBytes();
        assertTrue(Markers.containsAll(bytes, USED));
        assertFalse(Markers.containsAll(bytes, USED, absent()));
    }

    @Test
    void readsWideConstantsWithoutLosingPlace() throws Exception {
        // Long and Double constants take two pool slots; a miscount would hide the marker that follows them.
        long wide = 42L;
        double more = 1.5d;
        touch();
        assertTrue(wide > 0 && more > 0);
        assertTrue(Markers.in(ownBytes(), USED).contains(USED));
    }

    @Test
    void malformedInputMatchesNothing() {
        assertEquals(0, Markers.in(new byte[] {1, 2, 3}, USED).size());
        assertEquals(0, Markers.in(null, USED).size());
        assertEquals(0, Markers.in(new byte[0], USED).size());
    }

    private static byte[] ownBytes() throws Exception {
        InputStream in = MarkersTest.class.getResourceAsStream("MarkersTest.class");
        try {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buffer = new byte[8192];
            int read;
            while ((read = in.read(buffer)) != -1) {
                out.write(buffer, 0, read);
            }
            return out.toByteArray();
        } finally {
            in.close();
        }
    }
}
