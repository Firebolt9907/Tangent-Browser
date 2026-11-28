package com.firebolt9907.tangentbrowser.engine.tangent;

public final class Smoke {
    static void check(boolean ok, String what) {
        if (!ok) throw new AssertionError(what);
        System.out.println("ok - " + what);
    }

    public static void main(String[] args) {
        System.load(args[0]);
        String html = "<html><head><title>Smoke</title></head><body style='margin:0'>"
            + "<a href='b.html' style='display:block;height:100px'>x</a><div style='height:3000px'></div></body></html>";
        long h = TangentNative.nativeCreate(html, "file:///android_asset/t/a.html", 400, 800, 2f, null, false);
        check(h != 0, "create returns a handle");
        check("Smoke".equals(TangentNative.nativeTitle(h)), "title crosses JNI as a String");
        check(TangentNative.nativeNeedsFrame(h), "new page needs a frame");
        check("file:///android_asset/t/b.html".equals(TangentNative.nativeTap(h, 20f, 100f)), "tap resolves link (physical px)");
        check(TangentNative.nativeTap(h, 20f, 400f) == null, "tap on non-link returns null");
        check(!TangentNative.nativeScrollBy(h, 0f, -10f), "cannot scroll above top");
        check(TangentNative.nativeScrollBy(h, 0f, 100f), "scroll down");
        check(Math.abs(TangentNative.nativeScrollY(h) - 50f) < 0.01f, "100 physical px = 50 CSS px at scale 2");
        TangentNative.nativeResize(h, 300, 600, 2f);
        TangentNative.nativeTrimMemory(h);
        TangentNative.nativeDestroy(h);
        long n = TangentNative.nativeCreate(null, null, 0, 0, 0f, null, false);
        check(n != 0 && TangentNative.nativeTitle(n) == null, "null/zero arguments are tolerated");
        TangentNative.nativeDestroy(n);
        TangentNative.nativeDestroy(0);
        long net = TangentNative.nativeCreate("<html><body><img src='x.png'></body></html>", "https://s.test/", 100, 100, 1f, null, true);
        String reqs = TangentNative.nativeTakeResourceRequests(net);
        check(reqs != null && reqs.endsWith("\thttps://s.test/x.png"), "host-fetched page queues its image request");
        TangentNative.nativeDeliverResource(net, Long.parseLong(reqs.split("\t")[0]), -1, "offline");
        TangentNative.nativeDestroy(net);
        System.out.println("JNI smoke: all passed");
    }
}
