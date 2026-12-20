package com.conipainter.app.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

object CpColors {
    val Accent = Color(0xFF2DD4BF)
    val AccentDim = Color(0xFF134E4A)
    val Amber = Color(0xFFFBBF24)
    val Rose = Color(0xFFFB7185)
    val Panel = Color(0xE814161B)
    val PanelSolid = Color(0xFF14161B)
    val PanelElevated = Color(0xFF1D2028)
    val PanelSoft = Color(0xCC1B1E26)
    val Stroke = Color(0x33FFFFFF)
    val TextPrimary = Color(0xFFF1F3F5)
    val TextSecondary = Color(0xFF9AA3AF)
    val TextMuted = Color(0xFF6B7280)
    val CanvasBackdrop = Color(0xFF0E1014)
    val Danger = Color(0xFFF87171)
}

private val CpColorScheme = darkColorScheme(
    primary = CpColors.Accent,
    onPrimary = Color(0xFF04201C),
    primaryContainer = CpColors.AccentDim,
    onPrimaryContainer = Color(0xFFCCFBF1),
    secondary = CpColors.Amber,
    onSecondary = Color(0xFF241A00),
    tertiary = CpColors.Rose,
    background = CpColors.CanvasBackdrop,
    onBackground = CpColors.TextPrimary,
    surface = CpColors.PanelSolid,
    onSurface = CpColors.TextPrimary,
    surfaceVariant = CpColors.PanelElevated,
    onSurfaceVariant = CpColors.TextSecondary,
    outline = CpColors.Stroke,
    error = CpColors.Danger
)

private val CpTypography = Typography(
    titleMedium = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 16.sp, letterSpacing = 0.2.sp),
    titleSmall = TextStyle(fontWeight = FontWeight.SemiBold, fontSize = 14.sp),
    bodyMedium = TextStyle(fontSize = 14.sp),
    bodySmall = TextStyle(fontSize = 12.sp),
    labelMedium = TextStyle(fontWeight = FontWeight.Medium, fontSize = 12.sp),
    labelSmall = TextStyle(fontWeight = FontWeight.Medium, fontSize = 11.sp)
)

@Composable
fun ConiPainterTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = CpColorScheme,
        typography = CpTypography,
        content = content
    )
}
