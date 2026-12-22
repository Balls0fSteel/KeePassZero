package app.keepasszero.fill.ui

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.editableText
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString

/**
 * A secure text field draws dots, but gives accessibility services the typed text itself.
 * This gives them the dots too, as the system's own password fields do.
 */
fun Modifier.concealed(state: TextFieldState): Modifier = semantics {
    editableText = AnnotatedString("•".repeat(state.text.length))
}
