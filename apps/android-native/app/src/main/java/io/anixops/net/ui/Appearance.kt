package io.anixops.net.ui

/** The app's colours: follow the system, or always light or always dark (S2). */
enum class AppTheme(val key: String) {
    System("system"),
    Light("light"),
    Dark("dark"),
    ;

    /** Whether the dark palette is used when the system itself is [systemDark]. */
    fun dark(systemDark: Boolean): Boolean = when (this) {
        System -> systemDark
        Light -> false
        Dark -> true
    }

    companion object {
        /** The stored choice; follows the system until one is made, and for a value this version does not know. */
        fun of(key: String?): AppTheme = entries.firstOrNull { it.key == key } ?: System

        /** The preference that keeps the choice on this device. */
        const val KEY = "theme"
    }
}
