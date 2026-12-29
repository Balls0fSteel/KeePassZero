package app.keepasszero.fill.autofill

import android.content.Intent
import android.os.Build
import android.os.Parcelable
import android.view.autofill.AutofillId
import app.keepasszero.fill.FillTarget
import app.keepasszero.fill.Wanted

/** The fields to fill and who asked, as they travel in our own page intents. No values. */
internal class FillFields(
    val target: FillTarget,
    val userName: AutofillId?,
    val password: AutofillId?,
    val newPassword: AutofillId?,
    val oneTimeCode: AutofillId?,
) {
    constructor(target: FillTarget, form: LoginForm<AutofillId>) :
        this(target, form.userName?.id, form.password?.id, form.newPassword?.id, form.oneTimeCode?.id)

    /** Fields we have a value for. A new password is the user's to make. */
    val fillable get() = listOfNotNull(userName, password, oneTimeCode)

    val wanted: Wanted
        get() = when {
            oneTimeCode == null -> Wanted.PASSWORD
            password == null && userName == null -> Wanted.ONE_TIME_CODE
            else -> Wanted.EITHER
        }

    fun putInto(intent: Intent) {
        intent.putExtra("user", userName).putExtra("password", password)
            .putExtra("new", newPassword).putExtra("code", oneTimeCode)
        when (target) {
            is FillTarget.Site -> intent.putExtra("url", target.url).putExtra("anyPort", target.anyPort)
            is FillTarget.App -> intent.putExtra("app", target.packageName)
            is FillTarget.Claimed -> intent.putExtra("app", target.packageName).putExtra("web", true).putExtra("site", target.site)
        }
    }

    companion object {
        fun from(intent: Intent): FillFields? {
            val url = intent.getStringExtra("url")
            val app = intent.getStringExtra("app")
            val site = intent.getStringExtra("site")
            val target = when {
                url != null -> FillTarget.Site(url, intent.getBooleanExtra("anyPort", false))
                app == null -> return null
                intent.getBooleanExtra("web", false) -> FillTarget.Claimed(app, site)
                else -> FillTarget.App(app)
            }
            fun id(name: String): AutofillId? = parcelable(intent, name, AutofillId::class.java)
            return FillFields(target, id("user"), id("password"), id("new"), id("code"))
        }

        @Suppress("DEPRECATION")
        fun <T : Parcelable> parcelable(intent: Intent, name: String, type: Class<T>): T? =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                intent.getParcelableExtra(name, type)
            } else {
                intent.getParcelableExtra(name)
            }
    }
}
