package io.anixops.net.ui

import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import io.anixops.net.R
import io.anixops.net.core.ConnectionSnapshot
import io.anixops.net.ui.UiFixtures.connectedState
import io.anixops.net.ui.theme.AnixTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** The route decision of a row: closed until asked for, and still open after the list changes under it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en")
class RouteDecisionTest {
    @get:Rule
    val compose = createComposeRule()

    private fun string(id: Int, vararg args: Any) = RuntimeEnvironment.getApplication().getString(id, *args)

    @Test
    fun theDecisionStaysOpenWhenANewerConnectionArrives() {
        val state = mutableStateOf(connectedState)
        compose.setContent {
            AnixTheme { HomeScreen(state.value, HomeActions()) }
        }
        compose.onNodeWithTag("overview.connections.open").performScrollTo().performClick()
        compose.onAllNodesWithTag(ROUTE_DECISION_TAG).assertCountEquals(0)
        compose.onNodeWithTag("connections.detail").performScrollTo().performClick()
        compose.onAllNodesWithTag(ROUTE_DECISION_TAG).assertCountEquals(1)
        compose.runOnIdle {
            val newer = ConnectionSnapshot(4, "tcp", "new.example.com", "new.example.com:443")
            state.value = connectedState.copy(connections = connectedState.connections + newer)
        }
        compose.onAllNodesWithTag(ROUTE_DECISION_TAG).assertCountEquals(1)
        val hide = string(R.string.connection_trace_hide)
        compose.onNodeWithContentDescription(string(R.string.connection_trace_named, hide, "api.example.org"))
            .performScrollTo()
            .performClick()
        compose.onAllNodesWithTag(ROUTE_DECISION_TAG).assertCountEquals(0)
    }
}
