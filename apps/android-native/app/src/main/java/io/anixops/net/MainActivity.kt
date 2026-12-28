package io.anixops.net

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import io.anixops.net.ui.ActivityViewModel
import io.anixops.net.ui.AnixApp
import io.anixops.net.ui.AppViewModel
import io.anixops.net.ui.ComputerAccessViewModel
import io.anixops.net.ui.ComputerConfirmDialog
import io.anixops.net.ui.ExtensionsViewModel
import io.anixops.net.ui.ProxiesViewModel
import io.anixops.net.ui.MeshViewModel
import io.anixops.net.ui.RequestsViewModel
import io.anixops.net.ui.RulesViewModel
import io.anixops.net.ui.SettingsViewModel
import io.anixops.net.ui.theme.AnixTheme
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.receiveAsFlow

class MainActivity : ComponentActivity() {
    /** `anixops://` links this activity was opened with, for the app to follow. */
    private val links = Channel<String>(Channel.BUFFERED)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // A link that opened the activity counts once, not again when it is recreated (a rotation).
        if (savedInstanceState == null) receive(intent)
        enableEdgeToEdge()
        val app = application as AnixApplication
        val preferences = getSharedPreferences(AppViewModel.PREFERENCES, MODE_PRIVATE)
        setContent {
            // The colours are the app's own choice (S2): the system's, or always light or dark, from the first frame.
            val settings = viewModel { SettingsViewModel(app.core, preferences) }
            val appearance by settings.state.collectAsStateWithLifecycle()
            val dark = appearance.theme.dark(isSystemInDarkTheme())
            // The bars' icons follow the colours the app shows, not the system's.
            DisposableEffect(dark) {
                enableEdgeToEdge(
                    statusBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT) { dark },
                    navigationBarStyle = SystemBarStyle.auto(LIGHT_SCRIM, DARK_SCRIM) { dark },
                )
                onDispose {}
            }
            AnixTheme(dark) {
                // Over every page, the agreement and the first-start choice included: a computer waits for it.
                val asked by app.computerConfirmations.current.collectAsStateWithLifecycle()
                asked?.let { request ->
                    ComputerConfirmDialog(request) { allow, forKind ->
                        app.computerConfirmations.answer(request.id, allow, forKind)
                    }
                }
                AnixApp(
                    app = viewModel { AppViewModel(app.core, preferences) },
                    proxies = viewModel { ProxiesViewModel(app.core) },
                    rules = viewModel { RulesViewModel(app.core) },
                    settings = settings,
                    activity = viewModel { ActivityViewModel(app.core) },
                    extensions = viewModel { ExtensionsViewModel(app.core, preferences) },
                    requests = viewModel { RequestsViewModel(app.core) },
                    mesh = viewModel { MeshViewModel(app.core) },
                    computers = viewModel { ComputerAccessViewModel(app.core) },
                    version = BuildConfig.VERSION_NAME,
                    links = links.receiveAsFlow(),
                    preferences = preferences,
                )
            }
        }
    }

    /** A paired computer's action is only asked about while the app is in front (`ComputerConfirmations`). */
    override fun onStart() {
        super.onStart()
        (application as AnixApplication).computerConfirmations.enterForeground()
    }

    override fun onStop() {
        (application as AnixApplication).computerConfirmations.leaveForeground()
        super.onStop()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receive(intent)
    }

    private fun receive(intent: Intent?) {
        val link = intent?.takeIf { it.action == Intent.ACTION_VIEW }?.dataString ?: return
        if (link.startsWith("$LINK_SCHEME:", ignoreCase = true)) links.trySend(link)
    }

    private companion object {
        const val LINK_SCHEME = "anixops"

        /** The scrims `enableEdgeToEdge` puts behind the navigation bar by default. */
        val LIGHT_SCRIM = Color.argb(0xe6, 0xFF, 0xFF, 0xFF)
        val DARK_SCRIM = Color.argb(0x80, 0x1b, 0x1b, 0x1b)
    }
}
