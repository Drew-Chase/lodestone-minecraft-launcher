package com.lodestonelauncher.agent.stasis;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

class TitleWatchTest {
    @BeforeEach
    void startWithNothingPublished() {
        System.getProperties().remove(TitleWatch.PROPERTY);
    }

    @AfterEach
    void unpublish() {
        System.getProperties().remove(TitleWatch.PROPERTY);
    }

    @Test
    void anExitRightAfterATitleFrameIsAQuitFromTheMenu() {
        assertTrue(TitleWatch.quitFromMenu(10_000L, 9_500L));
        assertTrue(TitleWatch.quitFromMenu(10_000L, 9_000L), "exactly the window's edge still counts");
    }

    @Test
    void anExitLongAfterTheLastTitleFrameIsNot() {
        assertFalse(TitleWatch.quitFromMenu(10_000L, 8_999L));
        assertFalse(TitleWatch.quitFromMenu(60_000L, 1_000L), "a quit from inside a world, long after the menu");
    }

    @Test
    void noTitleFrameMeansNoQuitFromTheMenu() {
        assertFalse(TitleWatch.quitFromMenu(10_000L, 0L));
    }

    @Test
    void aStampFromTheFutureIsNotTrusted() {
        assertFalse(TitleWatch.quitFromMenu(9_000L, 9_500L));
    }

    @Test
    void stampRecordsTheFirstFrameAndTheLatest() {
        TitleWatch.Stamp stamp = new TitleWatch.Stamp();
        assertEquals(0L, stamp.firstSeen());
        assertEquals(0L, stamp.lastSeen());
        stamp.accept(1_000L);
        stamp.accept(1_250L);
        assertEquals(1_000L, stamp.firstSeen());
        assertEquals(1_250L, stamp.lastSeen());
    }

    @Test
    void theTitleScreenIsFoundByItsTwoConstants() throws Exception {
        assertTrue(TitleWatch.isTitleScreen(classBytes(TitleFixture.class)), "the 1.20.1 layout");
        assertTrue(TitleWatch.isTitleScreen(classBytes(TitleFixtureV2.class)), "the 26.1 layout");
        assertFalse(TitleWatch.isTitleScreen(classBytes(TitleWatchTest.class)), "a class with neither constant");
    }

    @Test
    void onlyInstanceMethodsOfTheTitleScreenStampTheClock() throws Exception {
        byte[] instrumented = TitleWatch.instrument(classBytes(TitleFixture.class));
        assertNotNull(instrumented, "the fixture has methods to stamp");

        TitleWatch.Stamp stamp = TitleWatch.install();
        Class<?> fixture = new ChildLoader(TitleWatchTest.class.getClassLoader())
                .define(TitleFixture.class.getName(), instrumented);
        assertEquals(0L, stamp.lastSeen(), "nothing is stamped before the screen runs");

        // The static preload runs while the game loads, before the screen is shown, so it must not stamp.
        Method statics = fixture.getDeclaredMethod("labels");
        statics.setAccessible(true);
        statics.invoke(null);
        assertEquals(0L, stamp.lastSeen(), "a static method does not stamp the clock");

        Constructor<?> constructor = fixture.getDeclaredConstructor();
        constructor.setAccessible(true);
        Object screen = constructor.newInstance();
        assertEquals(0L, stamp.lastSeen(), "the constructor does not stamp the clock");

        Method tick = fixture.getDeclaredMethod("tick");
        tick.setAccessible(true);
        tick.invoke(screen);
        assertEquals(0L, stamp.lastSeen(), "an instance method that is not a draw does not stamp the clock");

        Method render = fixture.getDeclaredMethod("render", Object.class, int.class, int.class, float.class);
        render.setAccessible(true);
        render.invoke(screen, null, 0, 0, 0.0f);
        assertTrue(stamp.lastSeen() != 0L, "the draw stamps the clock");
        assertEquals(stamp.lastSeen(), stamp.firstSeen(), "the first stamp is also the first frame");
    }

    @Test
    void aFrameTakesAGraphicsObjectThePositionAndThePartialTick() {
        assertTrue(TitleWatch.isFrame("(Lnet/minecraft/class_332;IIF)V"), "1.20.1's render");
        assertTrue(TitleWatch.isFrame("(Lcom/mojang/blaze3d/vertex/PoseStack;IIF)V"), "a Mojang-mapped render");
        assertFalse(TitleWatch.isFrame("()V"));
        assertFalse(TitleWatch.isFrame("(IIF)V"));
        assertFalse(TitleWatch.isFrame("(Lnet/minecraft/class_332;IIF)Z"));
    }

    @Test
    void theInstrumentedCallUsesOnlyJdkTypes() throws Exception {
        // The game's loader refuses classes from the agent's jar, so the stamp must not be named by the game's code.
        byte[] instrumented = TitleWatch.instrument(classBytes(TitleFixture.class));
        String text = new String(instrumented, "ISO-8859-1");
        assertFalse(text.contains("com/lodestonelauncher/agent/stasis/TitleWatch"));
        assertFalse(text.contains("com/lodestonelauncher/agent/stasis/Stasis"));
        assertTrue(text.contains("java/util/function/LongConsumer"));
    }

    private static byte[] classBytes(Class<?> type) throws Exception {
        String name = type.getSimpleName() + ".class";
        InputStream in = type.getResourceAsStream(name);
        assertNotNull(in, name);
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

    /** Defines a class from bytes, so the test runs the instrumented copy and not the one already loaded. */
    private static final class ChildLoader extends ClassLoader {
        ChildLoader(ClassLoader parent) {
            super(parent);
        }

        Class<?> define(String name, byte[] bytes) {
            return defineClass(name, bytes, 0, bytes.length);
        }
    }
}
