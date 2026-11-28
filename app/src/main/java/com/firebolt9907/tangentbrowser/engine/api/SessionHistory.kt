package com.firebolt9907.tangentbrowser.engine.api

/**
 * Minimal joint session history for engines that do not keep their own (the Tangent engine).
 * Pure Kotlin so it is unit-testable on the JVM. Not thread-safe: owned by one thread.
 */
class SessionHistory(private val maxEntries: Int = 50) {
    data class Entry(val url: String, var title: String = "")

    private val entries = ArrayList<Entry>()
    var index: Int = -1
        private set

    val current: Entry? get() = entries.getOrNull(index)
    val canGoBack: Boolean get() = index > 0
    val canGoForward: Boolean get() = index in 0 until entries.lastIndex
    val size: Int get() = entries.size

    /** A new navigation: drops forward entries, appends, and evicts the oldest past [maxEntries]. */
    fun push(url: String) {
        while (entries.lastIndex > index) entries.removeAt(entries.lastIndex)
        entries.add(Entry(url))
        if (entries.size > maxEntries) entries.removeAt(0)
        index = entries.lastIndex
    }

    /** Replace the current entry (e.g. a redirect) without creating history. */
    fun replace(url: String) {
        if (index < 0) push(url) else entries[index] = Entry(url)
    }

    /** The entry [delta] steps away from the current one, without moving. */
    fun peek(delta: Int): Entry? = if (index < 0) null else entries.getOrNull(index + delta)

    fun back(): Entry? = if (canGoBack) entries[--index] else null
    fun forward(): Entry? = if (canGoForward) entries[++index] else null

    fun urls(): List<String> = entries.map { it.url }
}
