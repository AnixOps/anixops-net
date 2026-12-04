package io.anixops.net.ui

import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import io.anixops.net.R
import io.anixops.net.core.MeshCustomPath
import io.anixops.net.core.MeshLink
import io.anixops.net.core.MeshPaths
import io.anixops.net.ui.theme.AnixTheme
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en")
class MeshPathsReadOnlyTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun showsPolicyLinksAndPathsWithoutAnyPathActions() {
        val original = MeshFixtures.page.paths.custom!!.single()
        val pending = path(original, "pending-peer", "pending")
        val fallback = path(original, "fallback-peer", "fallback")
        open(
            MeshPaths(
                policy = "hops",
                links = listOf(MeshLink("eu", "eu", "ap", "ap")),
                custom = listOf(original, pending, fallback),
            ),
        )

        assertText(R.string.mesh_policy_hops)
        assertText(R.string.mesh_policy_latency, count = 0)
        assertText(R.string.mesh_links)
        assertText(R.string.mesh_connection_direct)
        assertText(R.string.mesh_custom_paths)
        assertText(R.string.mesh_path_active)
        assertText(R.string.mesh_path_pending)
        assertText(R.string.mesh_fallen_back)
        assertReadOnly(sections = 3)
    }

    @Test
    fun emptySnapshotSectionsDoNotOfferCreation() {
        open(MeshPaths(links = emptyList(), custom = emptyList()))

        assertText(R.string.mesh_policy_latency)
        assertText(R.string.mesh_no_links)
        assertText(R.string.mesh_no_custom_paths)
        assertReadOnly(sections = 3)
    }

    @Test
    fun olderSnapshotKeepsOptionalSectionsAbsent() {
        open(MeshPaths())

        assertText(R.string.mesh_policy_latency)
        assertText(R.string.mesh_links, count = 0)
        assertText(R.string.mesh_custom_paths, count = 0)
        assertReadOnly(sections = 1)
    }

    private fun open(paths: MeshPaths) {
        compose.setContent {
            AnixTheme {
                MeshScreen(
                    state = MeshFixtures.state.copy(page = MeshFixtures.page.copy(paths = paths)),
                    actions = MeshActions(),
                    onBack = {},
                    initialTab = MeshTab.Paths,
                )
            }
        }
    }

    private fun assertReadOnly(sections: Int) {
        val section = hasTestTag(MESH_PATHS_SECTION_TAG)
        compose.onAllNodesWithTag(MESH_PATHS_SECTION_TAG, useUnmergedTree = true).assertCountEquals(sections)
        compose.onAllNodes((section or hasAnyAncestor(section)) and hasClickAction(), useUnmergedTree = true)
            .assertCountEquals(0)
    }

    private fun assertText(id: Int, count: Int = 1) {
        val value = RuntimeEnvironment.getApplication().getString(id)
        compose.onAllNodesWithText(value, useUnmergedTree = true).assertCountEquals(count)
    }

    private fun path(original: MeshCustomPath, id: String, state: String) =
        original.copy(id = id, target = id, targetLabel = id, state = state)
}
