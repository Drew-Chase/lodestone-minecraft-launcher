package com.lodestonelauncher.agent.stasis;

/**
 * A stand-in for the title screen of 26.1 and later, which names the copyright line by its translation key rather than
 * holding its text. Its constants are the ones {@link TitleWatch} must find in that layout.
 */
final class TitleFixtureV2 {
    static final String MENU_QUIT = "menu.quit";
    static final String CREDITS_KEY = "title.credits";

    private TitleFixtureV2() {
    }

    static String labels() {
        return MENU_QUIT + " " + CREDITS_KEY;
    }
}
