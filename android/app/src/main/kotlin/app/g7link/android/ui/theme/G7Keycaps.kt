// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.theme

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp

/** Whether the theme shows dark: keycaps and wells shade differently on a light ground. */
@Composable
@ReadOnlyComposable
private fun g7ShowsDark(): Boolean = MaterialTheme.colorScheme.background.luminance() < 0.5f

/**
 * A keycap's body: a raised face on a darker edge, with a soft shadow under
 * it. [pressed] sinks the face onto its edge; [selected] (a key latched on)
 * tints it in the accent and holds it part way down; [ready] (something waits
 * for this key) rings it in the accent with a faint glow. [face] replaces the
 * face's color, and its edge is darkened from it.
 */
@Composable
fun G7KeycapSurface(
    pressed: Boolean,
    modifier: Modifier = Modifier,
    selected: Boolean = false,
    ready: Boolean = false,
    shape: Shape = RoundedCornerShape(14.dp),
    edge: Dp = 5.dp,
    face: Color = Color.Unspecified,
    contentColor: Color = Color.Unspecified,
    contentPadding: PaddingValues = PaddingValues(0.dp),
    content: @Composable BoxScope.() -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    val dark = g7ShowsDark()
    val ownFace = face != Color.Unspecified
    val restFace = if (ownFace) face else scheme.surfaceContainerHigh
    val faceColor = if (selected && !ownFace) lerp(restFace, scheme.primary, 0.16f) else restFace
    val edgeColor = lerp(
        faceColor,
        Color.Black,
        when {
            !dark -> 0.24f
            selected || ownFace -> 0.5f
            else -> 0.7f
        },
    )
    // The face's top catches the light: a 1 dp line along its upper edge.
    val litFace = Color.White.copy(alpha = if (dark) 0.09f else 0.6f).compositeOver(faceColor)
    val accentRing = selected || ready
    val fg = when {
        contentColor != Color.Unspecified -> contentColor
        accentRing -> scheme.primary
        else -> scheme.onSurface
    }
    val shadow = Shadow(
        radius = 6.dp,
        color = Color.Black,
        offset = DpOffset(0.dp, 3.dp),
        alpha = if (dark) 0.45f else 0.14f,
    )
    val glow = if (ready) Shadow(radius = 10.dp, color = scheme.primary, alpha = 0.35f) else null
    val travel = when {
        pressed -> edge - 1.dp
        selected -> minOf(2.dp, edge - 1.dp)
        else -> 0.dp
    }
    val sink = animateDpAsState(
        targetValue = travel,
        animationSpec = if (LocalReducedMotion.current) snap<Dp>() else tween<Dp>(durationMillis = 60),
        label = "KeycapPress",
    )
    Box(modifier = modifier, propagateMinConstraints = true) {
        Box(
            Modifier
                .matchParentSize()
                .padding(top = edge)
                .then(if (glow != null) Modifier.dropShadow(shape, glow) else Modifier)
                .dropShadow(shape, shadow)
                .background(edgeColor, shape),
        )
        Box(
            modifier = Modifier
                .padding(bottom = edge)
                .offset { IntOffset(0, sink.value.roundToPx()) }
                .clip(shape)
                .background(litFace)
                .drawWithCache {
                    val outline = shape.createOutline(size, layoutDirection, this)
                    val lift = 1.dp.toPx()
                    onDrawBehind { translate(top = lift) { drawOutline(outline, faceColor) } }
                }
                .then(if (accentRing) Modifier.border(1.dp, scheme.primary, shape) else Modifier)
                .padding(contentPadding),
            contentAlignment = Alignment.Center,
        ) {
            CompositionLocalProvider(LocalContentColor provides fg) { content() }
        }
    }
}

/**
 * A raised key that goes down under the finger: mouse buttons, special keys,
 * quick actions. [selected] is a key latched on (a held modifier, a mode);
 * [ready] is a key with something waiting for it; [onLongClick] is a second
 * action on a hold. The caller plays any haptics.
 */
@Composable
fun G7Keycap(
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    onLongClick: (() -> Unit)? = null,
    enabled: Boolean = true,
    selected: Boolean = false,
    ready: Boolean = false,
    corner: Dp = 14.dp,
    edge: Dp = 5.dp,
    role: Role = Role.Button,
    contentDescription: String? = null,
    contentPadding: PaddingValues = PaddingValues(horizontal = 8.dp),
    content: @Composable BoxScope.() -> Unit,
) {
    val interactions = remember { MutableInteractionSource() }
    val pressed by interactions.collectIsPressedAsState()
    val description = contentDescription
    G7KeycapSurface(
        pressed = pressed && enabled,
        selected = selected,
        ready = ready,
        shape = RoundedCornerShape(corner),
        edge = edge,
        contentPadding = contentPadding,
        modifier = modifier
            .combinedClickable(
                interactionSource = interactions,
                indication = null,
                enabled = enabled,
                role = role,
                onLongClick = onLongClick,
                hapticFeedbackEnabled = false,
                onClick = onClick,
            )
            .semantics {
                this.selected = selected || ready
                if (description != null) this.contentDescription = description
            }
            .then(if (enabled) Modifier else Modifier.alpha(0.45f)),
        content = content,
    )
}

/** A [G7Keycap] with a one-line label in the app's mono face. */
@Composable
fun G7Keycap(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    onLongClick: (() -> Unit)? = null,
    enabled: Boolean = true,
    selected: Boolean = false,
    ready: Boolean = false,
    corner: Dp = 14.dp,
    edge: Dp = 5.dp,
    role: Role = Role.Button,
    contentDescription: String? = null,
    style: TextStyle = MaterialTheme.typography.labelLarge,
    contentPadding: PaddingValues = PaddingValues(horizontal = 8.dp),
) {
    G7Keycap(
        onClick = onClick,
        modifier = modifier,
        onLongClick = onLongClick,
        enabled = enabled,
        selected = selected,
        ready = ready,
        corner = corner,
        edge = edge,
        role = role,
        contentDescription = contentDescription,
        contentPadding = contentPadding,
    ) {
        Text(label, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** A rounded-square [G7Keycap] with an icon in its tint, for a row of quick actions. */
@Composable
fun G7IconKeycap(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    tint: Color = Color.Unspecified,
    enabled: Boolean = true,
    selected: Boolean = false,
) {
    G7Keycap(
        onClick = onClick,
        modifier = modifier,
        enabled = enabled,
        selected = selected,
        corner = 18.dp,
        contentDescription = contentDescription,
        contentPadding = PaddingValues(0.dp),
    ) {
        Icon(
            imageVector = icon,
            contentDescription = null,
            tint = if (selected || tint == Color.Unspecified) LocalContentColor.current else tint,
            modifier = Modifier.size(22.dp),
        )
    }
}

/**
 * A sunken well, as the touchpad is: a ground a shade under the screen's with
 * its top edge in shadow. [dots] lays a faint grid over it, and [outline] rings
 * its inside in that color.
 */
@Composable
fun G7Well(
    modifier: Modifier = Modifier,
    shape: Shape = RoundedCornerShape(22.dp),
    dots: Boolean = false,
    outline: Color? = null,
    content: @Composable BoxScope.() -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    val dark = g7ShowsDark()
    val ground = lerp(scheme.surface, scheme.surfaceContainer, if (dark) 0.35f else 0.8f)
    val shade = Color.Black.copy(alpha = if (dark) 0.42f else 0.09f)
    val rim = if (dark) Color.White.copy(alpha = 0.035f) else Color.Black.copy(alpha = 0.05f)
    val dot = if (dark) Color.White.copy(alpha = 0.055f) else Color.Black.copy(alpha = 0.06f)
    val density = LocalDensity.current
    // Built once: the touchpad's well changes size on every frame while the keyboard moves.
    val look = remember(density, shade, dot) { WellLook(density, shade, dot) }
    Box(
        modifier = modifier
            .clip(shape)
            .background(ground)
            .drawWithCache {
                val wellOutline = shape.createOutline(size, layoutDirection, this)
                val dotCount = if (dots) look.layDots(size) else 0
                onDrawBehind {
                    drawRect(look.shadeBrush, size = Size(size.width, look.shadeHeight))
                    if (dotCount > 0) {
                        drawContext.canvas.nativeCanvas.drawPoints(look.dots, 0, dotCount * 2, look.dotPaint)
                    }
                    drawOutline(wellOutline, rim, style = look.rimStroke)
                    if (outline != null) drawOutline(wellOutline, outline, style = look.outlineStroke)
                }
            },
        content = content,
    )
}

/** What [G7Well] draws with, so a well that resizes every frame allocates nothing for it. */
private class WellLook(density: Density, shade: Color, dot: Color) {
    val shadeHeight = with(density) { 16.dp.toPx() }
    val shadeBrush = Brush.verticalGradient(listOf(shade, Color.Transparent), startY = 0f, endY = shadeHeight)

    // Strokes are centred on the edge and the clip keeps their inner half.
    val rimStroke = Stroke(width = with(density) { 2.dp.toPx() })
    val outlineStroke = Stroke(width = with(density) { 3.dp.toPx() })
    val dotPaint = android.graphics.Paint().apply {
        isAntiAlias = true
        color = dot.toArgb()
        strokeWidth = with(density) { 1.dp.toPx() }
        strokeCap = android.graphics.Paint.Cap.ROUND
    }
    private val step = with(density) { 18.dp.toPx() }

    /** Dot centres as x, y pairs; it only grows, so shrinking and growing back is free. */
    var dots = FloatArray(0)
        private set

    /** Lays a grid centred in [size] into [dots] and returns how many dots it holds. */
    fun layDots(size: Size): Int {
        if (step <= 0f) return 0
        val columns = (size.width / step).toInt().coerceAtLeast(0)
        val rows = (size.height / step).toInt().coerceAtLeast(0)
        val count = columns * rows
        if (count == 0) return 0
        if (dots.size < count * 2) dots = FloatArray(count * 2)
        val left = (size.width - (columns - 1) * step) / 2f
        val top = (size.height - (rows - 1) * step) / 2f
        var i = 0
        for (row in 0 until rows) {
            for (column in 0 until columns) {
                dots[i++] = left + column * step
                dots[i++] = top + row * step
            }
        }
        return count
    }
}
