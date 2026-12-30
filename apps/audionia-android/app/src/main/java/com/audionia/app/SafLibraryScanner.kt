package com.audionia.app

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale

data class ScannedMediaItem(
    val uri: String,
    val relativePath: String,
    val displayName: String,
    val mimeType: String,
    val extension: String,
    val sizeBytes: Long,
    val lastModifiedMs: Long,
) {
    fun toJsonObject(): JSONObject = JSONObject().apply {
        put("uri", uri)
        put("relativePath", relativePath)
        put("displayName", displayName)
        put("mimeType", mimeType)
        put("extension", extension)
        put("sizeBytes", sizeBytes)
        put("lastModifiedMs", lastModifiedMs)
    }
}

/**
 * Read-only Storage Access Framework (SAF) multi-root recursive scanner.
 * Discovers supported ebook and audiobook files without modifying user files.
 */
object SafLibraryScanner {
    val SUPPORTED_EXTENSIONS: Set<String> = setOf(
        "epub",
        "fb2",
        "pdf",
        "txt",
        "mp3",
        "m4b",
        "m4a",
        "flac",
        "ogg",
        "opus",
    )

    private val IGNORED_DIRECTORIES: Set<String> = setOf(
        "lost.dir",
        "\$recycle.bin",
        "system volume information",
        "__macosx",
        ".thumbnails",
        ".android_secure",
        ".trash",
        "@eadir",
    )

    private fun isIgnoredDirectory(name: String): Boolean {
        val lower = name.trim().lowercase(Locale.ROOT)
        return lower.startsWith(".") || lower in IGNORED_DIRECTORIES
    }

    private fun isDirectoryMime(mime: String): Boolean {
        return mime == DocumentsContract.Document.MIME_TYPE_DIR || mime == "inode/directory"
    }

    fun scanAllPersistedRoots(context: Context): Map<String, List<ScannedMediaItem>> {
        val resolver = context.contentResolver
        val result = linkedMapOf<String, List<ScannedMediaItem>>()
        for (permission in resolver.persistedUriPermissions) {
            if (!permission.isReadPermission) continue
            val treeUri = permission.uri
            result[treeUri.toString()] = scanTree(resolver, treeUri)
        }
        return result
    }

    fun scanTree(resolver: ContentResolver, treeUri: Uri): List<ScannedMediaItem> {
        val rootDocId = runCatching { DocumentsContract.getTreeDocumentId(treeUri) }.getOrNull()
            ?: return emptyList()
        val items = mutableListOf<ScannedMediaItem>()
        val visited = hashSetOf<String>()
        walkDirectory(resolver, treeUri, rootDocId, "", visited, items)
        return items
    }

    fun itemsToJson(items: List<ScannedMediaItem>): String {
        val array = JSONArray()
        for (item in items) {
            array.put(item.toJsonObject())
        }
        return array.toString()
    }

    private fun walkDirectory(
        resolver: ContentResolver,
        treeUri: Uri,
        documentId: String,
        parentRelativePath: String,
        visitedDocIds: MutableSet<String>,
        out: MutableList<ScannedMediaItem>,
    ) {
        if (!visitedDocIds.add(documentId)) {
            return
        }
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, documentId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        )

        runCatching {
            resolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
                val idIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
                val nameIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
                val mimeIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE)
                val sizeIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_SIZE)
                val modIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_LAST_MODIFIED)

                while (cursor.moveToNext()) {
                    val childId = if (idIdx >= 0) cursor.getString(idIdx) else continue
                    val name = if (nameIdx >= 0) cursor.getString(nameIdx) ?: continue else continue
                    val mime = if (mimeIdx >= 0) cursor.getString(mimeIdx) ?: "" else ""
                    val relPath = if (parentRelativePath.isEmpty()) name else "$parentRelativePath/$name"

                    if (isDirectoryMime(mime)) {
                        if (!isIgnoredDirectory(name)) {
                            walkDirectory(resolver, treeUri, childId, relPath, visitedDocIds, out)
                        }
                        continue
                    }

                    val ext = name.substringAfterLast('.', "").lowercase(Locale.ROOT)
                    if (ext !in SUPPORTED_EXTENSIONS) continue

                    val sizeBytes = if (sizeIdx >= 0 && !cursor.isNull(sizeIdx)) cursor.getLong(sizeIdx) else 0L
                    val lastModifiedMs = if (modIdx >= 0 && !cursor.isNull(modIdx)) cursor.getLong(modIdx) else 0L
                    val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, childId)

                    out.add(
                        ScannedMediaItem(
                            uri = docUri.toString(),
                            relativePath = relPath,
                            displayName = name,
                            mimeType = mime,
                            extension = ext,
                            sizeBytes = sizeBytes,
                            lastModifiedMs = lastModifiedMs,
                        ),
                    )
                }
            }
        }
    }
}
