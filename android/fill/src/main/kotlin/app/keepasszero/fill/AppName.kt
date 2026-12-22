package app.keepasszero.fill

import android.content.Context
import android.content.pm.PackageManager

/** The app's name as the launcher shows it. An app picks its own, so show the package too. */
internal fun appLabel(context: Context, packageName: String): String = try {
    val manager = context.packageManager
    manager.getApplicationLabel(manager.getApplicationInfo(packageName, 0)).toString()
} catch (_: PackageManager.NameNotFoundException) {
    packageName
}
