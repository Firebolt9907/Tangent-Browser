package com.firebolt9907.tangentbrowser.engine.tangent;

/** Renderer -> app callbacks for one page. Delivered on binder threads; the app posts to main. */
oneway interface ITangentPageClient {
    void onDocumentReady(String title);
    /** The page has damage (or a running fling): deliver one vsync via ITangentRenderer.frame. */
    void requestFrame();
    /** Answer to frame(): drawn = the shared frame buffer holds a new image to put on screen. */
    void frameDone(boolean drawn);
    /** A link was activated and not cancelled by page script; the app applies its URL policy. */
    void onLinkActivated(String href);
    /**
     * The document needs a subresource. The app (network broker) applies its policy, fetches it
     * and answers with ITangentRenderer.deliverResource. The renderer itself has no network.
     */
    void requestResource(long requestId, String url);
    /** A request made by page script, with metadata (see TangentNative.nativeTakeScriptRequests
     *  for `record`'s encoding). The browser process applies CORS and private-network policy. */
    oneway void requestFetch(long requestId, String record);
    /** Page script -> browser events: records `kind US data` separated by RS (url, cookie, storage, ws). */
    oneway void onPageEvents(String records);
    /** level: 0 log/info, 1 warn, 2 error */
    void onConsole(int level, String text);
}
