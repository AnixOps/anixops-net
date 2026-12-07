package io.anixops.net.ui

import android.content.Context
import io.anixops.net.core.Core
import io.anixops.net.core.CoreTransport
import io.anixops.net.platform.AutoFastest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** The app's own light, dark or system colours (S2) and the automatic pick (S6): kept on the device, known at once. */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class AppearanceTest {
    private val main = StandardTestDispatcher()

    @Before
    fun setUp() = Dispatchers.setMain(main)

    @After
    fun tearDown() = Dispatchers.resetMain()

    private val preferences get() = RuntimeEnvironment.getApplication().getSharedPreferences("appearance", Context.MODE_PRIVATE)

    private fun model() = SettingsViewModel(Core(CoreTransport { _, _ -> """{"error":"unexpected"}""" }, main), preferences)

    @Test
    fun theSystemsColoursAreUsedUntilOneIsChosen() {
        assertEquals(AppTheme.System, model().state.value.theme)
        assertTrue(AppTheme.System.dark(systemDark = true))
        assertFalse(AppTheme.System.dark(systemDark = false))
        assertFalse(AppTheme.Light.dark(systemDark = true))
        assertTrue(AppTheme.Dark.dark(systemDark = false))
    }

    @Test
    fun theChoiceIsKeptAndReadAgainAtTheNextStart() {
        model().setTheme(AppTheme.Dark)
        assertEquals("dark", preferences.getString(AppTheme.KEY, null))
        assertEquals(AppTheme.Dark, model().state.value.theme)
        model().setTheme(AppTheme.Light)
        assertEquals(AppTheme.Light, model().state.value.theme)
    }

    @Test
    fun aStoredValueThisVersionDoesNotKnowFollowsTheSystem() {
        assertEquals(AppTheme.System, AppTheme.of("sepia"))
        assertEquals(AppTheme.System, AppTheme.of(null))
        assertEquals(AppTheme.Light, AppTheme.of("light"))
    }

    @Test
    fun theAutomaticPickIsOffUntilTurnedOnAndThenKept() {
        assertFalse(model().state.value.autoFastest)
        val settings = model()
        settings.setAutoFastest(true)
        assertTrue(settings.state.value.autoFastest)
        assertTrue(preferences.getBoolean(AutoFastest.KEY, false))
        assertTrue(model().state.value.autoFastest)
        settings.setAutoFastest(false)
        assertFalse(preferences.getBoolean(AutoFastest.KEY, true))
    }
}
