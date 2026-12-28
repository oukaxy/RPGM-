package id.rpgtl.app.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

// Color tokens aligned with web app.css and manifest.json
val AccentLight = Color(0xFF3B5BDB)
val AccentSoftLight = Color(0xFFE7EBFD)
val BgLight = Color(0xFFF3F4F7)
val CardLight = Color(0xFFFFFFFF)
val RaiseLight = Color(0xFFECEEF3)
val BorderLight = Color(0xFFE1E4EB)
val FgLight = Color(0xFF171A21)
val MutedLight = Color(0xFF667085)
val ErrorLight = Color(0xFFD92D3A)
val WarnLight = Color(0xFFB86E00)

val AccentDark = Color(0xFF7C93F5)
val AccentSoftDark = Color(0xFF232A4A)
val BgDark = Color(0xFF0F1115)
val CardDark = Color(0xFF171A21)
val RaiseDark = Color(0xFF1F232C)
val BorderDark = Color(0xFF272C37)
val FgDark = Color(0xFFE8EAF0)
val MutedDark = Color(0xFF8B93A3)
val ErrorDark = Color(0xFFFF7B86)
val WarnDark = Color(0xFFF5B04A)

// Semantic card-edge status colors
val DoneGreen = Color(0xFF1E9E5A)
val EditedBlue = Color(0xFF3B5BDB)
val ErrorRed = Color(0xFFD92D3A)
val SkippedGray = Color(0xFF8B93A3)
val PendingAmber = Color(0xFFB86E00)

private val LightColors = lightColorScheme(
    primary = AccentLight,
    onPrimary = Color.White,
    primaryContainer = AccentSoftLight,
    onPrimaryContainer = AccentLight,
    background = BgLight,
    onBackground = FgLight,
    surface = CardLight,
    onSurface = FgLight,
    surfaceVariant = RaiseLight,
    onSurfaceVariant = MutedLight,
    outline = BorderLight,
    error = ErrorLight,
    onError = Color.White,
)

private val DarkColors = darkColorScheme(
    primary = AccentDark,
    onPrimary = BgDark,
    primaryContainer = AccentSoftDark,
    onPrimaryContainer = AccentDark,
    background = BgDark,
    onBackground = FgDark,
    surface = CardDark,
    onSurface = FgDark,
    surfaceVariant = RaiseDark,
    onSurfaceVariant = MutedDark,
    outline = BorderDark,
    error = ErrorDark,
    onError = BgDark,
)

fun statusEdgeColor(status: String): Color = when (status) {
    "done" -> DoneGreen
    "edited" -> EditedBlue
    "error" -> ErrorRed
    "skipped" -> SkippedGray
    else -> PendingAmber
}

@Composable
fun RpgtlTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    MaterialTheme(
        colorScheme = if (darkTheme) DarkColors else LightColors,
        content = content,
    )
}
