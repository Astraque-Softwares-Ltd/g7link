// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The asset the build copies from the workspace's TRADEMARKS.md (android/app/build.gradle.kts). */
private const val TRADEMARKS_ASSET = "TRADEMARKS.md"

/** A piece of a notice as the dialog draws it, read from its Markdown by [parseNotice]. */
internal sealed interface NoticeBlock {
    data class Heading(val level: Int, val text: String) : NoticeBlock

    data class Paragraph(val text: String) : NoticeBlock

    data class Bullet(val text: String) : NoticeBlock

    /** A table's row: its first cell, then each other cell under its column's heading. */
    data class Entry(val title: String, val fields: List<Pair<String, String>>) : NoticeBlock
}

private val HEADING = Regex("^(#{1,6})\\s+(.*?)\\s*#*\\s*$")
private val BULLET = Regex("^[-*+]\\s+(.*)$")
private val SEPARATOR_CELL = Regex("^:?-+:?$")
private val UNESCAPED_PIPE = Regex("(?<!\\\\)\\|")
private val LINK = Regex("\\[([^\\]]*)]\\(([^)\\s]*)\\)")

/**
 * The text a reader sees for inline Markdown: links as "text (url)", without bold or code marks.
 * Underscores stay, since addresses and file names have them.
 */
internal fun plainInline(text: String): String =
    LINK.replace(text) { match ->
        val (label, url) = match.destructured
        if (label.isBlank() || label == url) url else "$label ($url)"
    }
        .replace("**", "")
        .replace("`", "")
        .replace("\\|", "|")
        .trim()

private fun cells(line: String): List<String> =
    line.trim().removePrefix("|").let { if (it.endsWith("|") && !it.endsWith("\\|")) it.dropLast(1) else it }
        .split(UNESCAPED_PIPE)
        .map { plainInline(it) }

/**
 * A Markdown notice (TRADEMARKS.md) as blocks a phone can show: headings, paragraphs with their
 * lines joined, bullets with their indented continuations, and each table row as an [NoticeBlock.Entry]
 * rather than a grid too wide for the screen.
 */
internal fun parseNotice(markdown: String): List<NoticeBlock> {
    val blocks = ArrayList<NoticeBlock>()
    val paragraph = StringBuilder()
    var bullet: StringBuilder? = null
    val table = ArrayList<List<String>>()

    fun flush() {
        if (paragraph.isNotEmpty()) blocks += NoticeBlock.Paragraph(paragraph.toString())
        paragraph.clear()
        bullet?.let { blocks += NoticeBlock.Bullet(it.toString()) }
        bullet = null
        if (table.isNotEmpty()) {
            val header = table.getOrNull(1)?.takeIf { row -> row.all { SEPARATOR_CELL.matches(it) } }?.let { table[0] }
            for (row in if (header != null) table.drop(2) else table) {
                val title = row.firstOrNull().orEmpty()
                val fields = row.drop(1).mapIndexedNotNull { i, cell ->
                    cell.takeIf { it.isNotEmpty() }?.let { header?.getOrNull(i + 1).orEmpty() to it }
                }
                if (title.isNotEmpty() || fields.isNotEmpty()) blocks += NoticeBlock.Entry(title, fields)
            }
            table.clear()
        }
    }

    for (line in markdown.lines()) {
        val trimmed = line.trim()
        // An indented line continues what is open, whatever it starts with.
        val indented = line.isNotEmpty() && line[0].isWhitespace()
        val heading = if (indented) null else HEADING.matchEntire(trimmed)
        val item = if (indented) null else BULLET.matchEntire(trimmed)
        when {
            trimmed.isEmpty() -> flush()
            trimmed.startsWith("|") -> {
                if (table.isEmpty()) flush()
                table += cells(trimmed)
            }
            heading != null -> {
                flush()
                blocks += NoticeBlock.Heading(heading.groupValues[1].length, plainInline(heading.groupValues[2]))
            }
            item != null -> {
                flush()
                bullet = StringBuilder(plainInline(item.groupValues[1]))
            }
            else -> {
                val text = plainInline(trimmed)
                val open = bullet
                when {
                    open != null -> open.append(' ').append(text)
                    table.isNotEmpty() -> {
                        flush()
                        paragraph.append(text)
                    }
                    else -> {
                        if (paragraph.isNotEmpty()) paragraph.append(' ')
                        paragraph.append(text)
                    }
                }
            }
        }
    }
    flush()
    return blocks
}

/**
 * The logos the app shows and their credits (TRADEMARKS.md, shipped with the app), as text that
 * scrolls and can be selected to copy a source or a licence's address.
 */
@Composable
internal fun LogoCreditsDialog(onDismiss: () -> Unit) {
    val context = LocalContext.current
    val blocks by produceState<List<NoticeBlock>?>(null, context) {
        value = withContext(Dispatchers.IO) {
            runCatching {
                context.assets.open(TRADEMARKS_ASSET).bufferedReader().use { it.readText() }
            }.map(::parseNotice).getOrDefault(emptyList())
        }
    }
    val scheme = MaterialTheme.colorScheme
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = scheme.surfaceContainerHigh,
        title = { Text(stringResource(R.string.settings_logos_credits)) },
        text = {
            LazyColumn(Modifier.fillMaxWidth().heightIn(max = 480.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items(blocks.orEmpty()) { block -> SelectionContainer { NoticeBlockView(block) } }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.action_done)) }
        },
    )
}

@Composable
private fun NoticeBlockView(block: NoticeBlock) {
    val type = MaterialTheme.typography
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    when (block) {
        is NoticeBlock.Heading -> Text(
            block.text,
            style = if (block.level <= 2) type.titleMedium else type.titleSmall,
            modifier = Modifier.padding(top = 8.dp),
        )
        is NoticeBlock.Paragraph -> Text(block.text, style = type.bodyMedium)
        is NoticeBlock.Bullet -> Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("•", style = type.bodyMedium)
            Text(block.text, style = type.bodyMedium)
        }
        is NoticeBlock.Entry -> Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            if (block.title.isNotEmpty()) Text(block.title, style = type.bodyMedium.copy(fontWeight = FontWeight.SemiBold))
            for ((label, value) in block.fields) {
                Text(
                    buildAnnotatedString {
                        if (label.isNotEmpty()) {
                            withStyle(SpanStyle(fontWeight = FontWeight.Medium)) { append(label) }
                            append(": ")
                        }
                        append(value)
                    },
                    style = type.bodySmall,
                    color = muted,
                )
            }
        }
    }
}
