package app.vaultbadger.fill.autofill

import android.app.assist.AssistStructure
import android.app.assist.AssistStructure.ViewNode
import android.view.View
import android.view.autofill.AutofillId
import app.vaultbadger.fill.FillTarget
import app.vaultbadger.fill.TrustedBrowsers
import android.content.Context
import java.net.URI

/** Turns Android's picture of a screen into [FormNode]s. */
internal object ScreenReader {
    fun roots(structure: AssistStructure): List<FormNode<AutofillId>> =
        (0 until structure.windowNodeCount).map { convert(structure.getWindowNodeAt(it).rootViewNode) }

    private fun convert(node: ViewNode): FormNode<AutofillId> {
        val important = node.importantForAutofill
        val value = node.autofillValue
        val inside = important == View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS ||
            important == View.IMPORTANT_FOR_AUTOFILL_YES_EXCLUDE_DESCENDANTS
        return FormNode(
            id = node.autofillId,
            children = (0 until node.childCount).map { convert(node.getChildAt(it)) },
            textField = node.autofillType == View.AUTOFILL_TYPE_TEXT && node.visibility == View.VISIBLE && node.isEnabled,
            excluded = important == View.IMPORTANT_FOR_AUTOFILL_NO ||
                important == View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS,
            excludedInside = inside,
            focused = node.isFocused,
            // An app may give a hint that is null.
            hints = node.autofillHints.orEmpty().filterNotNull(),
            inputType = node.inputType,
            html = node.htmlInfo?.attributes.orEmpty()
                .filter { it.first != null && it.second != null }
                .associate { it.first.lowercase() to it.second },
            names = listOfNotNull(node.idEntry, node.hint),
            webDomain = node.webDomain,
            webScheme = node.webScheme,
            text = if (value?.isText == true) value.textValue else null,
        )
    }

    /** Who asks: the word of a browser on the list counts, any other app speaks for itself. */
    fun target(context: Context, packageName: String, form: LoginForm<*>): FillTarget {
        if (!form.isWeb) return FillTarget.App(packageName)
        val domain = form.webDomain ?: return FillTarget.Claimed(packageName, null)
        if (!TrustedBrowsers.get(context).contains(context, packageName)) return FillTarget.Claimed(packageName, domain)
        // Without a scheme (some browsers leave it out) it counts as the usual https.
        val scheme = form.webScheme?.lowercase().takeIf { it == "http" } ?: "https"
        val url = "$scheme://$domain"
        return FillTarget.Site(url, anyPort = runCatching { URI(url).port < 0 }.getOrDefault(true))
    }
}
