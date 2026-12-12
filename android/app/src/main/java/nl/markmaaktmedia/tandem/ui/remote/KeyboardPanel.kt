package nl.markmaaktmedia.tandem.ui.remote

import androidx.compose.foundation.background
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.ui.theme.TandemIcons

private val FieldHeight = 48.dp

/** Round at the ends while it is one line, like the pill it was; with more lines the corners stay that round. */
private val FieldShape = RoundedCornerShape(FieldHeight / 2)

/** The lines the field grows to before it scrolls: enough to read back a sentence, not so many that it covers the screen. */
private const val FIELD_LINES = 4
private val ModHeight = 40.dp
private val KeyHeight = 44.dp

private class ModifierKey(val bit: Int, val icon: @Composable () -> Painter, val label: Int)

/**
 * A typing field and the keys a phone keyboard does not have.
 *
 * Text goes across as it is typed. The keys below are the ones a Mac needs and a phone
 * does not show: escape and tab, the arrows, delete and enter, and the four modifiers.
 * A modifier is down while a finger holds it and up when that finger lets go, like the
 * key on a real keyboard: hold Cmd with one thumb and type C with the other.
 *
 * While the other side is locked what is typed is its password, so the field shows dots
 * and asks the phone keyboard for a password: no suggestions, nothing learnt.
 */
@Composable
fun KeyboardPanel(
    mods: Int,
    /** A modifier went down ([Boolean] true) or came up. */
    onHoldMod: (Int, Boolean) -> Unit,
    onText: (String) -> Unit,
    onKey: (Short) -> Unit,
    modifier: Modifier = Modifier,
    /** The modifiers and the keys under the field. A phone does nothing with them, so for a phone only the field is there. */
    keys: Boolean = true,
    /** The other side is locked, so what is typed is a password: hidden in the field and kept out of the phone keyboard. */
    secret: Boolean = false,
) {
    // What is typed since the last Enter: the line the computer is still being given. Enter sends it off, so it leaves the field,
    // whichever Enter it is: the one on the phone keyboard or the one below.
    var line by remember { mutableStateOf(TextFieldValue("")) }
    val enter = {
        onKey(MacKeys.RETURN)
        line = TextFieldValue("")
    }
    // A password left in the field must not turn readable when the lock goes (a finger on the Mac unlocks it as well),
    // so the field empties whenever that changes. Only the field: the computer keeps what it was given.
    LaunchedEffect(secret) { line = TextFieldValue("") }
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        TypingField(line, { line = it }, onText, onKey, enter, secret)
        if (keys) {
            ModifierKeys(mods, onHoldMod)
            KeyCluster(onKey, enter)
        }
    }
}

private const val MOST_KEPT = 2000
private const val TAIL_KEPT = 1000

/**
 * Only cuts off what scrolled out of view long ago, so it is never seen, and not while the phone keyboard
 * is composing a word or the cursor stands somewhere else.
 */
internal fun keptTail(field: TextFieldValue): TextFieldValue {
    if (field.text.length <= MOST_KEPT || field.composition != null || field.selection.end != field.text.length) return field
    val tail = field.text.takeLast(TAIL_KEPT)
    return TextFieldValue(tail, TextRange(tail.length))
}

/** What is left of the field after an Enter typed into it: the line that went to the computer leaves, what came after it stays. */
internal fun afterEnter(field: TextFieldValue): TextFieldValue {
    val cut = field.text.lastIndexOf('\n') + 1
    if (cut == 0) return field
    val rest = field.text.substring(cut)
    return TextFieldValue(rest, TextRange((field.selection.end - cut).coerceIn(0, rest.length)))
}

@Composable
private fun TypingField(
    value: TextFieldValue,
    onValue: (TextFieldValue) -> Unit,
    onText: (String) -> Unit,
    onKey: (Short) -> Unit,
    onEnter: () -> Unit,
    secret: Boolean,
) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }

    // What is typed goes straight across and stays in view: a long line wraps onto a few more, and past those the field scrolls
    // along with the cursor. A keyboard that types its Enter as a new line gives the computer its Enter all the same.
    BasicTextField(
        value = value,
        onValueChange = { new ->
            val edit = TextDiff.between(value.text, new.text)
            repeat(edit.deleted) { onKey(MacKeys.DELETE) }
            if (edit.inserted.isNotEmpty()) onText(edit.inserted)
            onValue(if ('\n' in edit.inserted) afterEnter(new) else keptTail(new))
        },
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = FieldHeight)
            .clip(FieldShape)
            .background(MaterialTheme.colorScheme.surfaceContainerHigh)
            .focusRequester(focus)
            // A phone keyboard sends backspace as a key event when the field is empty,
            // and there is nothing in the field to delete, so it has to be passed on.
            .onPreviewKeyEvent { event ->
                if (event.key == Key.Backspace && value.text.isEmpty()) {
                    if (event.type == KeyEventType.KeyDown) onKey(MacKeys.DELETE)
                    true
                } else {
                    false
                }
            },
        minLines = 1,
        maxLines = FIELD_LINES,
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = MaterialTheme.colorScheme.onSurface),
        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
        visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
            keyboardType = if (secret) KeyboardType.Password else KeyboardType.Text,
            imeAction = ImeAction.Send,
        ),
        keyboardActions = KeyboardActions(onSend = { onEnter() }),
        decorationBox = { field ->
            Box(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp), contentAlignment = Alignment.CenterStart) {
                if (value.text.isEmpty()) {
                    Text(
                        stringResource(if (secret) R.string.remote_type_hint_secret else R.string.remote_type_hint),
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.7f),
                        maxLines = 1,
                    )
                }
                field()
            }
        },
    )
}

@Composable
private fun ModifierKeys(mods: Int, onHold: (Int, Boolean) -> Unit) {
    val keys = listOf(
        ModifierKey(Mods.SHIFT, { TandemIcons.KeyShift }, R.string.remote_mod_shift),
        ModifierKey(Mods.CTRL, { TandemIcons.KeyControl }, R.string.remote_mod_ctrl),
        ModifierKey(Mods.OPTION, { TandemIcons.KeyOption }, R.string.remote_mod_option),
        ModifierKey(Mods.COMMAND, { TandemIcons.KeyCommand }, R.string.remote_mod_command),
    )
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(JoinGap)) {
        keys.forEachIndexed { index, key ->
            val armed = mods and key.bit != 0
            val label = stringResource(key.label)
            GroupButton(
                press = rememberPressState(),
                height = ModHeight,
                joins = Joins.row(index, keys.size),
                // A held key rounds out fully and turns solid, which is the same thing a
                // selected button in a connected group does, so it reads as "on".
                colors = if (armed) GroupTone.selected() else GroupTone.neutral(),
                round = armed,
                modifier = Modifier.weight(1f),
                description = label,
                onDown = { onHold(key.bit, true) },
                // Also when the finger slides off or the panel goes: a key is never left down.
                onUp = { onHold(key.bit, false) },
            ) { tint ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(key.icon(), null, tint = tint, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(4.dp))
                    Text(label, style = MaterialTheme.typography.labelMedium, color = tint, maxLines = 1)
                }
            }
        }
    }
}

/**
 * Escape and tab on the left, the arrows as an inverted T in the middle, delete over
 * enter on the right. That is where a Mac keyboard has them, so the hand already
 * knows the layout.
 */
@Composable
private fun KeyCluster(onKey: (Short) -> Unit, onEnter: () -> Unit) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Column(Modifier.weight(1.15f), verticalArrangement = Arrangement.spacedBy(JoinGap)) {
            TextKey(stringResource(R.string.remote_key_esc), Joins.column(0, 2), MacKeys.ESCAPE, onKey)
            TextKey(stringResource(R.string.remote_key_tab), Joins.column(1, 2), MacKeys.TAB, onKey)
        }

        Column(Modifier.weight(3f), verticalArrangement = Arrangement.spacedBy(JoinGap)) {
            Row(horizontalArrangement = Arrangement.spacedBy(JoinGap)) {
                Spacer(Modifier.weight(1f))
                IconKey(TandemIcons.KeyUp, R.string.remote_key_up, Joins(false, false, true, true), MacKeys.UP, onKey, Modifier.weight(1f))
                Spacer(Modifier.weight(1f))
            }
            Row(horizontalArrangement = Arrangement.spacedBy(JoinGap)) {
                IconKey(TandemIcons.KeyLeft, R.string.remote_key_left, Joins(false, true, true, false), MacKeys.LEFT, onKey, Modifier.weight(1f))
                IconKey(TandemIcons.KeyDown, R.string.remote_key_down, Joins(true, true, true, true), MacKeys.DOWN, onKey, Modifier.weight(1f))
                IconKey(TandemIcons.KeyRight, R.string.remote_key_right, Joins(true, false, false, true), MacKeys.RIGHT, onKey, Modifier.weight(1f))
            }
        }

        Column(Modifier.weight(2.2f), verticalArrangement = Arrangement.spacedBy(JoinGap)) {
            IconKey(TandemIcons.Backspace, R.string.remote_key_delete, Joins.column(0, 2), MacKeys.DELETE, onKey, Modifier.fillMaxWidth())
            val label = stringResource(R.string.remote_key_enter)
            GroupButton(
                press = rememberPressState(),
                height = KeyHeight,
                joins = Joins.column(1, 2),
                colors = GroupTone.accent(),
                modifier = Modifier.fillMaxWidth(),
                description = label,
                onDown = { onEnter() },
            ) { tint ->
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(TandemIcons.Enter, null, tint = tint, modifier = Modifier.size(22.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(label, style = MaterialTheme.typography.labelLarge, color = tint, maxLines = 1)
                }
            }
        }
    }
}

@Composable
private fun TextKey(label: String, joins: Joins, code: Short, onKey: (Short) -> Unit) {
    GroupButton(
        press = rememberPressState(),
        height = KeyHeight,
        joins = joins,
        colors = GroupTone.neutral(),
        modifier = Modifier.fillMaxWidth(),
        description = label,
        onDown = { onKey(code) },
    ) { tint ->
        Text(label, style = MaterialTheme.typography.labelLarge, color = tint, maxLines = 1)
    }
}

/** A key that repeats while it is held, like the arrows and delete of a real keyboard. */
@Composable
private fun IconKey(
    icon: Painter,
    label: Int,
    joins: Joins,
    code: Short,
    onKey: (Short) -> Unit,
    modifier: Modifier,
) {
    GroupButton(
        press = rememberPressState(),
        height = KeyHeight,
        joins = joins,
        colors = GroupTone.neutral(),
        modifier = modifier,
        description = stringResource(label),
        onDown = { onKey(code) },
        onRepeat = { onKey(code) },
    ) { tint ->
        Icon(icon, null, tint = tint, modifier = Modifier.size(22.dp))
    }
}
