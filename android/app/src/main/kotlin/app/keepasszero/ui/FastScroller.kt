package app.keepasszero.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

/**
 * A handle at the edge of a long list. It shows while the list moves, and drags it from end to end;
 * [letterAt] says where one is. Screen readers have their own way through a list.
 */
@Composable
fun FastScroller(list: LazyListState, modifier: Modifier = Modifier, letterAt: (Int) -> String?) = BoxWithConstraints(
    modifier.fillMaxHeight().width(120.dp).clearAndSetSemantics { },
) {
    var dragged by remember { mutableStateOf<Float?>(null) }
    val isWanted = list.isScrollInProgress || dragged != null
    var isShown by remember { mutableStateOf(false) }
    LaunchedEffect(isWanted) {
        if (!isWanted) delay(1_200)
        isShown = isWanted
    }
    val seen by animateFloatAsState(if (isShown) 1f else 0f, label = "handle")
    if (seen == 0f) return@BoxWithConstraints
    val way = with(LocalDensity.current) { (maxHeight - HANDLE).toPx() }.coerceAtLeast(1f)
    val part by remember(list) {
        derivedStateOf {
            val info = list.layoutInfo
            val last = (info.totalItemsCount - info.visibleItemsInfo.size).coerceAtLeast(1)
            val first = info.visibleItemsInfo.firstOrNull()
            val inside = if (first == null || first.size == 0) 0f else -first.offset.toFloat().coerceAtMost(0f) / first.size
            ((list.firstVisibleItemIndex + inside) / last).coerceIn(0f, 1f)
        }
    }
    val at = dragged ?: part
    Row(
        Modifier.align(Alignment.TopEnd).offset { IntOffset(0, (at * way).roundToInt()) }.graphicsLayer { alpha = seen },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val first by remember(list) { derivedStateOf { list.firstVisibleItemIndex } }
        val letter = if (dragged == null) null else letterAt(first)
        if (letter != null) {
            Surface(shape = CircleShape, color = MaterialTheme.colorScheme.primaryContainer, shadowElevation = 3.dp) {
                Box(Modifier.size(HANDLE), contentAlignment = Alignment.Center) { Text(letter, style = MaterialTheme.typography.titleLarge) }
            }
        }
        Box(
            Modifier.width(32.dp).height(HANDLE).systemGestureExclusion().pointerInput(list, way) {
                detectVerticalDragGestures(
                    onDragStart = { dragged = part }, onDragEnd = { dragged = null }, onDragCancel = { dragged = null },
                ) { change, by ->
                    change.consume()
                    val now = ((dragged ?: part) + by / way).coerceIn(0f, 1f)
                    dragged = now
                    val info = list.layoutInfo
                    list.requestScrollToItem((now * (info.totalItemsCount - info.visibleItemsInfo.size + 1).coerceAtLeast(0)).roundToInt())
                }
            },
            contentAlignment = Alignment.CenterEnd,
        ) {
            Box(Modifier.padding(end = 5.dp).width(6.dp).height(HANDLE).clip(CircleShape).background(MaterialTheme.colorScheme.primary))
        }
    }
}

private val HANDLE = 52.dp
