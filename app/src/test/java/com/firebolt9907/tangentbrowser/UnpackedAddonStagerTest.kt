package com.firebolt9907.tangentbrowser

import com.firebolt9907.tangentbrowser.addons.UnpackedAddonStager
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UnpackedAddonStagerTest {

    @Test
    fun `isSafeRelativeSegment rejects traversal and path separators`() {
        assertFalse(UnpackedAddonStager.isSafeRelativeSegment(""))
        assertFalse(UnpackedAddonStager.isSafeRelativeSegment("."))
        assertFalse(UnpackedAddonStager.isSafeRelativeSegment(".."))
        assertFalse(UnpackedAddonStager.isSafeRelativeSegment("a/b"))
        assertFalse(UnpackedAddonStager.isSafeRelativeSegment("a\\b"))
        assertFalse(UnpackedAddonStager.isSafeRelativeSegment("../manifest.json"))
        assertFalse(UnpackedAddonStager.isSafeRelativeSegment("foo\u0000bar"))
    }

    @Test
    fun `isSafeRelativeSegment accepts normal extension filenames`() {
        assertTrue(UnpackedAddonStager.isSafeRelativeSegment("manifest.json"))
        assertTrue(UnpackedAddonStager.isSafeRelativeSegment("_locales"))
        assertTrue(UnpackedAddonStager.isSafeRelativeSegment("icon-48.png"))
        assertTrue(UnpackedAddonStager.isSafeRelativeSegment("content.js"))
    }
}
