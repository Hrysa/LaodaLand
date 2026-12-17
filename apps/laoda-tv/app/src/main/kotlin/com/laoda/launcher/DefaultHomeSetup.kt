package com.laoda.launcher

import android.app.Activity
import android.app.role.RoleManager
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Intent
import android.os.Build
import android.provider.Settings
import android.util.Log
import android.widget.Toast

/** Opens the platform's manual Home choice without resetting any preferences. */
object DefaultHomeSetup {
    fun request(activity: Activity) {
        if (Build.VERSION.SDK_INT >= 29) {
            val roles = activity.getSystemService(RoleManager::class.java)
            if (roles != null && roles.isRoleAvailable(RoleManager.ROLE_HOME) &&
                !roles.isRoleHeld(RoleManager.ROLE_HOME) &&
                launch(activity, roles.createRequestRoleIntent(RoleManager.ROLE_HOME))) return
        }

        val settings = Intent(Settings.ACTION_HOME_SETTINGS)
        val settingsInfo = activity.packageManager.resolveActivity(settings, 0)?.activityInfo
        // This MiTV firmware resolves HOME_SETTINGS to an exported no-op stub.
        if (settingsInfo != null && !settingsInfo.name.endsWith("EmptyStubActivity") &&
            launch(activity, settings)) return

        if (Build.VERSION.SDK_INT <= 28) {
            // Device-specific fallback. Android 9 ResolverActivity strips this
            // explicit component and resolves MAIN/HOME with its "Always" UI.
            val resolver = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME)
                .setComponent(ComponentName("android", "com.android.internal.app.ResolverActivity"))
            val info = activity.packageManager.resolveActivity(resolver, 0)?.activityInfo
            if (info != null && info.enabled && info.exported && info.permission == null &&
                launch(activity, resolver)) return
        }

        Toast.makeText(activity, "此系统未提供桌面选择入口，请在电视系统设置中选择默认桌面", Toast.LENGTH_LONG).show()
    }

    private fun launch(activity: Activity, intent: Intent): Boolean = try {
        activity.startActivity(intent)
        Log.i("LaodaHomeSetup", "Opened ${intent.component?.flattenToShortString() ?: intent.action}")
        true
    } catch (failure: ActivityNotFoundException) {
        Log.w("LaodaHomeSetup", "Home selection unavailable", failure)
        false
    } catch (failure: SecurityException) {
        Log.w("LaodaHomeSetup", "Home selection restricted", failure)
        false
    }
}
