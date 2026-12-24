// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import android.content.res.Resources
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.g7link.android.R
import app.g7link.android.ui.theme.AgentPalette
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.LocalAppFonts
import app.g7link.android.ui.theme.MONO_FEATURES
import app.g7link.android.ui.theme.mono
import app.g7link.core.AgentClause
import app.g7link.core.AgentDetailOf
import app.g7link.core.AgentDiffDoc
import app.g7link.core.AgentDiffKind
import app.g7link.core.AgentDiffNote
import app.g7link.core.AgentItem
import app.g7link.core.AgentRow
import app.g7link.core.AgentRowKind
import app.g7link.core.AgentRowStatus
import app.g7link.core.AgentSummary
import app.g7link.core.AgentTokClass
import app.g7link.core.AgentToolClass
import app.g7link.core.AgentToolLabel

/** Lines of output and diff rows a thread shows before "Show all" opens them full-screen. */
private const val INLINE_OUTPUT_LINES = 12
private const val INLINE_DIFF_ROWS = 40

// ---- What the agent did: lines ----

/** A line's gutter: the disclosure when it opens, then its glyph. */
@Composable
internal fun Gutter(open: Boolean?, icon: ImageVector?, tint: Color) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Box(Modifier.width(GUTTER), contentAlignment = Alignment.Center) {
        if (open != null) {
            Disclosure(open, muted)
        }
    }
    Spacer(Modifier.width(4.dp))
    if (icon != null) Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(GLYPH)) else Spacer(Modifier.width(GLYPH))
    Spacer(Modifier.width(8.dp))
}

/** The glyph of a kind of step (the desktop's choices, from G7Glyphs). */
internal fun classIcon(cls: AgentToolClass?): ImageVector = when (cls) {
    AgentToolClass.COMMAND -> G7Icons.terminal
    AgentToolClass.EDIT -> G7Icons.edit
    AgentToolClass.READ -> G7Icons.text
    AgentToolClass.SEARCH -> G7Icons.search
    AgentToolClass.WEB -> G7Icons.globe
    AgentToolClass.AGENT -> G7Icons.sparkle
    AgentToolClass.TASKS -> G7Icons.clipboardList
    AgentToolClass.PLAN -> G7Icons.clipboardList
    AgentToolClass.MCP, AgentToolClass.OTHER, null -> G7Icons.apps
}

/** The template a step's line is said with, by its kind and state (contract §P9, reconcile file); null: its name alone. */
private fun toolTemplate(cls: AgentToolClass, status: AgentRowStatus): Int? = when (cls) {
    AgentToolClass.COMMAND -> when (status) {
        AgentRowStatus.RUNNING -> R.string.agents_tool_running
        AgentRowStatus.OK -> R.string.agents_tool_ran
        AgentRowStatus.FAILED -> R.string.agents_tool_failed
        AgentRowStatus.DENIED -> R.string.agents_tool_denied
        AgentRowStatus.STOPPED -> R.string.agents_tool_stopped
        AgentRowStatus.ASKING -> R.string.agents_tool_wants_run
    }
    AgentToolClass.EDIT -> when (status) {
        AgentRowStatus.RUNNING -> R.string.agents_tool_editing
        AgentRowStatus.OK -> R.string.agents_tool_edited
        AgentRowStatus.FAILED -> R.string.agents_tool_edit_failed
        AgentRowStatus.DENIED -> R.string.agents_tool_edit_denied
        AgentRowStatus.STOPPED -> R.string.agents_tool_edit_stopped
        AgentRowStatus.ASKING -> R.string.agents_tool_wants_edit
    }
    AgentToolClass.READ -> when (status) {
        AgentRowStatus.RUNNING -> R.string.agents_tool_reading
        AgentRowStatus.OK -> R.string.agents_tool_read
        AgentRowStatus.FAILED -> R.string.agents_tool_read_failed
        AgentRowStatus.DENIED -> R.string.agents_tool_denied
        AgentRowStatus.STOPPED -> R.string.agents_tool_read_stopped
        AgentRowStatus.ASKING -> R.string.agents_tool_wants_read
    }
    AgentToolClass.SEARCH -> when (status) {
        AgentRowStatus.RUNNING -> R.string.agents_tool_searching
        AgentRowStatus.OK -> R.string.agents_tool_searched
        AgentRowStatus.FAILED -> R.string.agents_tool_search_failed
        AgentRowStatus.DENIED -> R.string.agents_tool_denied
        AgentRowStatus.STOPPED -> R.string.agents_tool_search_stopped
        AgentRowStatus.ASKING -> R.string.agents_tool_wants_use
    }
    AgentToolClass.WEB -> when (status) {
        AgentRowStatus.RUNNING -> R.string.agents_tool_web_searching
        AgentRowStatus.OK -> R.string.agents_tool_web_searched
        AgentRowStatus.FAILED -> R.string.agents_tool_web_failed
        AgentRowStatus.DENIED -> R.string.agents_tool_denied
        AgentRowStatus.STOPPED -> R.string.agents_tool_stopped
        AgentRowStatus.ASKING -> R.string.agents_tool_wants_use
    }
    AgentToolClass.MCP, AgentToolClass.AGENT, AgentToolClass.TASKS, AgentToolClass.OTHER, AgentToolClass.PLAN ->
        if (status == AgentRowStatus.ASKING) R.string.agents_tool_wants_use else null
}

/**
 * A step's line in words: "Ran cargo build", the command or file in the code
 * face, coloured by the render crate's runs over it when [tokStyle] is given
 * (a command as shell, a path's folder muted and its name in ink, §2.6).
 */
internal fun toolLabelText(
    resources: Resources,
    label: AgentToolLabel,
    status: AgentRowStatus,
    monoStyle: SpanStyle,
    tokStyle: ((AgentTokClass) -> SpanStyle)? = null,
): AnnotatedString {
    val code = when (label.toolClass) {
        AgentToolClass.COMMAND, AgentToolClass.EDIT, AgentToolClass.READ, AgentToolClass.SEARCH, AgentToolClass.WEB -> true
        AgentToolClass.MCP, AgentToolClass.AGENT, AgentToolClass.TASKS, AgentToolClass.OTHER, AgentToolClass.PLAN -> false
    }
    val target = when {
        !code -> AnnotatedString(label.target)
        tokStyle != null && label.toks.isNotEmpty() -> buildAnnotatedString {
            withStyle(monoStyle) { append(AgentText.runs(label.target, label.toks, tokStyle)) }
        }
        else -> AnnotatedString(label.target, monoStyle)
    }
    val more = label.more.toInt()
    val subject = if (more > 0) {
        AgentText.format(resources.getQuantityString(R.plurals.agents_tool_and_more, more), target, AnnotatedString(more.toString()))
    } else {
        target
    }
    val template = toolTemplate(label.toolClass, status) ?: return subject
    return AgentText.format(resources.getString(template), subject)
}

/** A clause of a group's summary: "Ran 2 commands", or its second form ("ran 2 commands"). */
private fun clauseText(resources: Resources, clause: AgentClause, second: Boolean): String {
    val id = when (clause.toolClass) {
        AgentToolClass.COMMAND -> if (second) R.plurals.agents_clause_commands_lower else R.plurals.agents_clause_commands
        AgentToolClass.EDIT -> if (second) R.plurals.agents_clause_changed_lower else R.plurals.agents_clause_changed
        AgentToolClass.READ -> if (second) R.plurals.agents_clause_read_lower else R.plurals.agents_clause_read
        AgentToolClass.SEARCH -> if (second) R.plurals.agents_clause_searched_lower else R.plurals.agents_clause_searched
        AgentToolClass.WEB -> if (second) R.plurals.agents_clause_web_lower else R.plurals.agents_clause_web
        AgentToolClass.MCP, AgentToolClass.AGENT, AgentToolClass.TASKS, AgentToolClass.OTHER, AgentToolClass.PLAN ->
            if (second) R.plurals.agents_clause_tools_lower else R.plurals.agents_clause_tools
    }
    val count = clause.count.toInt()
    return resources.getQuantityString(id, count, count)
}

/** A group's line: one clause, two ("Ran 2 commands and changed 1 file"), or two and the rest counted. */
internal fun summaryText(resources: Resources, summary: AgentSummary): String {
    val first = clauseText(resources, summary.first, second = false)
    val next = summary.second ?: return first
    val second = clauseText(resources, next, second = true)
    val others = summary.others.toInt()
    return if (others > 0) {
        resources.getQuantityString(R.plurals.agents_summary_others, others, first, second, others)
    } else {
        resources.getString(R.string.agents_summary_two, first, second)
    }
}

/** A time as the fold says it: "12s", "2m 14s", "1h 03m". */
internal fun durationText(resources: Resources, ms: Long): String {
    val worked = AgentText.worked(ms)
    return when {
        worked.hours > 0L -> resources.getString(R.string.agents_dur_hours, worked.hours, worked.minutes)
        worked.minutes > 0L -> resources.getString(R.string.agents_dur_minutes, worked.minutes, worked.seconds)
        else -> resources.getString(R.string.agents_dur_seconds, worked.seconds)
    }
}

/** "+11 −2" in the diff's colours. */
@Composable
internal fun Counts(adds: Long, dels: Long, style: TextStyle = MaterialTheme.typography.labelMedium) {
    val p = agentPalette()
    val fonts = LocalAppFonts.current
    Text(
        buildAnnotatedString {
            withStyle(SpanStyle(color = p.syntaxInserted)) { append("+$adds") }
            append(' ')
            withStyle(SpanStyle(color = p.syntaxDeleted)) { append("−$dels") }
        },
        style = style.mono(fonts),
        maxLines = 1,
    )
}

/** A step's line. Long-press offers Copy of what it ran or touched. */
@Composable
internal fun ToolRow(row: AgentRow, kind: AgentRowKind.Tool, item: AgentItem?, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val p = agentPalette()
    val resources = LocalResources.current
    val fonts = LocalAppFonts.current
    val openable = kind.hasDetail || kind.hasOutput
    var menu by remember { mutableStateOf(false) }
    val label = remember(kind.label, kind.status, resources, fonts, p) {
        toolLabelText(resources, kind.label, kind.status, SpanStyle(fontFamily = fonts.mono, fontFeatureSettings = MONO_FEATURES)) {
            AgentColours.tokStyle(it, p)
        }
    }
    // The glyph in its kind's tint, the way G7 draws every feature glyph; red when it failed (§2.6).
    val tint = when (kind.status) {
        AgentRowStatus.FAILED -> AgentColours.toolStatus(kind.status, p)
        AgentRowStatus.RUNNING, AgentRowStatus.OK, AgentRowStatus.DENIED, AgentRowStatus.STOPPED, AgentRowStatus.ASKING ->
            AgentColours.toolGlyph(kind.label.toolClass, p)
    }
    val source = item?.tool?.let { tool -> tool.detail?.takeIf { it.isNotBlank() } ?: tool.path ?: tool.title } ?: kind.label.target
    Box {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 34.dp)
                .clip(RoundedCornerShape(6.dp))
                .combinedClickable(
                    role = Role.Button,
                    onClick = { if (openable) actions.toggle(row.key) },
                    onLongClick = { menu = true },
                ),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Gutter(open = if (openable) kind.open else null, icon = classIcon(kind.label.toolClass), tint = tint)
            val style = MaterialTheme.typography.bodyMedium
            // In ink while it runs, asks or failed; muted once it's settled.
            val color = when (kind.status) {
                AgentRowStatus.FAILED, AgentRowStatus.RUNNING, AgentRowStatus.ASKING -> scheme.onSurface
                AgentRowStatus.OK, AgentRowStatus.DENIED, AgentRowStatus.STOPPED -> scheme.onSurfaceVariant
            }
            if (kind.status == AgentRowStatus.RUNNING) {
                BandText(label, style, color, Modifier.weight(1f))
            } else {
                Text(label, style = style, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            }
            val edit = kind.label.toolClass == AgentToolClass.EDIT && (kind.adds > 0u || kind.dels > 0u)
            if (edit) {
                Spacer(Modifier.width(10.dp))
                Counts(kind.adds.toLong(), kind.dels.toLong())
            } else if (kind.label.toolClass == AgentToolClass.COMMAND && kind.ms >= 1_000L) {
                // A command's time once it ran a second or more (reconcile file, item 3).
                Spacer(Modifier.width(10.dp))
                Text(durationText(resources, kind.ms), style = MaterialTheme.typography.labelMedium, color = scheme.onSurfaceVariant, maxLines = 1)
            }
            ToolStatusGlyph(kind.status, kind.label.toolClass, p)
        }
        CopyMenu(expanded = menu, onDismiss = { menu = false }) { actions.copy(source) }
    }
}

/**
 * A step's status at the end of its line (§2.6): ok a check (commands only),
 * failed an x, running a ring, asking a question mark, stopped a square,
 * denied a muted x; always a glyph and a colour, never colour alone.
 */
@Composable
private fun ToolStatusGlyph(status: AgentRowStatus, cls: AgentToolClass, p: AgentPalette) {
    val color = AgentColours.toolStatus(status, p)
    val icon = when (status) {
        AgentRowStatus.OK -> if (AgentColours.showsOk(cls)) G7Icons.check else null
        AgentRowStatus.FAILED, AgentRowStatus.DENIED -> G7Icons.close
        AgentRowStatus.ASKING -> G7Icons.help
        AgentRowStatus.STOPPED -> G7Icons.stop
        AgentRowStatus.RUNNING -> null
    }
    if (status == AgentRowStatus.RUNNING) {
        Spacer(Modifier.width(8.dp))
        CircularProgressIndicator(Modifier.size(11.dp), color = color, strokeWidth = 1.5.dp)
    } else if (icon != null) {
        Spacer(Modifier.width(8.dp))
        Icon(icon, contentDescription = null, tint = color, modifier = Modifier.size(13.dp))
    }
}

/** A one-item menu: Copy. */
@Composable
private fun CopyMenu(expanded: Boolean, onDismiss: () -> Unit, onCopy: () -> Unit) {
    DropdownMenu(expanded = expanded, onDismissRequest = onDismiss) {
        DropdownMenuItem(
            text = { Text(stringResource(R.string.agents_copy)) },
            leadingIcon = { Icon(AgentGlyphs.copy, contentDescription = null, modifier = Modifier.size(16.dp)) },
            onClick = {
                onDismiss()
                onCopy()
            },
        )
    }
}

/** Under an open step: its whole command with the folder, its edit, or the end of its output. */
@Composable
internal fun DetailRow(row: AgentRow, kind: AgentRowKind.Detail, context: RowsContext, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val p = agentPalette()
    val fonts = LocalAppFonts.current
    val card = Modifier
        .fillMaxWidth()
        .padding(start = LABEL_X)
        .clip(RoundedCornerShape(8.dp))
        .background(p.groundCode)
    when (val of = kind.of) {
        is AgentDetailOf.Command -> Column(card) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(start = 10.dp, end = 4.dp, top = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                FolderLabel(context.folder, Modifier.weight(1f))
                CopyButton { actions.copy(of.text) }
            }
            // The command as shell (§2.5); plain when it was too long to colour.
            val command = remember(of.text, of.lines, p) {
                if (of.lines.isEmpty()) AnnotatedString(of.text) else AgentText.codeLines(of.lines) { AgentColours.tokStyle(it, p) }
            }
            SelectionContainer {
                Text(
                    command,
                    style = MaterialTheme.typography.bodySmall.mono(fonts).copy(fontSize = 12.5.sp, lineHeight = 19.sp),
                    color = p.syntaxPlain,
                    modifier = Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, bottom = 10.dp),
                )
            }
        }
        is AgentDetailOf.Diff -> {
            val path = context.items[row.itemId]?.tool?.path
            val heading = editHeading(of.edit.toInt(), of.edits.toInt(), path)
            Column(card.clickable(role = Role.Button) { actions.diff(heading.orEmpty(), of.doc) }) {
                if (heading != null) {
                    Text(
                        heading,
                        style = MaterialTheme.typography.labelSmall,
                        color = scheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 10.dp, end = 10.dp, top = 8.dp),
                    )
                }
                DiffView(of.doc, wrap = true, maxRows = INLINE_DIFF_ROWS, modifier = Modifier.padding(vertical = 4.dp))
                if (diffRows(of.doc) > INLINE_DIFF_ROWS || of.doc.more) {
                    SmallTextButton(stringResource(R.string.agents_show_all), onClick = { actions.diff(heading.orEmpty(), of.doc) })
                }
            }
        }
        is AgentDetailOf.Output -> {
            // Lines that report an error, a warning or a pass, and places, marked (§3.1.4); the rest muted.
            val (tail, cutHere) = remember(of.text, of.lines, p) {
                AgentText.markedTail(of.text, of.lines, INLINE_OUTPUT_LINES) { AgentColours.tokStyle(it, p) }
            }
            Column(card.clickable(role = Role.Button) { actions.output(row.itemId) }) {
                if (of.cut || cutHere) {
                    Text(
                        stringResource(R.string.agents_output_last_lines),
                        style = MaterialTheme.typography.labelSmall,
                        color = scheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 10.dp, end = 10.dp, top = 8.dp),
                    )
                }
                Text(
                    tail,
                    style = MaterialTheme.typography.bodySmall.mono(fonts).copy(fontSize = 12.sp, lineHeight = 18.sp),
                    color = scheme.onSurfaceVariant,
                    modifier = Modifier.fillMaxWidth().padding(10.dp),
                )
                if (cutHere) SmallTextButton(stringResource(R.string.agents_show_all), onClick = { actions.output(row.itemId) })
            }
        }
    }
}

/** "Edit 1 of 3 · hold.rs" over a file's edits; the file's name alone over one; nothing over a step's own. */
@Composable
private fun editHeading(edit: Int, edits: Int, path: String?): String? {
    val name = path?.takeIf { it.isNotBlank() }?.let { AgentText.splitPath(it).second }
    val of = if (edits > 1) stringResource(R.string.agents_edit_of, edit, edits) else null
    return listOfNotNull(of, if (edits > 0) name else null).joinToString(" · ").ifEmpty { null }
}

/** The folder's label with its glyph: never a path. */
@Composable
internal fun FolderLabel(folder: String, modifier: Modifier = Modifier) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Icon(G7Icons.folder, contentDescription = null, tint = muted, modifier = Modifier.size(12.dp))
        Text(folder, style = MaterialTheme.typography.labelSmall, color = muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** How many rows a diff has in all. */
internal fun diffRows(doc: AgentDiffDoc): Int = doc.files.sumOf { it.rows.size }

/**
 * A diff: hunk headers, then lines on the add and remove colours with their
 * changed words marked; line numbers only when the diff has them (reconcile
 * file, item 5). [wrap]: long lines wrap (the phone's rule); else it scrolls
 * sideways. At most [maxRows] rows.
 */
@Composable
internal fun DiffView(doc: AgentDiffDoc, wrap: Boolean, modifier: Modifier = Modifier, maxRows: Int = Int.MAX_VALUE) {
    val scheme = MaterialTheme.colorScheme
    val p = agentPalette()
    val fonts = LocalAppFonts.current
    val style = MaterialTheme.typography.bodySmall.mono(fonts).copy(fontSize = 12.5.sp, lineHeight = 20.sp)
    // Plain text on the washes, the added row the lighter one; word marks are backgrounds, a removed one struck (§2.7).
    val addBg = p.diffAddRow.color.copy(alpha = p.diffAddRow.alpha)
    val delBg = p.diffDelRow.color.copy(alpha = p.diffDelRow.alpha)
    val addMark = p.diffAddWord.color.copy(alpha = p.diffAddWord.alpha)
    val delMark = p.diffDelWord.color.copy(alpha = p.diffDelWord.alpha)
    var left = maxRows
    Column(modifier.fillMaxWidth().then(if (wrap) Modifier else Modifier.horizontalScroll(rememberScrollState()))) {
        for (file in doc.files) {
            if (left <= 0) break
            if (doc.files.size > 1 && file.path.isNotEmpty()) {
                Text(
                    file.path,
                    style = style,
                    color = scheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.StartEllipsis,
                    modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                )
            }
            if (file.note == AgentDiffNote.BINARY && file.rows.isEmpty()) {
                // Git called it binary: no rows to show.
                Text(
                    stringResource(R.string.agents_diff_binary),
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                )
                left--
                continue
            }
            val numbers = file.rows.any { it.oldNo > 0u || it.newNo > 0u }
            for (row in file.rows) {
                if (left-- <= 0) break
                if (row.kind == AgentDiffKind.HUNK) {
                    Text(
                        row.text,
                        style = style.copy(fontSize = 11.5.sp),
                        color = p.diffHunk,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.fillMaxWidth().background(p.diffHunkGround).padding(horizontal = 10.dp, vertical = 4.dp),
                    )
                    continue
                }
                val (bg, mark, sign, signColor) = when (row.kind) {
                    AgentDiffKind.ADD -> DiffLook(addBg, addMark, "+", p.diffAddSign)
                    AgentDiffKind.DEL -> DiffLook(delBg, delMark, "−", p.diffDelSign)
                    AgentDiffKind.CONTEXT, AgentDiffKind.HUNK -> DiffLook(Color.Transparent, Color.Transparent, "", p.diffLineNo)
                }
                val struck = row.kind == AgentDiffKind.DEL
                val text = remember(row.text, row.marks, mark, struck) {
                    buildAnnotatedString {
                        append(row.text)
                        for (m in row.marks) {
                            val start = m.start.toInt().coerceIn(0, row.text.length)
                            val end = (m.start.toLong() + m.len.toLong()).toInt().coerceIn(start, row.text.length)
                            if (end > start) {
                                addStyle(SpanStyle(background = mark, textDecoration = if (struck) TextDecoration.LineThrough else null), start, end)
                            }
                        }
                    }
                }
                Row(Modifier.fillMaxWidth().background(bg)) {
                    if (numbers) {
                        LineNumber(row.oldNo.toInt(), style, p.diffLineNo)
                        LineNumber(row.newNo.toInt(), style, p.diffLineNo)
                    }
                    Text(sign, style = style, color = signColor, textAlign = TextAlign.Center, modifier = Modifier.width(18.dp))
                    Text(text, style = style, color = p.diffText, softWrap = wrap, modifier = Modifier.padding(end = 10.dp))
                }
            }
        }
    }
}

private data class DiffLook(val background: Color, val mark: Color, val sign: String, val signColor: Color)

@Composable
private fun LineNumber(number: Int, style: TextStyle, color: Color) {
    Text(
        if (number > 0) number.toString() else "",
        style = style,
        color = color,
        textAlign = TextAlign.End,
        maxLines = 1,
        modifier = Modifier.width(30.dp).padding(end = 4.dp),
    )
}
