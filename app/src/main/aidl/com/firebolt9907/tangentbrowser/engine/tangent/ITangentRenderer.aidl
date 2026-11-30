package com.firebolt9907.tangentbrowser.engine.tangent;

import android.os.ParcelFileDescriptor;
import android.os.SharedMemory;
import com.firebolt9907.tangentbrowser.engine.tangent.ITangentCrashSink;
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
    /** Where to send the stack of an uncaught exception (see ITangentCrashSink). */
    oneway void setCrashSink(ITangentCrashSink sink);
    oneway void createPage(int pageId, ITangentPageClient client);
    oneway void destroyPage(int pageId);
    /**
     * Replace the page's document. baseUrl resolves links. hostFetched: subresources are requested
     * from the app (ITangentPageClient.requestResource) instead of read from packaged assets.
     */
    // The document travels as a UTF-8 file descriptor, never a String: a real page (cnn.com's home
    // page is ~6.7 MB) is far over Binder's ~1 MB transaction limit.
    oneway void loadDocument(int pageId, in ParcelFileDescriptor html, String baseUrl, boolean hostFetched, String cookies, String localStorage);
    /** Browser -> page script: "cookies" (document.cookie view refresh), WebSocket events. */
    oneway void hostMessage(int pageId, String kind, String data);
    /** Answer requestResource: a read-only fd with the body, or null data plus an error. */
    oneway void deliverResource(int pageId, long requestId, in ParcelFileDescriptor data, String error);
    /** Answer to ITangentPageClient.requestFetch. `error` non-null: network/security failure. */
    oneway void deliverFetch(int pageId, long requestId, int status, String headers, in ParcelFileDescriptor body, String finalUrl, String error);
    /**
     * The page's frame: width*height*4 bytes of shared memory the renderer draws RGBA into. An
     * isolated process may not use Surface/gralloc buffers (SELinux), so the browser process
     * copies finished frames to the screen (Chrome's software-compositing split).
     */
    oneway void attachFrameBuffer(int pageId, in SharedMemory frame, int width, int height, float density);
    /** Synchronous: the renderer must stop writing before the browser releases the memory. */
    void detachFrameBuffer(int pageId);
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
