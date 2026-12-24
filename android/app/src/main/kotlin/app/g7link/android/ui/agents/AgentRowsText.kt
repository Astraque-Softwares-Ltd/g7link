// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.LocalAppFonts
import app.g7link.android.ui.theme.mono
import app.g7link.core.AgentAlertKind
import app.g7link.core.AgentAlign
import app.g7link.core.AgentBlock
import app.g7link.core.AgentBlockKind
import app.g7link.core.AgentItem
import app.g7link.core.AgentMarker
import app.g7link.core.AgentRow
import app.g7link.core.AgentRowKind
import app.g7link.core.AgentSpan
import app.g7link.core.AgentTable
import kotlinx.coroutines.delay

// ---- What the agent said: Markdown blocks ----

/** Agent text's look: the body size of the design (16 on about 1.45). */
@Composable
private fun bodyStyle(): TextStyle = MaterialTheme.typography.bodyLarge.copy(lineHeight = 23.sp)

@Composable
private fun textLook(): AgentText.Look {
    val p = agentPalette()
    val fonts = LocalAppFonts.current
    return remember(p, fonts) {
        // Inline code is coral on its chip; a path the turn changed is its folder muted and its name in ink (§2.8).
        AgentText.Look(
            mono = fonts.mono,
            link = p.proseLink,
            codeBackground = p.groundChip,
            inlineCode = p.proseInlineCode,
            pathDir = p.syntaxDir,
            pathFile = p.syntaxFile,
        )
    }
}

/** The image glyph an image's alt text follows: the image itself is never loaded. */
@Composable
private fun imageGlyph(): Map<String, InlineTextContent> {
    val tint = MaterialTheme.colorScheme.primary
    return remember(tint) {
        mapOf(
            AgentText.IMAGE_GLYPH to InlineTextContent(Placeholder(1.1.em, 1.em, PlaceholderVerticalAlign.TextCenter)) {
                Icon(G7Icons.photo, contentDescription = null, tint = tint, modifier = Modifier.size(14.dp))
            },
        )
    }
}

/** Styled text of a block or cell, with its links and image glyphs. */
@Composable
private fun StyledText(
    text: String,
    spans: List<AgentSpan>,
    style: TextStyle,
    actions: RowActions,
    modifier: Modifier = Modifier,
    color: Color = Color.Unspecified,
    softWrap: Boolean = true,
    textAlign: TextAlign? = null,
) {
    val look = textLook()
    val shown = remember(text, spans, look, actions) {
        AgentText.styled(text, spans, look) { span ->
            val start = span.start.toInt().coerceIn(0, text.length)
            val end = (span.start.toLong() + span.len.toLong()).toInt().coerceIn(start, text.length)
            actions.link(span, text.substring(start, end))
        }
    }
    Text(
        shown,
        style = style,
        color = color,
        softWrap = softWrap,
        textAlign = textAlign,
        inlineContent = if (spans.any { it.style.image }) imageGlyph() else emptyMap(),
        modifier = modifier,
    )
}

@Composable
internal fun BlockRow(row: AgentRow, kind: AgentRowKind.Block, item: AgentItem?, actions: RowActions) {
    val block = kind.block
    // A turn's final answer: long-press offers Copy and Fork from here (board 20).
    val acted = row.acts != null
    Column(
        Modifier
            .fillMaxWidth()
            .then(if (acted) Modifier.combinedClickable(onClick = {}, onLongClick = { actions.messageActions(row) }) else Modifier),
    ) {
        Quoted(block.quote.toInt()) {
            when (val blockKind = block.kind) {
                is AgentBlockKind.Paragraph -> if (acted) {
                    StyledText(block.text, block.spans, bodyStyle(), actions, Modifier.fillMaxWidth())
                } else {
                    SelectionContainer {
                        StyledText(block.text, block.spans, bodyStyle(), actions, Modifier.fillMaxWidth())
                    }
                }
                is AgentBlockKind.Heading -> {
                    val big = blockKind.level.toInt() <= 2
                    // Levels 1 and 2 have a lavender rule at the start; a heading is never coloured text (§2.8).
                    val rule = agentPalette().proseHeadingRule
                    Row(Modifier.fillMaxWidth().padding(top = 4.dp).height(IntrinsicSize.Min)) {
                        if (big) {
                            Box(Modifier.width(2.dp).fillMaxHeight().background(rule))
                            Spacer(Modifier.width(10.dp))
                        }
                        SelectionContainer(Modifier.weight(1f)) {
                            StyledText(
                                block.text,
                                block.spans,
                                MaterialTheme.typography.titleMedium.copy(
                                    fontSize = if (big) 16.5.sp else 14.5.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    lineHeight = if (big) 22.sp else 20.sp,
                                ),
                                actions,
                                Modifier.fillMaxWidth(),
                            )
                        }
                    }
                }
                is AgentBlockKind.ListItem -> ListItemBlock(block, actions)
                is AgentBlockKind.Code -> CodeBlock(row.key, block, actions)
                is AgentBlockKind.Table -> block.table?.let { TableBlock(it, actions) }
                is AgentBlockKind.Rule -> Box(
                    Modifier.fillMaxWidth().padding(vertical = 6.dp).height(1.dp).background(MaterialTheme.colorScheme.outlineVariant),
                )
                is AgentBlockKind.Alert -> AlertBlock(blockKind.alert, block, actions)
            }
        }
        if (kind.last && item?.truncated == true) {
            Row(
                modifier = Modifier.padding(top = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Icon(G7Icons.info, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size(13.dp))
                Text(stringResource(R.string.agents_cut_short), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

/** A block inside [levels] block quotes: one bar per level. */
@Composable
private fun Quoted(levels: Int, content: @Composable () -> Unit) {
    if (levels <= 0) {
        content()
        return
    }
    val bar = MaterialTheme.colorScheme.outline
    Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min)) {
        repeat(levels.coerceAtMost(4)) {
            Box(Modifier.width(2.dp).fillMaxHeight().background(bar))
            Spacer(Modifier.width(10.dp))
        }
        Box(Modifier.weight(1f)) { content() }
    }
}

@Composable
private fun ListItemBlock(block: AgentBlock, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val p = agentPalette()
    val style = bodyStyle()
    Row(Modifier.fillMaxWidth().padding(start = 16.dp * block.depth.toInt().coerceAtMost(8)), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.width(18.dp).height(22.dp), contentAlignment = Alignment.Center) {
            when (val marker = block.marker) {
                is AgentMarker.Bullet -> Box(Modifier.size(4.dp).clip(CircleShape).background(p.proseListMarker))
                is AgentMarker.Number -> Text("${marker.number}.", style = style, color = p.proseListMarker, maxLines = 1)
                is AgentMarker.Todo -> Box(Modifier.size(10.dp).border(1.5.dp, scheme.outline, CircleShape))
                is AgentMarker.Done -> Icon(G7Icons.check, contentDescription = null, tint = p.proseDoneBox, modifier = Modifier.size(14.dp))
                is AgentMarker.None -> Unit
            }
        }
        SelectionContainer(Modifier.weight(1f)) {
            StyledText(block.text, block.spans, style, actions)
        }
    }
}

@Composable
private fun AlertBlock(alert: AgentAlertKind, block: AgentBlock, actions: RowActions) {
    val p = agentPalette()
    val (tint, icon, title) = when (alert) {
        AgentAlertKind.NOTE -> Triple(p.proseAlertNote, G7Icons.info, R.string.agents_alert_note)
        AgentAlertKind.TIP -> Triple(p.proseAlertTip, G7Icons.lightbulb, R.string.agents_alert_tip)
        AgentAlertKind.IMPORTANT -> Triple(p.proseAlertImportant, G7Icons.info, R.string.agents_alert_important)
        AgentAlertKind.WARNING -> Triple(p.proseAlertWarning, AgentGlyphs.warning, R.string.agents_alert_warning)
        AgentAlertKind.CAUTION -> Triple(p.proseAlertCaution, AgentGlyphs.warning, R.string.agents_alert_caution)
    }
    Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min)) {
        Box(Modifier.width(2.dp).fillMaxHeight().background(tint))
        Column(Modifier.weight(1f).padding(start = 10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(14.dp))
                Text(stringResource(title), style = MaterialTheme.typography.labelLarge, color = tint)
            }
            if (block.text.isNotEmpty()) {
                SelectionContainer { StyledText(block.text, block.spans, bodyStyle(), actions) }
            }
        }
    }
}

/**
 * A code block: its language word, Wrap and Copy (the source as written), and
 * its lines coloured by the render crate's token classes (§2.4); scrolled
 * sideways unless wrapped. A language we have no colours for is shown plain.
 * A language the render crate guessed (no word on the fence) is named like a
 * written one (§2.5).
 */
@Composable
private fun CodeBlock(key: String, block: AgentBlock, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val p = agentPalette()
    val fonts = LocalAppFonts.current
    var wrap by rememberSaveable(key) { mutableStateOf(false) }
    val shown = remember(block.lines, block.text, p) {
        if (block.lines.isEmpty()) {
            AnnotatedString(block.text.trimEnd('\n'))
        } else {
            AgentText.codeLines(block.lines) { AgentColours.tokStyle(it, p) }
        }
    }
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(p.groundCode),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().height(40.dp).padding(start = 12.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(block.lang, style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant, maxLines = 1, modifier = Modifier.weight(1f))
            SmallTextButton(
                label = stringResource(R.string.agents_wrap),
                selected = wrap,
                onClick = { wrap = !wrap },
            )
            CopyButton { actions.copy(block.text) }
        }
        val codeStyle = MaterialTheme.typography.bodySmall.mono(fonts).copy(fontSize = 12.5.sp, lineHeight = 19.sp)
        SelectionContainer {
            Text(
                shown,
                style = codeStyle,
                color = p.syntaxPlain,
                softWrap = wrap,
                modifier = Modifier
                    .fillMaxWidth()
                    .then(if (wrap) Modifier else Modifier.horizontalScroll(rememberScrollState()))
                    .padding(start = 12.dp, end = 12.dp, bottom = 10.dp),
            )
        }
    }
}

/** A small text button in a code block's or a card's header. */
@Composable
internal fun SmallTextButton(label: String, onClick: () -> Unit, selected: Boolean = false, icon: ImageVector? = null) {
    val scheme = MaterialTheme.colorScheme
    val color = if (selected) scheme.primary else scheme.onSurfaceVariant
    Row(
        modifier = Modifier
            .heightIn(min = 36.dp)
            .clip(RoundedCornerShape(6.dp))
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (icon != null) Icon(icon, contentDescription = null, tint = color, modifier = Modifier.size(15.dp))
        Text(label, style = MaterialTheme.typography.labelMedium, color = color, maxLines = 1)
    }
}

/** Copy, then "Copied" for a moment. */
@Composable
internal fun CopyButton(onCopy: () -> Unit) {
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(copied) {
        if (copied) {
            delay(COPIED_MS)
            copied = false
        }
    }
    SmallTextButton(
        label = stringResource(if (copied) R.string.agents_copied else R.string.agents_copy),
        icon = AgentGlyphs.copy,
        onClick = {
            onCopy()
            copied = true
        },
    )
}

/**
 * A table in a grid that scrolls sideways, its header first; rows past the
 * render crate's bound counted under it ("12 more rows").
 */
@Composable
private fun TableBlock(table: AgentTable, actions: RowActions) {
    val scheme = MaterialTheme.colorScheme
    val columns = table.columns.toInt().coerceAtLeast(1)
    val rowCount = (table.cells.size + columns - 1) / columns
    val line = scheme.outlineVariant
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.horizontalScroll(rememberScrollState())) {
            for (column in 0 until columns) {
                val align = when (table.align.getOrNull(column)) {
                    AgentAlign.RIGHT -> TextAlign.End
                    AgentAlign.CENTER -> TextAlign.Center
                    AgentAlign.LEFT, AgentAlign.NONE, null -> TextAlign.Start
                }
                Column(Modifier.width(IntrinsicSize.Max)) {
                    for (r in 0 until rowCount) {
                        val cell = table.cells.getOrNull(r * columns + column)
                        val header = cell?.header == true
                        Box(
                            Modifier
                                .fillMaxWidth()
                                .drawBehind {
                                    val y = size.height - 0.5.dp.toPx()
                                    drawLine(line, Offset(0f, y), Offset(size.width, y), 1.dp.toPx())
                                }
                                .padding(horizontal = 10.dp, vertical = 6.dp),
                        ) {
                            if (cell != null) {
                                StyledText(
                                    // A cell is one line: a hard break inside it reads as a space.
                                    cell.text.replace('\n', ' '),
                                    cell.spans,
                                    if (header) MaterialTheme.typography.labelMedium else MaterialTheme.typography.bodyMedium,
                                    actions,
                                    Modifier.fillMaxWidth(),
                                    color = if (header) agentPalette().proseTableHeader else Color.Unspecified,
                                    softWrap = false,
                                    textAlign = align,
                                )
                            } else {
                                Text("", style = MaterialTheme.typography.bodyMedium)
                            }
                        }
                    }
                }
            }
        }
        if (table.moreRows > 0u) {
            val more = table.moreRows.toInt()
            Text(
                pluralStringResource(R.plurals.agents_table_more, more, more),
                style = MaterialTheme.typography.bodySmall,
                color = scheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 6.dp),
            )
        }
    }
}

/** Puts [text] on the clipboard; true when Android shows its own confirmation (13 and later). */
internal fun copyToClipboard(context: Context, text: String): Boolean {
    val manager = context.getSystemService(ClipboardManager::class.java) ?: return false
    manager.setPrimaryClip(ClipData.newPlainText("G7 Link", text))
    return Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
}

/** Copy from a click: [onCopied] says so where Android doesn't (before 13). Stable while the context is. */
@Composable
internal fun rememberCopy(onCopied: () -> Unit): (String) -> Unit {
    val context = LocalContext.current
    val said by rememberUpdatedState(onCopied)
    return remember(context) {
        { text -> if (!copyToClipboard(context, text)) said() }
    }
}

private const val COPIED_MS = 1_500L
