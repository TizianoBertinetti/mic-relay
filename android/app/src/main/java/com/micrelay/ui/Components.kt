package com.micrelay.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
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
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.micrelay.Phase

private val Square = RoundedCornerShape(2.dp)

/** Recuadro con franja de título en versalitas y una marca roja, como los paneles de la app de la PC. */
@Composable
fun Panel(
    title: String,
    modifier: Modifier = Modifier,
    trailing: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val c = Mic.colors
    Column(modifier.fillMaxWidth().background(c.panel, Square).border(1.dp, c.line, Square)) {
        Row(
            Modifier.fillMaxWidth().height(42.dp).background(c.panelHead).padding(start = 14.dp, end = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.size(6.dp).background(c.shu))
            Spacer(Modifier.width(9.dp))
            Text(
                title.uppercase(),
                color = c.ink,
                style = TextStyle(fontSize = 12.sp, fontWeight = FontWeight.Bold, letterSpacing = 1.sp),
            )
            Spacer(Modifier.weight(1f))
            trailing?.invoke()
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(c.line))
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(14.dp), content = content)
    }
}

/** Luz de estado con texto (nunca solo color). */
@Composable
fun StatusBadge(phase: Phase, text: String, modifier: Modifier = Modifier) {
    val c = Mic.colors
    val (bg, ink, dot) = when (phase) {
        Phase.IDLE -> Triple(c.idleBg, c.idleInk, c.idleDot)
        Phase.CONNECTING -> Triple(c.warnBg, c.warnInk, c.warnDot)
        Phase.STREAMING -> Triple(c.okBg, c.okInk, c.okDot)
        Phase.RETRYING -> Triple(c.errBg, c.errInk, c.errDot)
    }
    Row(
        modifier.background(bg, Square).border(1.dp, c.line, Square).padding(horizontal = 10.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(8.dp).background(dot, CircleShape))
        Spacer(Modifier.width(7.dp))
        Text(text, color = ink, style = TextStyle(fontSize = 12.sp, fontWeight = FontWeight.SemiBold))
    }
}

enum class KeyStyle { Primary, Danger, Ghost }

/** Botón tipo tecla: borde inferior grueso que se "hunde" al apretar. */
@Composable
fun KeyButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    style: KeyStyle = KeyStyle.Primary,
    enabled: Boolean = true,
) {
    val c = Mic.colors
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val (face, edge, ink, border) = when (style) {
        KeyStyle.Primary -> listOf(c.shu, c.shuEdge, c.onShu, c.shuEdge)
        KeyStyle.Danger -> listOf(c.field, c.errDot, c.errInk, c.errDot)
        KeyStyle.Ghost -> listOf(Color.Transparent, c.lineStrong, c.ink2, c.lineStrong)
    }
    val edgeHeight = if (pressed) 1.dp else 3.dp
    Box(
        modifier
            .fillMaxWidth()
            .alpha(if (enabled) 1f else 0.4f)
            .clickable(interactionSource = source, indication = null, enabled = enabled, role = Role.Button, onClick = onClick)
            .background(face, Square)
            .border(1.dp, border, Square)
            .drawBehind {
                val h = edgeHeight.toPx()
                drawRect(edge, topLeft = Offset(0f, size.height - h), size = Size(size.width, h))
            }
            .defaultMinSize(minHeight = 50.dp)
            .padding(bottom = 3.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text,
            color = ink,
            modifier = Modifier.offset(y = if (pressed) 2.dp else 0.dp),
            style = TextStyle(fontSize = 15.sp, fontWeight = FontWeight.SemiBold),
        )
    }
}

/** Selector de opciones excluyentes. */
@Composable
fun Segmented(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val c = Mic.colors
    Row(
        modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.5f).background(c.field, Square)
            .border(1.dp, c.lineStrong, Square).padding(2.dp),
    ) {
        options.forEach { (key, label) ->
            val on = key == selected
            Box(
                Modifier.weight(1f).height(38.dp)
                    .background(if (on) c.rule else Color.Transparent)
                    .clickable(enabled = enabled, role = Role.RadioButton) { onSelect(key) },
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    color = if (on) c.paper else c.ink2,
                    style = TextStyle(fontSize = 14.sp, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal),
                )
            }
        }
    }
}

/** Opciones excluyentes en varias filas (cuando hay más de 4 no entran en una). */
@Composable
fun OptionGrid(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    perRow: Int = 3,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(6.dp)) {
        options.chunked(perRow).forEach { row -> Segmented(row, selected, onSelect, enabled = enabled) }
    }
}

/** Lista de opciones excluyentes, una por fila (para textos largos como nombres de dispositivos). */
@Composable
fun ChoiceList(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val c = Mic.colors
    Column(modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.5f).border(1.dp, c.lineStrong, Square)) {
        options.forEachIndexed { index, (key, label) ->
            val on = key == selected
            if (index > 0) Box(Modifier.fillMaxWidth().height(1.dp).background(c.line))
            Row(
                Modifier.fillMaxWidth().background(if (on) c.panelHead else c.field)
                    .clickable(enabled = enabled, role = Role.RadioButton) { onSelect(key) }
                    .defaultMinSize(minHeight = 46.dp).padding(horizontal = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.size(14.dp).border(1.5.dp, if (on) c.shu else c.lineStrong).padding(3.dp)) {
                    if (on) Box(Modifier.fillMaxSize().background(c.shu))
                }
                Spacer(Modifier.width(12.dp))
                Text(
                    label,
                    color = if (on) c.ink else c.ink2,
                    style = TextStyle(fontSize = 14.sp, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal),
                )
            }
        }
    }
}

/** Fila etiqueta / campo. */
@Composable
fun FormRow(label: String, content: @Composable () -> Unit) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(label, color = Mic.colors.ink2, modifier = Modifier.width(92.dp), style = TextStyle(fontSize = 14.sp))
        Box(Modifier.weight(1f)) { content() }
    }
}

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
    val source = remember { MutableInteractionSource() }
    val focused by source.collectIsFocusedAsState()
    val style = TextStyle(
        color = if (enabled) c.ink else c.ink3,
        fontSize = 15.sp,
        fontFamily = if (mono) FontFamily.Monospace else FontFamily.Default,
    )
    BasicTextField(
        value = value,
        onValueChange = onChange,
        enabled = enabled,
        singleLine = true,
        textStyle = style,
        cursorBrush = SolidColor(c.ai),
        keyboardOptions = KeyboardOptions(keyboardType = keyboardType),
        interactionSource = source,
        modifier = modifier.fillMaxWidth(),
        decorationBox = { inner ->
            Box(
                Modifier.fillMaxWidth().defaultMinSize(minHeight = 46.dp)
                    .background(if (enabled) c.field else c.panelHead, Square)
                    .border(BorderStroke(if (focused) 2.dp else 1.dp, if (focused) c.ai else c.lineStrong), Square)
                    .padding(horizontal = 12.dp),
                contentAlignment = Alignment.CenterStart,
            ) {
                if (value.isEmpty()) Text(placeholder, color = c.ink3, style = style.copy(color = c.ink3))
                inner()
            }
        },
    )
}

/** Aclaración al pie de un panel. */
@Composable
fun Note(text: String, modifier: Modifier = Modifier) {
    Text(text, color = Mic.colors.ink2, modifier = modifier, style = TextStyle(fontSize = 12.sp, lineHeight = 17.sp))
}

/** Sello de la app: cuadrado bermellón con borde interior y una M. */
@Composable
fun Seal(modifier: Modifier = Modifier) {
    val c = Mic.colors
    Box(modifier.size(42.dp).background(c.shu), contentAlignment = Alignment.Center) {
        Box(Modifier.size(34.dp).border(1.5.dp, c.onShu), contentAlignment = Alignment.Center) {
            Text(
                "M",
                color = c.onShu,
                style = TextStyle(fontSize = 20.sp, fontWeight = FontWeight.Bold, fontFamily = FontFamily.Serif),
            )
        }
    }
}

/** Texto tocable, sin recuadro (acciones secundarias: «Cambiar», «Listo»). */
@Composable
fun LinkButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    Text(
        text,
        color = Mic.colors.ai,
        modifier = modifier.alpha(if (enabled) 1f else 0.4f)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 6.dp, vertical = 10.dp),
        style = TextStyle(fontSize = 14.sp, fontWeight = FontWeight.SemiBold),
    )
}

/** Sección plegable: oculta los detalles hasta que se los pide. `boxed` la dibuja como un panel. */
@Composable
fun Collapsible(
    title: String,
    modifier: Modifier = Modifier,
    boxed: Boolean = false,
    content: @Composable ColumnScope.() -> Unit,
) {
    var open by rememberSaveable(title) { mutableStateOf(false) }
    val c = Mic.colors
    val pad = if (boxed) 14.dp else 0.dp
    val outer = if (boxed) modifier.fillMaxWidth().background(c.panel, Square).border(1.dp, c.line, Square)
    else modifier.fillMaxWidth()
    Column(outer) {
        Row(
            Modifier.fillMaxWidth().clickable(role = Role.Button) { open = !open }
                .defaultMinSize(minHeight = 46.dp).padding(horizontal = pad),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(if (open) "▾" else "▸", color = c.ink3, style = TextStyle(fontSize = 14.sp))
            Spacer(Modifier.width(10.dp))
            Text(
                title,
                color = if (boxed) c.ink else c.ink2,
                style = TextStyle(fontSize = 14.sp, fontWeight = if (boxed) FontWeight.SemiBold else FontWeight.Medium),
            )
        }
        if (open) {
            Column(
                Modifier.padding(start = pad, end = pad, bottom = 14.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
                content = content,
            )
        }
    }
}
