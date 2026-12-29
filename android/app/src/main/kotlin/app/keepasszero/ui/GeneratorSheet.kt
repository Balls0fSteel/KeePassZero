package app.keepasszero.ui

import androidx.compose.material3.LocalTextStyle
import app.keepasszero.fill.ui.leftToRight
import android.content.Context
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import app.keepasszero.R
import app.keepasszero.ffi.CharsetProfile
import app.keepasszero.ffi.PassphraseProfile
import app.keepasszero.ffi.PasswordProfile
import app.keepasszero.ffi.VaultException
import app.keepasszero.ffi.generatePassword
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The choices only; a password made with them is never stored. */
internal data class Recipe(
    val isPhrase: Boolean = false,
    val length: Int = 20,
    val lower: Boolean = true,
    val upper: Boolean = true,
    val digits: Boolean = true,
    val symbols: Boolean = true,
    val noLookalikes: Boolean = false,
    val leaveOut: String = "",
    val words: Int = 6,
    val separator: String = "-",
    val capitals: Boolean = false,
    val addDigit: Boolean = false,
) {
    fun profile(): PasswordProfile =
        if (isPhrase) PasswordProfile.Passphrase(PassphraseProfile(words.toUInt(), separator, capitals, addDigit))
        else PasswordProfile.Charset(
            CharsetProfile(
                length = length.toUInt(), lower = lower, upper = upper, digits = digits, symbols = symbols,
                exclude = leaveOut, excludeLookalikes = noLookalikes,
            )
        )

    fun store(context: Context) = context.getSharedPreferences(FILE, Context.MODE_PRIVATE).edit {
        putBoolean("phrase", isPhrase).putInt("length", length).putBoolean("lower", lower).putBoolean("upper", upper)
            .putBoolean("digits", digits).putBoolean("symbols", symbols).putBoolean("noLookalikes", noLookalikes)
            .putString("leaveOut", leaveOut).putInt("words", words).putString("separator", separator)
            .putBoolean("capitals", capitals).putBoolean("addDigit", addDigit)
    }

    companion object {
        private const val FILE = "generator"

        fun stored(context: Context): Recipe = with(context.getSharedPreferences(FILE, Context.MODE_PRIVATE)) {
            Recipe(
                getBoolean("phrase", false), getInt("length", 20), getBoolean("lower", true), getBoolean("upper", true),
                getBoolean("digits", true), getBoolean("symbols", true), getBoolean("noLookalikes", false),
                getString("leaveOut", null).orEmpty(), getInt("words", 6), getString("separator", null) ?: "-",
                getBoolean("capitals", false), getBoolean("addDigit", false),
            )
        }
    }
}

/** What the generator shows. The page holds it, so that turning the phone keeps the password. */
class Generator {
    internal var recipe by mutableStateOf<Recipe?>(null)
    var round by mutableIntStateOf(0)
    var made by mutableStateOf("")
    internal var madeFor: Pair<Recipe, Int>? = null
}

/** Makes a password; [onUse] gets it only when the user takes it with the button that says [use]. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GeneratorSheet(state: Generator, onDismiss: () -> Unit, @StringRes use: Int = R.string.use_password, onUse: (String) -> Unit) {
    val context = LocalContext.current
    var recipe by remember(state) { mutableStateOf(state.recipe ?: Recipe.stored(context)) }
    var round by state::round
    var made by state::made
    LaunchedEffect(recipe, round) {
        state.recipe = recipe
        if (state.madeFor == recipe to round) return@LaunchedEffect
        made = withContext(Dispatchers.Default) {
            try {
                val bytes = generatePassword(recipe.profile())
                bytes.decodeToString().also { bytes.fill(0) }
            } catch (_: VaultException) {
                ""
            }
        }
        state.madeFor = recipe to round
    }
    ModalBottomSheet(
        onDismiss, Modifier.semantics { testTagsAsResourceId = true },
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            // Room for two lines, so that the page does not jump.
            Row(Modifier.padding(horizontal = 16.dp).heightIn(min = 72.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    when {
                        LocalCovered.current -> AnnotatedString("")
                        made.isEmpty() -> AnnotatedString(stringResource(R.string.generator_impossible))
                        else -> passwordText(made)
                    },
                    Modifier.weight(1f).testTag("generated"),
                    style = MaterialTheme.typography.titleLarge.leftToRight(), fontFamily = FontFamily.Monospace,
                )
                IconAction(R.drawable.ic_refresh, stringResource(R.string.generate_again)) { round++ }
            }
            StrengthLine(made, Modifier.padding(horizontal = 16.dp))
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(16.dp)) {
                listOf(R.string.characters, R.string.passphrase).forEachIndexed { index, label ->
                    SegmentedButton(
                        recipe.isPhrase == (index == 1), { recipe = recipe.copy(isPhrase = index == 1) },
                        SegmentedButtonDefaults.itemShape(index, 2),
                    ) { Text(stringResource(label)) }
                }
            }
            if (recipe.isPhrase) {
                Amount(pluralStringResource(R.plurals.word_count, recipe.words, recipe.words), recipe.words, 3..12) {
                    recipe = recipe.copy(words = it)
                }
                OutlinedTextField(
                    recipe.separator, { recipe = recipe.copy(separator = it.take(8)) },
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                    label = { Text(stringResource(R.string.separator)) }, singleLine = true,
                    textStyle = LocalTextStyle.current.leftToRight(),
                )
                SwitchLine(stringResource(R.string.capitals), recipe.capitals) { recipe = recipe.copy(capitals = it) }
                SwitchLine(stringResource(R.string.add_digit), recipe.addDigit) { recipe = recipe.copy(addDigit = it) }
            } else {
                Amount(stringResource(R.string.length_count, recipe.length), recipe.length, 4..64) { recipe = recipe.copy(length = it) }
                SwitchLine(stringResource(R.string.lower), recipe.lower) { recipe = recipe.copy(lower = it) }
                SwitchLine(stringResource(R.string.upper), recipe.upper) { recipe = recipe.copy(upper = it) }
                SwitchLine(stringResource(R.string.digits), recipe.digits) { recipe = recipe.copy(digits = it) }
                SwitchLine(stringResource(R.string.symbols), recipe.symbols) { recipe = recipe.copy(symbols = it) }
                SwitchLine(stringResource(R.string.no_lookalikes), recipe.noLookalikes, stringResource(R.string.no_lookalikes_hint)) {
                    recipe = recipe.copy(noLookalikes = it)
                }
                OutlinedTextField(
                    recipe.leaveOut, { recipe = recipe.copy(leaveOut = it) }, Modifier.fillMaxWidth().padding(horizontal = 16.dp),
                    label = { Text(stringResource(R.string.leave_out)) }, singleLine = true,
                    textStyle = LocalTextStyle.current.leftToRight(),
                )
            }
            Button(
                {
                    recipe.store(context)
                    onUse(made)
                    onDismiss()
                },
                Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 52.dp), enabled = made.isNotEmpty(),
            ) { Text(stringResource(use)) }
        }
    }
}

@Composable
private fun Amount(label: String, value: Int, range: IntRange, onChange: (Int) -> Unit) = Column(Modifier.padding(horizontal = 16.dp)) {
    Text(label, style = MaterialTheme.typography.bodyLarge)
    Slider(
        value.toFloat(), { onChange(it.roundToInt()) }, Modifier.semantics { contentDescription = label },
        valueRange = range.first.toFloat()..range.last.toFloat(),
    )
}
