package com.micrelay.ui

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.micrelay.Phase
import com.micrelay.R

/** Panel: franja de título, borde de 1 dp y sin sombra. */
@Composable
fun Panel(
    title: String,
    modifier: Modifier = Modifier,
    trailing: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val c = Mic.colors
    val shape = RoundedCornerShape(6.dp)
    Column(
        modifier
            .fillMaxWidth()
            .clip(shape)
            .background(c.panel)
            .border(1.dp, c.line, shape),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .background(c.panelHead)
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                title,
                color = c.ink,
                style = TextStyle(fontSize = MicType.section, fontWeight = FontWeight.SemiBold),
                modifier = Modifier.weight(1f),
            )
            if (trailing != null) {
                Spacer(Modifier.width(8.dp))
                trailing()
            }
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(c.line))
        Column(
            Modifier.fillMaxWidth().padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            content = content,
        )
    }
}

/** Estado con su marca (`○ △ × -`), igual que en la PC: nunca se comunica solo con color. */
@Composable
fun StatusBadge(phase: Phase, label: String, modifier: Modifier = Modifier) {
    val c = Mic.colors
    val (bg, ink, dot) = when (phase) {
        Phase.STREAMING -> Triple(c.okBg, c.okInk, c.okDot)
        Phase.CONNECTING -> Triple(c.warnBg, c.warnInk, c.warnDot)
        Phase.RETRYING -> Triple(c.errBg, c.errInk, c.errDot)
        Phase.IDLE -> Triple(c.idleBg, c.idleInk, c.idleDot)
    }
    val mark = when (phase) {
        Phase.STREAMING -> "○"
        Phase.CONNECTING -> "△"
        Phase.RETRYING -> "×"
        Phase.IDLE -> "-"
    }
    val shape = RoundedCornerShape(4.dp)
    Row(
        modifier
            .clip(shape)
            .background(bg)
            .border(1.dp, dot, shape)
            .padding(horizontal = 8.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(mark, color = ink, style = TextStyle(fontSize = MicType.caption, fontWeight = FontWeight.Bold))
        Text(
            label,
            color = ink,
            style = TextStyle(fontSize = MicType.caption, fontWeight = FontWeight.SemiBold),
            maxLines = 1,
        )
    }
}

enum class KeyStyle { Primary, Danger, Ghost }

/** Botón principal, de 48 dp como mínimo. */
@Composable
fun KeyButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    style: KeyStyle = KeyStyle.Primary,
    enabled: Boolean = true,
) {
    val c = Mic.colors
    val shape = RoundedCornerShape(6.dp)
    val bg = when (style) {
        KeyStyle.Primary -> c.shu
        KeyStyle.Danger -> c.errBg
        KeyStyle.Ghost -> c.field
    }
    val borderColor = when (style) {
        KeyStyle.Primary -> Color.Transparent
        KeyStyle.Danger -> c.errDot.copy(alpha = 0.5f)
        KeyStyle.Ghost -> c.lineStrong
    }
    val fg = when (style) {
        KeyStyle.Primary -> c.onShu
        KeyStyle.Danger -> c.errInk
        KeyStyle.Ghost -> c.ink
    }
    Box(
        modifier
            .fillMaxWidth()
            .defaultMinSize(minHeight = 48.dp)
            .alpha(if (enabled) 1f else 0.45f)
            .clip(shape)
            .background(bg)
            .border(1.dp, borderColor, shape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text,
            color = fg,
            style = TextStyle(fontSize = MicType.body, fontWeight = FontWeight.SemiBold),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** Botón compacto para acciones secundarias. */
@Composable
fun PillButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    accent: Boolean = false,
    enabled: Boolean = true,
) {
    val c = Mic.colors
    val shape = RoundedCornerShape(6.dp)
    Box(
        modifier
            .defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
            .alpha(if (enabled) 1f else 0.45f)
            .clip(shape)
            .background(if (accent) c.shu else c.field)
            .border(1.dp, if (accent) Color.Transparent else c.lineStrong, shape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 7.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text,
            color = if (accent) c.onShu else c.ink,
            style = TextStyle(fontSize = MicType.caption, fontWeight = FontWeight.SemiBold),
            maxLines = 1,
        )
    }
}

/** Campo de texto limpio con foco resaltado. */
@Composable
fun MicField(
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String = "",
    enabled: Boolean = true,
    keyboardType: KeyboardType = KeyboardType.Text,
    mono: Boolean = false,
) {
    val c = Mic.colors
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    val shape = RoundedCornerShape(4.dp)
    Box(
        modifier
            .fillMaxWidth()
            .defaultMinSize(minHeight = 48.dp)
            .alpha(if (enabled) 1f else 0.55f)
            .clip(shape)
            .background(c.field)
            .border(if (focused) 1.5.dp else 1.dp, if (focused) c.shu else c.lineStrong, shape)
            .padding(horizontal = 12.dp, vertical = 11.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        if (value.isEmpty() && placeholder.isNotEmpty()) {
            Text(
                placeholder,
                color = c.ink3,
                style = TextStyle(
                    fontSize = MicType.body,
                    fontFamily = if (mono) FontFamily.Monospace else FontFamily.SansSerif,
                ),
            )
        }
        BasicTextField(
            value = value,
            onValueChange = onChange,
            enabled = enabled,
            singleLine = true,
            interactionSource = interaction,
            keyboardOptions = KeyboardOptions(keyboardType = keyboardType),
            cursorBrush = SolidColor(c.shu),
            textStyle = TextStyle(
                color = c.ink,
                fontSize = MicType.body,
                fontFamily = if (mono) FontFamily.Monospace else FontFamily.SansSerif,
            ),
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

/** Control segmentado horizontal moderno. */
@Composable
fun Segmented(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val c = Mic.colors
    val outerShape = RoundedCornerShape(6.dp)
    Row(
        modifier
            .fillMaxWidth()
            .alpha(if (enabled) 1f else 0.5f)
            .clip(outerShape)
            .background(c.field)
            .border(1.dp, c.line, outerShape)
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        options.forEach { (key, label) ->
            val active = key == selected
            val itemShape = RoundedCornerShape(4.dp)
            Box(
                Modifier
                    .weight(1f)
                    .defaultMinSize(minHeight = 48.dp)
                    .clip(itemShape)
                    .background(if (active) c.shu else Color.Transparent)
                    .clickable(enabled = enabled, role = Role.RadioButton) { onSelect(key) }
                    .padding(horizontal = 8.dp, vertical = 8.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    color = if (active) c.onShu else c.ink2,
                    style = TextStyle(
                        fontSize = MicType.body,
                        fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                    ),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** Cuadrícula moderna de opciones tipo chip. */
@Composable
fun OptionGrid(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    perRow: Int = 3,
) {
    val c = Mic.colors
    Column(
        modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.5f),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        options.chunked(perRow).forEach { row ->
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                row.forEach { (key, label) ->
                    val active = key == selected
                    val shape = RoundedCornerShape(4.dp)
                    Box(
                        Modifier
                            .weight(1f)
                            .defaultMinSize(minHeight = 48.dp)
                            .clip(shape)
                            .background(if (active) c.shu else c.field)
                            .border(1.dp, if (active) c.shu else c.line, shape)
                            .clickable(enabled = enabled, role = Role.RadioButton) { onSelect(key) }
                            .padding(horizontal = 8.dp, vertical = 8.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            label,
                            color = if (active) c.onShu else c.ink,
                            style = TextStyle(
                                fontSize = MicType.body,
                                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                            ),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                repeat(perRow - row.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}

/** Lista seleccionable vertical moderna (cámaras, micrófonos). */
@Composable
fun ChoiceList(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val c = Mic.colors
    Column(
        modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.5f),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        options.forEach { (key, label) ->
            val active = key == selected
            val shape = RoundedCornerShape(4.dp)
            Row(
                Modifier
                    .fillMaxWidth()
                    .defaultMinSize(minHeight = 48.dp)
                    .clip(shape)
                    .background(if (active) c.shu.copy(alpha = 0.14f) else c.field)
                    .border(if (active) 1.5.dp else 1.dp, if (active) c.shu else c.line, shape)
                    .clickable(enabled = enabled, role = Role.RadioButton) { onSelect(key) }
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Box(
                    Modifier
                        .size(16.dp)
                        .clip(CircleShape)
                        .border(2.dp, if (active) c.shu else c.ink3, CircleShape),
                    contentAlignment = Alignment.Center,
                ) {
                    if (active) Box(Modifier.size(8.dp).clip(CircleShape).background(c.shu))
                }
                Text(
                    label,
                    color = if (active) c.ink else c.ink2,
                    style = TextStyle(
                        fontSize = MicType.body,
                        fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                    ),
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
fun FormRow(label: String, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            label.uppercase(),
            color = Mic.colors.ink3,
            style = TextStyle(fontSize = MicType.caption, fontWeight = FontWeight.Bold, letterSpacing = 0.8.sp),
        )
        content()
    }
}

@Composable
fun Note(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        color = Mic.colors.ink3,
        style = TextStyle(fontSize = MicType.caption, lineHeight = 18.sp),
        modifier = modifier,
    )
}

@Composable
fun Seal(modifier: Modifier = Modifier) {
    Image(
        painter = painterResource(R.drawable.ic_logo),
        contentDescription = "Mic Relay",
        modifier = modifier.size(38.dp).clip(RoundedCornerShape(4.dp)),
    )
}

@Composable
fun LinkButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    PillButton(text = text, onClick = onClick, modifier = modifier, accent = false, enabled = enabled)
}

/** Barra inferior de navegación de 3 pestañas. */
@Composable
fun BottomTabBar(
    tabs: List<String>,
    selected: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    val c = Mic.colors
    Column(
        modifier
            .fillMaxWidth()
            .background(c.panel)
            .border(1.dp, c.line)
            .navigationBarsPadding(),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 10.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            tabs.forEachIndexed { idx, label ->
                val active = idx == selected
                val shape = RoundedCornerShape(6.dp)
                Box(
                    Modifier
                        .weight(1f)
                        .defaultMinSize(minHeight = 48.dp)
                        .clip(shape)
                        .background(if (active) c.shu.copy(alpha = 0.16f) else Color.Transparent)
                        .clickable(role = Role.Tab) { onSelect(idx) }
                        .padding(horizontal = 8.dp, vertical = 8.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        label,
                        color = if (active) c.shuText else c.ink2,
                        style = TextStyle(
                            fontSize = MicType.body,
                            fontWeight = if (active) FontWeight.Bold else FontWeight.Medium,
                        ),
                        maxLines = 1,
                    )
                }
            }
        }
    }
}
