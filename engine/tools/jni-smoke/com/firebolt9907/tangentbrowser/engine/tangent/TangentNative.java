package com.firebolt9907.tangentbrowser.engine.tangent;

/** Host-JVM mirror of the app's TangentNative JNI surface (same mangled names), for smoke tests. */
final class TangentNative {
    static native long nativeCreate(String html, String baseUrl, int w, int h, float scale, Object assets, boolean hostFetched);
    static native String nativeTakeResourceRequests(long handle);
    static native void nativeDeliverResource(long handle, long id, int fd, String error);
    static native void nativeDestroy(long handle);
    static native void nativeResize(long handle, int w, int h, float scale);
    static native boolean nativeScrollBy(long handle, float dx, float dy);
    static native float nativeScrollY(long handle);
    static native String nativeTap(long handle, float x, float y);
    static native String nativeTitle(long handle);
    static native boolean nativeNeedsFrame(long handle);
    static native void nativeTrimMemory(long handle);
}
