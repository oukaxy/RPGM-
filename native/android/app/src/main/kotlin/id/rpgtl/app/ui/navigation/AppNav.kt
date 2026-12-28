package id.rpgtl.app.ui.navigation

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.RateReview
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Translate
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import id.rpgtl.app.ui.ekspor.EksporScreen
import id.rpgtl.app.ui.pengaturan.PengaturanScreen
import id.rpgtl.app.ui.proyek.ProyekScreen
import id.rpgtl.app.ui.review.FocusReviewScreen
import id.rpgtl.app.ui.review.ReviewScreen
import id.rpgtl.app.ui.review.ReviewViewModel
import id.rpgtl.app.ui.translate.TranslateScreen

private data class NavTab(
    val route: String,
    val label: String,
    val icon: ImageVector,
)

private val MAIN_TABS = listOf(
    NavTab("proyek", "Proyek", Icons.Filled.Folder),
    NavTab("translate", "Translate", Icons.Filled.Translate),
    NavTab("review", "Review", Icons.Filled.RateReview),
    NavTab("ekspor", "Ekspor", Icons.Filled.Download),
    NavTab("pengaturan", "Setelan", Icons.Filled.Settings),
)

@Composable
fun RpgtlNavHost(
    onRequestNotifPermission: () -> Unit,
) {
    val navController = rememberNavController()
    val backStack by navController.currentBackStackEntryAsState()
    val currentRoute = backStack?.destination?.route
    val showBottomBar = currentRoute in MAIN_TABS.map { it.route }

    // Shared ReviewViewModel preserves filters, page, and list position when returning from Focus Review.
    val reviewVm: ReviewViewModel = viewModel()

    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        bottomBar = {
            if (showBottomBar) {
                Column {
                    HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline)
                    NavigationBar(
                        containerColor = MaterialTheme.colorScheme.surface,
                        tonalElevation = 0.dp,
                    ) {
                        MAIN_TABS.forEach { tab ->
                            val selected = currentRoute == tab.route
                            NavigationBarItem(
                                selected = selected,
                                onClick = {
                                    navController.navigate(tab.route) {
                                        popUpTo(navController.graph.findStartDestination().id) {
                                            saveState = true
                                        }
                                        launchSingleTop = true
                                        restoreState = true
                                    }
                                },
                                icon = { Icon(tab.icon, contentDescription = tab.label) },
                                label = {
                                    Text(
                                        text = tab.label,
                                        maxLines = 1,
                                        softWrap = false,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                },
                                colors = NavigationBarItemDefaults.colors(
                                    selectedIconColor = MaterialTheme.colorScheme.primary,
                                    selectedTextColor = MaterialTheme.colorScheme.primary,
                                    indicatorColor = MaterialTheme.colorScheme.primaryContainer,
                                    unselectedIconColor = MaterialTheme.colorScheme.onSurfaceVariant,
                                    unselectedTextColor = MaterialTheme.colorScheme.onSurfaceVariant,
                                ),
                            )
                        }
                    }
                }
            }
        },
    ) { innerPadding ->
        NavHost(
            navController = navController,
            startDestination = "proyek",
            modifier = Modifier.padding(innerPadding),
        ) {
            composable("proyek") { ProyekScreen() }
            composable("translate") {
                TranslateScreen(onRequestNotifPermission = onRequestNotifPermission)
            }
            composable("review") {
                ReviewScreen(
                    vm = reviewVm,
                    onOpenFocus = { id -> navController.navigate("review/focus/$id") },
                    onRequestNotifPermission = onRequestNotifPermission,
                )
            }
            composable(
                route = "review/focus/{entryId}",
                arguments = listOf(navArgument("entryId") { type = NavType.LongType }),
            ) { entry ->
                val entryId = entry.arguments?.getLong("entryId") ?: return@composable
                FocusReviewScreen(
                    entryId = entryId,
                    vm = reviewVm,
                    onNavigateEntry = { nextId ->
                        navController.navigate("review/focus/$nextId") {
                            popUpTo("review")
                        }
                    },
                    onBack = { navController.popBackStack() },
                )
            }
            composable("ekspor") { EksporScreen() }
            composable("pengaturan") { PengaturanScreen() }
        }
    }
}
