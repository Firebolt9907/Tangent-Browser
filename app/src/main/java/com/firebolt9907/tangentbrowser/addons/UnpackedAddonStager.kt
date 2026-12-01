package com.firebolt9907.tangentbrowser.addons

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import java.io.File
import java.io.IOException
import java.util.UUID

/**
 * Stages a user-picked SAF folder (`OpenDocumentTree`) into an app-owned cache directory so
 * Gecko's `AddonManager.installTemporaryAddon(nsIFile)` can read its `manifest.json` and extension
 * files without storage permissions.
 *
 * Staged copies live under `cacheDir/unpacked_extensions/` and are wiped on process startup
 * ([cleanupAll]) as well as when an extension is unloaded/replaced, matching "until restart".
 */
internal object UnpackedAddonStager {
    private const val STAGING_DIR_NAME = "unpacked_extensions"
    private const val MAX_DEPTH = 32
    private const val MAX_FILES = 10_000
    private const val MAX_TOTAL_BYTES = 128L * 1024 * 1024 // 128 MiB
    private const val COPY_BUFFER_BYTES = 16 * 1024

    private data class TreeChild(
        val documentId: String,
        val displayName: String,
        val mimeType: String,
    )

    private class StagingBudget {
        var fileCount = 0
        var totalBytes = 0L
    }

    fun cleanupAll(context: Context) {
        File(context.cacheDir, STAGING_DIR_NAME).deleteRecursively()
    }

    fun stageTree(context: Context, treeUri: Uri): File {
        val treeDocId = runCatching { DocumentsContract.getTreeDocumentId(treeUri) }.getOrNull()
            ?.takeIf { it.isNotBlank() }
            ?: throw IllegalArgumentException("Invalid extension folder selection")

        val resolver = context.contentResolver
        val rootChildren = queryChildren(resolver, treeUri, treeDocId)
        val hasManifest = rootChildren.any {
            it.mimeType != DocumentsContract.Document.MIME_TYPE_DIR && it.displayName == "manifest.json"
        }
        if (!hasManifest) {
            throw IllegalArgumentException("Selected folder does not contain manifest.json")
        }

        val stagingRoot = File(context.cacheDir, STAGING_DIR_NAME)
        val targetDir = File(stagingRoot, UUID.randomUUID().toString())
        if (!targetDir.mkdirs() && !targetDir.isDirectory) {
            throw IOException("Could not create staging directory")
        }

        val budget = StagingBudget()
        return try {
            copyChildren(resolver, treeUri, rootChildren, targetDir, depth = 0, budget = budget)
            targetDir
        } catch (t: Throwable) {
            targetDir.deleteRecursively()
            throw t
        }
    }

    private fun copyChildren(
        resolver: ContentResolver,
        treeUri: Uri,
        children: List<TreeChild>,
        parentDir: File,
        depth: Int,
        budget: StagingBudget,
    ) {
        if (depth > MAX_DEPTH) {
            throw IllegalArgumentException("Extension folder nesting is too deep")
        }
        val parentCanonical = parentDir.canonicalPath
        val prefix = if (parentCanonical.endsWith(File.separator)) parentCanonical else "$parentCanonical${File.separator}"

        for (child in children) {
            if (!isSafeRelativeSegment(child.displayName)) {
                throw IllegalArgumentException("Invalid file name in extension folder: ${child.displayName}")
            }
            val dest = File(parentDir, child.displayName)
            if (!dest.canonicalPath.startsWith(prefix)) {
                throw IllegalArgumentException("Invalid path in extension folder: ${child.displayName}")
            }

            if (child.mimeType == DocumentsContract.Document.MIME_TYPE_DIR) {
                if (!dest.mkdirs() && !dest.isDirectory) {
                    throw IOException("Could not create directory ${child.displayName}")
                }
                val nested = queryChildren(resolver, treeUri, child.documentId)
                copyChildren(resolver, treeUri, nested, dest, depth + 1, budget)
            } else {
                budget.fileCount++
                if (budget.fileCount > MAX_FILES) {
                    throw IllegalArgumentException("Extension folder has too many files (max $MAX_FILES)")
                }
                val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, child.documentId)
                copyDocumentToFile(resolver, docUri, dest, child.displayName, budget)
            }
        }
    }

    private fun copyDocumentToFile(
        resolver: ContentResolver,
        docUri: Uri,
        dest: File,
        displayName: String,
        budget: StagingBudget,
    ) {
        val input = resolver.openInputStream(docUri)
            ?: throw IOException("Could not read $displayName")
        val buffer = ByteArray(COPY_BUFFER_BYTES)
        input.use { inStream ->
            dest.outputStream().use { outStream ->
                while (true) {
                    val read = inStream.read(buffer)
                    if (read <= 0) break
                    budget.totalBytes += read
                    if (budget.totalBytes > MAX_TOTAL_BYTES) {
                        throw IllegalArgumentException("Extension folder exceeds 128 MB staging limit")
                    }
                    outStream.write(buffer, 0, read)
                }
            }
        }
    }

    private fun queryChildren(
        resolver: ContentResolver,
        treeUri: Uri,
        parentDocId: String,
    ): List<TreeChild> {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
        )
        val result = mutableListOf<TreeChild>()
        resolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
            val idCol = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
            val nameCol = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
            val mimeCol = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE)
            if (idCol < 0 || nameCol < 0 || mimeCol < 0) return@use
            while (cursor.moveToNext()) {
                val docId = cursor.getString(idCol) ?: continue
                val name = cursor.getString(nameCol) ?: continue
                val mime = cursor.getString(mimeCol).orEmpty()
                result += TreeChild(documentId = docId, displayName = name, mimeType = mime)
            }
        }
        return result
    }

    internal fun isSafeRelativeSegment(name: String): Boolean {
        if (name.isEmpty() || name == "." || name == "..") return false
        if (name.contains('/') || name.contains('\\') || name.contains('\u0000')) return false
        return true
    }
}
