package app.lifelink.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color

// LIFELINK brand palette
val ElectricRaspberry = Color(0xFFFF256B)
val ElectricViolet = Color(0xFF8A00FF)
val MidnightBlack = Color(0xFF0B0B14)
val FrostWhite = Color(0xFFF5F6FA)
val SoftRose = Color(0xFFFFB3D1)

val BrandGradient = Brush.linearGradient(listOf(ElectricRaspberry, ElectricViolet))

@Composable
fun LifelinkTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = darkColorScheme(
            primary = ElectricRaspberry,
            secondary = ElectricViolet,
            tertiary = SoftRose,
            background = MidnightBlack,
            surface = Color(0xFF151524),
            onPrimary = FrostWhite,
            onBackground = FrostWhite,
            onSurface = FrostWhite,
        ),
        content = content,
    )
}
