package app.vaultbadger.fill.autofill

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.BlendMode
import android.graphics.drawable.Icon
import android.os.Build
import android.service.autofill.Dataset
import android.service.autofill.FillResponse
import android.service.autofill.InlinePresentation
import android.service.autofill.SaveInfo
import android.view.View
import android.view.inputmethod.InlineSuggestionsRequest
import android.widget.RemoteViews
import androidx.annotation.RequiresApi
import androidx.autofill.inline.UiVersions
import androidx.autofill.inline.v1.InlineSuggestionUi
import app.vaultbadger.ffi.Vault
import app.vaultbadger.fill.Login
import app.vaultbadger.fill.Logins
import app.vaultbadger.fill.PageIntents
import app.vaultbadger.fill.R
import app.vaultbadger.fill.ui.tileBitmap

/**
 * Builds what Android shows at a login form. No suggestion carries a value: picking one opens
 * our page for a moment, which reads the entry then. So the system never holds a password
 * nobody asked for, a one-time code is fresh, and a database locked meanwhile stays locked.
 */
internal class Suggestions(
    private val context: Context,
    private val fields: FillFields,
    private val inline: InlineSuggestionsRequest?,
) {
    private var inlineUsed = 0

    /** A single "Unlock" suggestion. */
    fun locked(): FillResponse {
        val response = FillResponse.Builder()
        if (fields.fillable.isNotEmpty()) {
            val page = PageIntents.of(context, UnlockForFillActivity::class.java) {
                fields.putInto(this)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) putExtra(UnlockForFillActivity.INLINE, inline)
            }
            val title = context.getString(R.string.fill_unlock_app, context.getString(R.string.fill_app_name))
            val inlineRow = inlineRow(title, "", null, last = true)
            val ids = fields.fillable.toTypedArray()
            if (inlineRow != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                @Suppress("DEPRECATION")
                response.setAuthentication(ids, page.intentSender, row(title, ""), inlineRow)
            } else {
                @Suppress("DEPRECATION")
                response.setAuthentication(ids, page.intentSender, row(title, ""))
            }
        }
        saveInfo()?.let(response::setSaveInfo)
        return response.build()
    }

    /** The matching entries of an open database, and the way to all others. */
    fun open(vault: Vault, databaseId: String): FillResponse {
        val response = FillResponse.Builder()
        if (fields.fillable.isNotEmpty()) {
            Logins.matching(vault, fields.target, fields.wanted).take(MAX_ENTRIES).forEach { login ->
                response.addDataset(suggestion(login.shownTitle(), login.userName, login.id, databaseId, last = false))
            }
            val search = context.getString(R.string.fill_search_app, context.getString(R.string.fill_app_name))
            response.addDataset(suggestion(search, "", null, databaseId, last = true))
        }
        saveInfo()?.let(response::setSaveInfo)
        return response.build()
    }

    private fun Login.shownTitle() = title.ifEmpty { context.getString(R.string.fill_no_title) }

    private fun suggestion(title: String, detail: String, entry: String?, databaseId: String, last: Boolean): Dataset {
        val page = PageIntents.of(context, FillActivity::class.java) {
            fields.putInto(this)
            putExtra(PageIntents.DATABASE, databaseId)
            if (entry != null) putExtra(PageIntents.ENTRY, entry)
        }
        @Suppress("DEPRECATION")
        val dataset = Dataset.Builder(row(title, detail, title.takeIf { entry != null }))
        inlineRow(title, detail, title.takeIf { entry != null }, last)?.let {
            @Suppress("DEPRECATION")
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) dataset.setInlinePresentation(it)
        }
        @Suppress("DEPRECATION")
        fields.fillable.forEach { dataset.setValue(it, null) }
        return dataset.setAuthentication(page.intentSender).build()
    }

    /** [tile]: the entry's title, for its letter tile; null shows the key. */
    private fun row(title: String, detail: String, tile: String? = null) =
        RemoteViews(context.packageName, R.layout.fill_suggestion).apply {
            setTextViewText(R.id.fill_title, title)
            if (tile != null) setImageViewBitmap(R.id.fill_picture, tileBitmap(context, tile))
            setTextViewText(R.id.fill_detail, detail)
            setViewVisibility(R.id.fill_detail, if (detail.isEmpty()) View.GONE else View.VISIBLE)
        }

    /** A chip in the keyboard's bar. One place stays free for the [last] one, the search. */
    private fun inlineRow(title: String, detail: String, tile: String?, last: Boolean): InlinePresentation? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R || inline == null) return null
        val places = inline.maxSuggestionCount - if (last) 0 else 1
        val specs = inline.inlinePresentationSpecs
        if (inlineUsed >= places || specs.isEmpty()) return null
        val spec = specs[minOf(inlineUsed, specs.size - 1)]
        if (UiVersions.INLINE_UI_VERSION_1 !in UiVersions.getVersions(spec.style)) return null
        inlineUsed++
        return InlinePresentation(chip(title, detail, tile), spec, false)
    }

    @RequiresApi(Build.VERSION_CODES.R)
    @Suppress("DEPRECATION")
    @SuppressLint("RestrictedApi") // the slice is what the library makes for the system
    private fun chip(title: String, detail: String, tile: String?): android.app.slice.Slice {
        // Android asks for a page that tells about the source, for a long press.
        val about = PageIntents.of(context, AboutFillActivity::class.java)
        val icon =
            if (tile == null) Icon.createWithResource(context, R.drawable.fill_ic_key)
            // Without this the keyboard paints the whole tile in one colour.
            else Icon.createWithBitmap(tileBitmap(context, tile)).setTintBlendMode(BlendMode.DST)
        return InlineSuggestionUi.newContentBuilder(about).apply {
            setTitle(title)
            if (detail.isNotEmpty()) setSubtitle(detail)
            setStartIcon(icon)
        }.build().slice
    }

    private fun saveInfo(): SaveInfo? {
        val password = fields.newPassword ?: fields.password
        if (password != null) {
            return SaveInfo.Builder(SaveInfo.SAVE_DATA_TYPE_PASSWORD, arrayOf(password)).apply {
                // Android rejects an empty array on password-only screens.
                val optional = listOfNotNull(fields.userName, fields.password.takeIf { it != password })
                if (optional.isNotEmpty()) setOptionalIds(optional.toTypedArray())
            }.build()
        }
        // The user name comes first and the password on the next page: remember this one.
        if (fields.userName != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            return SaveInfo.Builder(SaveInfo.SAVE_DATA_TYPE_USERNAME, arrayOf(fields.userName))
                .setFlags(SaveInfo.FLAG_DELAY_SAVE).build()
        }
        return null
    }

    companion object {
        private const val MAX_ENTRIES = 8

        fun inlineRequest(request: android.service.autofill.FillRequest): InlineSuggestionsRequest? =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) request.inlineSuggestionsRequest else null
    }
}
