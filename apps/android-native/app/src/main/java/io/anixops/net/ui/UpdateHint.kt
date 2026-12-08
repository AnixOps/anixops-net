package io.anixops.net.ui

import android.content.Context
import android.os.Build

/** Where the installed app came from, which decides how it is updated. */
enum class UpdateSource {
    /** Installed by Google Play, which updates it. */
    GooglePlay,

    /** Installed any other way (a downloaded APK, an app store without updates of ours, adb): updated by hand. */
    Other,
}

/**
 * The update hint of 设置 › 关于. Static: the app checks nothing over the network and has no permission to install
 * packages. From Google Play the page says updates come through it; from anywhere else it offers the download page,
 * which opens in the browser when pressed.
 */
object UpdateHint {
    /** The download page; the only address of the hint, opened only when the user presses its row. */
    const val DOWNLOAD_PAGE = "https://anixops.github.io/anixops-net/"

    private const val PLAY_STORE = "com.android.vending"

    /** The source for the package that installed the app (`null` when the system does not say). */
    fun sourceOf(installer: String?): UpdateSource =
        if (installer == PLAY_STORE) UpdateSource.GooglePlay else UpdateSource.Other

    /** The package that installed this app: its install source on Android 11+, the installer name before. */
    @Suppress("DEPRECATION")
    fun installerOf(context: Context): String? = try {
        val packages = context.packageManager
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            packages.getInstallSourceInfo(context.packageName).installingPackageName
        } else {
            packages.getInstallerPackageName(context.packageName)
        }
    } catch (error: Exception) {
        // Not installed from a package, or the system will not say: updated by hand.
        null
    }
}
