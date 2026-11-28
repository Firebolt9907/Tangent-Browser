package com.firebolt9907.tangentbrowser.engine.tangent;

import android.os.ParcelFileDescriptor;
import android.view.Surface;
import com.firebolt9907.tangentbrowser.engine.tangent.ITangentPageClient;

/**
 * The sandboxed renderer process (TangentRendererService, android:isolatedProcess). It owns
 * parsing, script (V8), layout and painting, and draws straight into the page's Surface. The app
 * process owns navigation policy, history and documents; it never hands the renderer anything
 * the URL policy has not approved.
 *
 * Calls are oneway (never block the UI thread on the renderer) except detachSurface, which must
 * not return while the renderer could still draw into a Surface the app is destroying.
 */
interface ITangentRenderer {
    oneway void createPage(int pageId, ITangentPageClient client);
    oneway void destroyPage(int pageId);
    /**
     * Replace the page's document. baseUrl resolves links. hostFetched: subresources are requested
     * from the app (ITangentPageClient.requestResource) instead of read from packaged assets.
     */
    oneway void loadDocument(int pageId, String html, String baseUrl, boolean hostFetched);
    /** Answer requestResource: a read-only fd with the body, or null data plus an error. */
    oneway void deliverResource(int pageId, long requestId, in ParcelFileDescriptor data, String error);
    oneway void attachSurface(int pageId, in Surface surface, int width, int height, float density);
    void detachSurface(int pageId);
    /**
     * Vsync from the browser process, sent only after the page asked via requestFrame. Isolated
     * processes cannot open a display event connection, so they cannot use Choreographer.
     */
    oneway void frame(int pageId, long frameTimeNanos);
    oneway void scrollBy(int pageId, float dy);
    oneway void fling(int pageId, float velocityY);
    oneway void stopFling(int pageId);
    oneway void tap(int pageId, float x, float y);
    /** PageLifecycle ordinal. */
    oneway void setLifecycle(int pageId, int lifecycle);
    oneway void trimMemory(int level);
}
