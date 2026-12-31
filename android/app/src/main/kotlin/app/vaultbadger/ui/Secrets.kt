// Entering and rating passwords.

package app.vaultbadger.ui

import app.vaultbadger.fill.ui.leftToRight
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.text.input.clearText
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import app.vaultbadger.R
import app.vaultbadger.ffi.StrengthEstimate
import app.vaultbadger.ffi.StrengthRating
import app.vaultbadger.ffi.estimateStrength
import app.vaultbadger.fill.ui.concealed
import java.nio.CharBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The text as UTF-8, without a String in between. The caller wipes the result. */
fun utf8(text: CharSequence): ByteArray {
    val buffer = Charsets.UTF_8.encode(CharBuffer.wrap(text))
    val bytes = ByteArray(buffer.remaining())
    buffer.get(bytes)
    buffer.array().fill(0)
    return bytes
}

@OptIn(ExperimentalFoundationApi::class)
fun TextFieldState.wipe() {
    clearText()
    undoState.clearHistory()
}

/** A master password. Typing is hidden until the eye is tapped. */
@Composable
fun MasterPasswordField(
    state: TextFieldState, label: String, modifier: Modifier = Modifier, enabled: Boolean = true,
    error: String? = null, keepsLine: Boolean = false, imeAction: ImeAction = ImeAction.Next, onAction: KeyboardActionHandler? = null,
) {
    var shown by remember { mutableStateOf(false) }
    OutlinedSecureTextField(
        state, modifier.fillMaxWidth().then(if (shown) Modifier else Modifier.concealed(state)), enabled = enabled, label = { Text(label) }, isError = error != null,
        supportingText = if (error == null && !keepsLine) null else ({ Text(error.orEmpty(), Modifier.semantics { liveRegion = LiveRegionMode.Polite }) }),
        textObfuscationMode = if (shown) TextObfuscationMode.Visible else TextObfuscationMode.RevealLastTyped,
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password, imeAction = imeAction),
        onKeyboardAction = onAction,
        textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace).leftToRight(),
        trailingIcon = { RevealAction(shown, label) { shown = !shown } },
    )
}

@Composable
fun RevealAction(shown: Boolean, label: String, modifier: Modifier = Modifier, onClick: () -> Unit) = IconAction(
    if (shown) R.drawable.ic_hide else R.drawable.ic_show,
    stringResource(if (shown) R.string.hide_field else R.string.show_field, label), modifier, onClick = onClick,
)

/** A password on show: digits and other signs have colours of their own, so that it is easier to read off. */
@Composable
fun passwordText(password: String): AnnotatedString {
    val digits = SpanStyle(MaterialTheme.colorScheme.primary)
    val signs = SpanStyle(MaterialTheme.colorScheme.tertiary)
    return buildAnnotatedString {
        password.forEach { one ->
            // The halves of an emoji stay in one piece only without a style between them.
            if (one.isLetter() || one.isSurrogate() || one.isWhitespace()) append(one)
            else withStyle(if (one.isDigit()) digits else signs) { append(one) }
        }
    }
}

val hidden: VisualTransformation = PasswordVisualTransformation()

/** A bar and a word for how hard [password] is to guess. Shows nothing for an empty one. */
@Composable
fun StrengthLine(password: CharSequence, modifier: Modifier = Modifier) {
    val estimate by produceState<StrengthEstimate?>(null, password.toString()) {
        value = if (password.isEmpty()) null else withContext(Dispatchers.Default) {
            val bytes = utf8(password)
            estimateStrength(bytes).also { bytes.fill(0) }
        }
    }
    estimate?.let { StrengthBar(it, modifier) }
}

@Composable
fun StrengthBar(estimate: StrengthEstimate, modifier: Modifier = Modifier) = Column(modifier.fillMaxWidth()) {
    val color = when (estimate.rating) {
        StrengthRating.VERY_WEAK, StrengthRating.WEAK -> MaterialTheme.colorScheme.error
        StrengthRating.FAIR -> MaterialTheme.colorScheme.secondary
        StrengthRating.STRONG, StrengthRating.VERY_STRONG -> MaterialTheme.colorScheme.primary
    }
    LinearProgressIndicator(
        progress = { (estimate.bits / 128).coerceIn(0.03, 1.0).toFloat() },
        Modifier.fillMaxWidth().padding(vertical = 4.dp), color = color,
    )
    Text(
        pluralStringResource(R.plurals.strength_line, estimate.bits.toInt(), stringResource(estimate.rating.words()), estimate.bits.toInt()),
        color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall,
    )
}
