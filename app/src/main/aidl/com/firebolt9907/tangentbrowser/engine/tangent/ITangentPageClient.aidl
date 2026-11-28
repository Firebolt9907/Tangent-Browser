package com.firebolt9907.tangentbrowser.engine.tangent;

/** Renderer -> app callbacks for one page. Delivered on binder threads; the app posts to main. */
oneway interface ITangentPageClient {
    void onDocumentReady(String title);
    /** A link was activated and not cancelled by page script; the app applies its URL policy. */
    void onLinkActivated(String href);
    /** level: 0 log/info, 1 warn, 2 error */
    void onConsole(int level, String text);
}
