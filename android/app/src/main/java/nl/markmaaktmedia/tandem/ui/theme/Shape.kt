package nl.markmaaktmedia.tandem.ui.theme

import androidx.compose.foundation.shape.CornerSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Shapes
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp

val TandemShapes = Shapes(
    extraSmall = RoundedCornerShape(CornerSize(8.dp)),
    small = RoundedCornerShape(CornerSize(14.dp)),
    medium = RoundedCornerShape(CornerSize(20.dp)),
    large = RoundedCornerShape(CornerSize(28.dp)),
    extraLarge = RoundedCornerShape(CornerSize(36.dp)),
)

/** The pill used for badges, chips and the navigation indicator. */
val PillShape = RoundedCornerShape(percent = 50)

/**
 * A squircle with continuous corners, the kind where the curve blends into the
 * straight edge instead of meeting it.
 *
 * A plain rounded rectangle has a visible seam at each corner: the arc stops and the
 * line starts, and at the 28dp radius this app uses everywhere that seam is easy to
 * see. This draws the corner as a pair of cubics whose control points run along the
 * edges, so curvature ramps up rather than switching on. It is the difference
 * between a card that looks drawn and one that looks moulded.
 *
 * The corner is capped at 40 percent of the shorter side, because past that the
 * control points cross and the shape folds in on itself.
 */
class SquircleShape(private val radius: Dp) : Shape {

    override fun createOutline(
        size: Size,
        layoutDirection: LayoutDirection,
        density: Density,
    ): Outline {
        val maxRadius = minOf(size.width, size.height) * 0.36f
        val r = with(density) { radius.toPx() }.coerceAtMost(maxRadius)
        if (r <= 0f) {
            return Outline.Rectangle(androidx.compose.ui.geometry.Rect(Offset.Zero, size))
        }

        // How far along the edge the corner starts, and where the control points sit.
        val extend = r * SMOOTHING
        val control = r * CONTROL

        val path = Path().apply {
            moveTo(extend, 0f)
            lineTo(size.width - extend, 0f)
            cubicTo(
                size.width - control, 0f,
                size.width, control,
                size.width, extend,
            )
            lineTo(size.width, size.height - extend)
            cubicTo(
                size.width, size.height - control,
                size.width - control, size.height,
                size.width - extend, size.height,
            )
            lineTo(extend, size.height)
            cubicTo(
                control, size.height,
                0f, size.height - control,
                0f, size.height - extend,
            )
            lineTo(0f, extend)
            cubicTo(
                0f, control,
                control, 0f,
                extend, 0f,
            )
            close()
        }
        return Outline.Generic(path)
    }

}

/** Corner reach along the edge. Higher spreads the curve further out. */
private const val SMOOTHING = 1.28f

/** Control point distance. Tuned against the reach so the join stays smooth. */
private const val CONTROL = 0.34f

/**
 * Only the corners of a [SquircleShape], each with a straight [arm] on both ends, to frame something with. For brackets that run
 * parallel to a squircle they sit in or around, [radius] is the radius of that squircle minus or plus the distance between the two.
 */
fun squircleBrackets(left: Float, top: Float, right: Float, bottom: Float, radius: Float, arm: Float): Path {
    val extend = radius * SMOOTHING
    val control = radius * CONTROL
    return Path().apply {
        moveTo(left, top + extend + arm)
        lineTo(left, top + extend)
        cubicTo(left, top + control, left + control, top, left + extend, top)
        lineTo(left + extend + arm, top)

        moveTo(right - extend - arm, top)
        lineTo(right - extend, top)
        cubicTo(right - control, top, right, top + control, right, top + extend)
        lineTo(right, top + extend + arm)

        moveTo(right, bottom - extend - arm)
        lineTo(right, bottom - extend)
        cubicTo(right, bottom - control, right - control, bottom, right - extend, bottom)
        lineTo(right - extend - arm, bottom)

        moveTo(left + extend + arm, bottom)
        lineTo(left + extend, bottom)
        cubicTo(left + control, bottom, left, bottom - control, left, bottom - extend)
        lineTo(left, bottom - extend - arm)
    }
}

/**
 * The corner treatment for an item inside a grouped list.
 *
 * Outer corners of the group stay large and the ones facing a neighbour pull in to
 * almost nothing, so a block of settings reads as one rounded slab that has been cut
 * rather than as a stack of separate cards. A single item in a group keeps all four
 * corners large, which is why the count matters and not just the position.
 */
fun groupedShape(index: Int, total: Int): RoundedCornerShape {
    // The same round as a card on the start page (CardSquircle), so a group and a card next to it match (Mark, 2026-12-06).
    val outer = 22.dp
    val inner = 4.dp
    return when {
        total <= 1 -> RoundedCornerShape(outer)
        index == 0 -> RoundedCornerShape(topStart = outer, topEnd = outer, bottomStart = inner, bottomEnd = inner)
        index == total - 1 -> RoundedCornerShape(topStart = inner, topEnd = inner, bottomStart = outer, bottomEnd = outer)
        else -> RoundedCornerShape(inner)
    }
}

/** The gap between grouped items, kept small so the group still reads as one block. */
val GroupedSpacing = 2.dp

// 22 and not 28: rounder read as soft and made what sits in a corner look squeezed into the bend (Mark, 2026-12-05).
val CardSquircle = SquircleShape(22.dp)
val SheetRadius = 36.dp
val SheetSquircle = SquircleShape(SheetRadius)
