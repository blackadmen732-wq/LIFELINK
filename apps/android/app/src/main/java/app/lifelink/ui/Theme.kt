
package app.lifelink.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color

// LIFELINK galaxy palette

val MidnightBlack = Color(0xFF080A18)
val SurfaceDark = Color(0xFF171827)
val SurfaceElevated = Color(0xFF242438)

val ElectricRaspberry = Color(0xFFE81778)
val ElectricViolet = Color(0xFF8A267E)

val SoftRose = Color(0xFFFFB4D2)
val FrostWhite = Color(0xFFF5F4FA)
val MutedText = Color(0xFFA5A3B5)

val IncomingBubble = Color(0xFF29283B)

val BrandGradient = Brush.linearGradient(
    colors = listOf(
        ElectricRaspberry,
        ElectricViolet
    )
)

val OutgoingBubble = Brush.linearGradient(
    colors = listOf(
        Color(0xFFB80D69),
        Color(0xFF80104F)
    )
)

@Composable
fun LifelinkTheme(
    content: @Composable () -> Unit
) {
    MaterialTheme(
        colorScheme = darkColorScheme(
            primary = ElectricRaspberry,
            secondary = ElectricViolet,
            tertiary = SoftRose,
            background = MidnightBlack,
            surface = SurfaceDark,
            onPrimary = FrostWhite,
            onBackground = FrostWhite,
            onSurface = FrostWhite
        ),
        content = content
    )
}
