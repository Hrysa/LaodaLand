package com.laoda.launcher

import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.drawable.Drawable
import java.text.Collator
import java.util.Locale

data class LauncherApp(val label: String, val component: ComponentName, val icon: Drawable)

/** Package discovery and icon loading run on the catalog worker, never during drawing. */
class AppCatalog(private val packages: PackageManager, private val ownPackage: String) {
    @Suppress("DEPRECATION")
    fun load(): List<LauncherApp> {
        val found = linkedMapOf<String, LauncherApp>()
        for (category in listOf(Intent.CATEGORY_LEANBACK_LAUNCHER, Intent.CATEGORY_LAUNCHER)) {
            val intent = Intent(Intent.ACTION_MAIN).addCategory(category)
            for (entry in packages.queryIntentActivities(intent, 0)) {
                val activity = entry.activityInfo ?: continue
                if (!activity.enabled || !activity.exported || activity.packageName == ownPackage) continue
                if (found.containsKey(activity.packageName)) continue
                try {
                    found[activity.packageName] = LauncherApp(
                        entry.loadLabel(packages).toString(),
                        ComponentName(activity.packageName, activity.name),
                        entry.loadIcon(packages)
                    )
                } catch (_: RuntimeException) {
                    // A package can disappear while its launcher icon is being loaded.
                }
            }
        }
        val collator = Collator.getInstance(Locale.SIMPLIFIED_CHINESE)
        return found.values.sortedWith { a, b -> collator.compare(a.label, b.label) }
    }
}
