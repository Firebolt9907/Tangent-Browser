package com.firebolt9907.tangentbrowser.engine.tangent;

/**
 * Lets the sandboxed renderer report an uncaught Java exception to the browser process before it
 * dies (Android's exit records carry no stack for Java crashes; the isolated process cannot write
 * files the browser can read). oneway: delivered by the kernel even as the process exits.
 */
oneway interface ITangentCrashSink {
    void onRendererCrash(String threadName, String stackTrace);
}
