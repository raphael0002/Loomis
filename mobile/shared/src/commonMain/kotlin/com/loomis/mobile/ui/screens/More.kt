package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.ProjectCard
import com.loomis.mobile.ui.parts.GridSign
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.SignGrid
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** Everything else there is: the pages of a project, the team, the numbers, and the settings. */
@Composable
internal fun MoreScreen(place: Place) {
    val go = LocalGo.current
    val session = LocalSession.current
    Watch(Screen.Projects)
    val data by LocalActions.current.loomis.projects.collectAsStateWithLifecycle()
    val projects = data?.projects.orEmpty()
    val card = projects.find { it.project.id == place.project } ?: projects.firstOrNull()
    TabPage("Everything", loaded = session.loaded) {
        if (card != null) {
            item("project") {
                Column(Modifier.arrives().padding(start = 16.dp, end = 16.dp, bottom = 26.dp), Arrangement.spacedBy(14.dp)) {
                    WhichProject(projects, card) { place.project = it }
                    PageGrid(card.project.id, null, card.budget) {}
                }
            }
        }
        fun part(name: String, signs: List<GridSign>) = item(name) {
            Column(Modifier.arrives().padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(8.dp)) {
                Heading(name, Modifier.padding(start = 4.dp))
                SignGrid(signs)
            }
        }
        part("Team", listOf(
            GridSign(Icons.Bell, "Notifications", session.unread, act = go::notifications),
            GridSign(Icons.People, "People", act = go::people),
            GridSign(Icons.Decision, "Decisions", act = go::decisions),
            GridSign(Icons.Keep, "Saved") { go.open(Over.Saved) },
        ))
        part("Numbers", listOfNotNull(
            GridSign(Icons.Reports, "Reports", session.approvals, act = go::reports),
            GridSign(Icons.Insights, "Insights") { go.insights() },
            GridSign(Icons.Coins, "Rates", act = go::rates).takeIf { session.setsRates },
        ))
        part("Workspace", listOfNotNull(
            GridSign(Icons.Projects, "All projects", act = go::projects),
            GridSign(Icons.Building, "Workspaces") { go.open(Over.Workspaces) },
            GridSign(Icons.Storage, "Storage", act = go::storage).takeIf { session.dresses },
            GridSign(Icons.Settings, "Settings", act = go::account),
        ))
    }
}

/** The project whose pages stand below. A press changes it. */
@Composable
private fun WhichProject(projects: List<ProjectCard>, card: ProjectCard, onChoose: (String) -> Unit) {
    var changing by rememberSaveable { mutableStateOf(false) }
    val several = projects.size > 1
    Row(
        (if (several) Modifier.press({ changing = true }, Corners.Card, label = "Show another project") else Modifier).card().padding(horizontal = 14.dp, vertical = 13.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        ProjectMark(card.project)
        Text(card.project.name, Modifier.weight(1f), style = type(16f, Strong, -0.012f), maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (several) Icon(Icons.UpDown, null, Modifier.size(16.dp), tint = LoomisTheme.colors.quiet)
    }
    if (!changing) return
    Picker("Which project?", projects.map { Option(it.project.id, it.project.name) { Box(Modifier.width(28.dp), Alignment.Center) { ProjectMark(it.project) } } }, setOf(card.project.id), onChoose, { changing = false })
}
