package com.lodestonelauncher.agent.stasis;

/**
 * A stand-in for the title screen's class: it carries the two constants the real one carries, and its methods are the
 * ones {@link TitleWatch} must (or must not) stamp. Loaded through a child class loader so the test can see the
 * instrumented copy.
 */
final class TitleFixture {
    static final String MENU_QUIT = "menu.quit";
    static final String COPYRIGHT = "Copyright Mojang AB. Do not distribute!";

    private TitleFixture() {
    }

    static String labels() {
        return MENU_QUIT + " " + COPYRIGHT;
    }

    /** Not a frame: an instance method that is not a draw, so it does not stamp. */
    int tick() {
        return 1;
    }

    /** A frame: the draw, with a graphics object, the mouse position and the partial tick. */
    void render(Object graphics, int mouseX, int mouseY, float delta) {
    }
}
