package id.rpgtl.app.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

// Color tokens aligned with web app.css and manifest.json
val AccentLight = Color(0xFF3B5BDB)
val AccentSoftLight = Color(0xFFE7EBFD)
val BgLight = Color(0xFFF3F4F7)
val CardLight = Color(0xFFFFFFFF)
val RaiseLight = Color(0xFFECEEF3)
val BorderLight = Color(0xFFE1E4EB)
val FgLight = Color(0xFF171A21)
val MutedLight = Color(0xFF5D6678)
val ErrorLight = Color(0xFFD92D3A)
val ErrorSoftLight = Color(0xFFFCE8EA)
val WarnLight = Color(0xFFB86E00)

val AccentDark = Color(0xFF7C93F5)
val AccentSoftDark = Color(0xFF232A4A)
val BgDark = Color(0xFF0F1115)
val CardDark = Color(0xFF171A21)
val RaiseDark = Color(0xFF1F232C)
val RaiseHighDark = Color(0xFF262B36)
val BorderDark = Color(0xFF272C37)
val FgDark = Color(0xFFE8EAF0)
val MutedDark = Color(0xFF939BAE)
val ErrorDark = Color(0xFFFF7B86)
val ErrorSoftDark = Color(0xFF3B1B20)
val WarnDark = Color(0xFFF5B04A)

// Semantic status colors
val DoneGreen = Color(0xFF22A06B)
val EditedBlue = Color(0xFF5C7CFA)
val ErrorRed = Color(0xFFE5484D)
val SkippedGray = Color(0xFF8B93A3)
val PendingAmber = Color(0xFFE59922)

// Shared geometry tokens matching app.css (--r: 14px, --r-sm: 10px)
val CardShape = RoundedCornerShape(14.dp)
val ControlShape = RoundedCornerShape(10.dp)
val BadgeShape = RoundedCornerShape(8.dp)

val RpgtlShapes = Shapes(
    extraSmall = BadgeShape,
    small = ControlShape,
    medium = CardShape,
    large = RoundedCornerShape(16.dp),
    extraLarge = RoundedCornerShape(20.dp),
)

private val LightColors = lightColorScheme(
    primary = AccentLight,
    onPrimary = Color.White,
    primaryContainer = AccentSoftLight,
    onPrimaryContainer = AccentLight,
    secondary = MutedLight,
    onSecondary = Color.White,
    secondaryContainer = AccentSoftLight,
    onSecondaryContainer = AccentLight,
    tertiary = WarnLight,
    onTertiary = Color.White,
    background = BgLight,
    onBackground = FgLight,
    surface = CardLight,
    onSurface = FgLight,
    surfaceVariant = RaiseLight,
    onSurfaceVariant = MutedLight,
    surfaceContainerLowest = CardLight,
    surfaceContainerLow = CardLight,
    surfaceContainer = RaiseLight,
    surfaceContainerHigh = RaiseLight,
    surfaceContainerHighest = BorderLight,
    outline = BorderLight,
    outlineVariant = BorderLight,
    error = ErrorLight,
    onError = Color.White,
    errorContainer = ErrorSoftLight,
    onErrorContainer = ErrorLight,
)

private val DarkColors = darkColorScheme(
    primary = AccentDark,
    onPrimary = Color(0xFF0D1326),
    primaryContainer = AccentSoftDark,
    onPrimaryContainer = Color(0xFFC7D2FE),
    secondary = MutedDark,
    onSecondary = BgDark,
    secondaryContainer = AccentSoftDark,
    onSecondaryContainer = Color(0xFFC7D2FE),
    tertiary = WarnDark,
    onTertiary = Color(0xFF211600),
    background = BgDark,
    onBackground = FgDark,
    surface = CardDark,
    onSurface = FgDark,
    surfaceVariant = RaiseDark,
    onSurfaceVariant = MutedDark,
    surfaceContainerLowest = BgDark,
    surfaceContainerLow = CardDark,
    surfaceContainer = CardDark,
    surfaceContainerHigh = RaiseDark,
    surfaceContainerHighest = RaiseHighDark,
    outline = BorderDark,
    outlineVariant = BorderDark,
    error = ErrorDark,
    onError = Color(0xFF2B0B0F),
    errorContainer = ErrorSoftDark,
    onErrorContainer = ErrorDark,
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
        shapes = RpgtlShapes,
        content = content,
    )
}
