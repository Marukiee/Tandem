package nl.markmaaktmedia.tandem.screen

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.os.SystemClock
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.expandVertically
import androidx.compose.animation.scaleIn
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusTarget
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isAltPressed
import androidx.compose.ui.input.key.isCtrlPressed
import androidx.compose.ui.input.key.isMetaPressed
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.nativeKeyCode
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import nl.markmaaktmedia.tandem.R
import androidx.compose.foundation.layout.width
import nl.markmaaktmedia.tandem.ui.remote.rememberPressState
import nl.markmaaktmedia.tandem.ui.remote.Joins
import nl.markmaaktmedia.tandem.ui.remote.GroupTone
import nl.markmaaktmedia.tandem.ui.remote.GroupButton
import nl.markmaaktmedia.tandem.graph
import nl.markmaaktmedia.tandem.engine.reachable
import nl.markmaaktmedia.tandem.ui.components.PillLoader
import nl.markmaaktmedia.tandem.ui.screens.missing
import nl.markmaaktmedia.tandem.ui.components.PresenceDot
import nl.markmaaktmedia.tandem.ui.components.PrimaryPillButton
import nl.markmaaktmedia.tandem.ui.components.SecondaryPillButton
import nl.markmaaktmedia.tandem.ui.components.TandemIconButton
import nl.markmaaktmedia.tandem.ui.components.bouncyClickable
import nl.markmaaktmedia.tandem.ui.remote.KeyboardPanel
import nl.markmaaktmedia.tandem.ui.remote.MacKeys
import nl.markmaaktmedia.tandem.ui.remote.Touch
import nl.markmaaktmedia.tandem.ui.theme.LocalTandemExtraColors
import nl.markmaaktmedia.tandem.ui.theme.PillShape
import nl.markmaaktmedia.tandem.ui.theme.TandemIcons
import nl.markmaaktmedia.tandem.ui.theme.TandemMotion
import uniffi.tandem_core.TandemMediaInput
import kotlin.math.roundToInt

private fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

/**
 * The screen of a Mac on the phone, with the mouse and keyboard of that Mac under the fingers. With [extend] it is not the screen the Mac has:
 * the Mac makes a display of its own for this phone, as many pixels as the phone has and standing the way the phone does, and the fingers
 * click where they touch.
 */
@Composable
fun ScreenViewerScreen(id: String, onBack: () -> Unit, extend: Boolean = false) {
    val context = LocalContext.current
    val graph = context.graph
    val viewer = graph.screen
    val activity = context.findActivity()
    val view = LocalView.current
    val haptics = LocalHapticFeedback.current
    val density = LocalDensity.current

    val devices by graph.host.devices.collectAsState()
    val selfInactive by graph.host.selfInactive.collectAsState()
    val device = devices.firstOrNull { it.id == id }
    val name = device?.name ?: ""
    val online = device?.reachable(selfInactive) == true
    // Another phone: the finger is a finger there, with its own Back, Home and Recents under the picture.
    val phone = !extend && device?.platform == uniffi.tandem_core.TandemPlatform.ANDROID

    val state by viewer.state.collectAsState()
    val info by viewer.info.collectAsState()
    val picture by viewer.picture.collectAsState()
    val stalled by viewer.stalled.collectAsState()
    val stats by viewer.stats.collectAsState()

    // The session outlives the screen being rebuilt for a rotation, and ends when the person leaves.
    DisposableEffect(id, extend) {
        viewer.open(id, extend)
        onDispose { if (activity?.isChangingConfigurations != true) viewer.close() }
    }
    // A second screen goes on the side of the computer that this phone lies on, which the computer finds by playing a sound that the phone
    // hears: the microphone is asked for once, here, where it is clear what it is for.
    val micAsk = androidx.activity.compose.rememberLauncherForActivityResult(androidx.activity.result.contract.ActivityResultContracts.RequestPermission()) {}
    LaunchedEffect(extend) {
        val granted = androidx.core.content.ContextCompat.checkSelfPermission(context, android.Manifest.permission.RECORD_AUDIO) ==
            android.content.pm.PackageManager.PERMISSION_GRANTED
        val prefs = context.getSharedPreferences("side", android.content.Context.MODE_PRIVATE)
        if (extend && !granted && !prefs.getBoolean("asked", false)) {
            prefs.edit().putBoolean("asked", true).apply()
            micAsk.launch(android.Manifest.permission.RECORD_AUDIO)
        }
    }
    // Picked up and put down somewhere else: the computer finds again on which side of it the phone lies, and moves the screen there.
    DisposableEffect(extend, id) {
        val watcher = if (extend) {
            nl.markmaaktmedia.tandem.live.MoveWatcher(context) {
                // Turned in the hand and put down where it was: the side is the same.
                if (!viewer.turnedLately()) graph.scope.launch { runCatching { graph.host.engine?.sideMoved(listOf(id)) } }
            }.also { it.start() }
        } else {
            null
        }
        onDispose { watcher?.stop() }
    }
    // A second screen stands the way the phone is held when the other computer turns its screen along, and the phone is turned the way it
    // stands, whatever the lock of the rotation says, as before. A computer that cannot turn it made it lying down, so it is used that way.
    val turns = extend && device?.caps?.contains(SessionPolicy.TURN_CAP) == true
    DisposableEffect(extend, turns) {
        val before = activity?.requestedOrientation
        if (extend) {
            activity?.requestedOrientation = if (turns) android.content.pm.ActivityInfo.SCREEN_ORIENTATION_FULL_SENSOR
            else android.content.pm.ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        }
        onDispose { if (extend && before != null) activity?.requestedOrientation = before }
    }
    val orientation = LocalConfiguration.current.orientation
    LaunchedEffect(turns, orientation) { if (turns) viewer.turned() }
    // The computer is locked and offers to unlock: once a fingerprint says so, it types its own password on its lock screen.
    val unlockAsk by viewer.unlockAsk.collectAsState()
    DisposableEffect(unlockAsk) {
        val cancel = if (unlockAsk && activity != null) {
            UnlockPrompt.ask(activity, device?.name ?: "", onYes = viewer::unlockConfirmed, onNo = viewer::unlockDeclined)
        } else {
            null
        }
        onDispose { cancel?.cancel() }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { viewer.pause() }
    LifecycleEventEffect(Lifecycle.Event.ON_START) { viewer.resume() }

    // Full screen, awake, and the system bars only on a swipe from the edge.
    DisposableEffect(Unit) {
        val window = activity?.window
        val controller = window?.let { WindowCompat.getInsetsController(it, view) }
        controller?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        controller?.hide(WindowInsetsCompat.Type.systemBars())
        window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose {
            controller?.show(WindowInsetsCompat.Type.systemBars())
            window?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    // Where the picture sits. The numbers live outside the composition; `version` says when to look at them again.
    val transform = remember { ViewTransform() }
    var version by remember { mutableIntStateOf(0) }
    LaunchedEffect(info?.width, info?.height) {
        info?.let { transform.setVideo(it.width.toFloat(), it.height.toFloat()) }
        version++
    }

    var keyboard by remember { mutableStateOf(false) }
    var mods by remember { mutableIntStateOf(0) }
    var direct by remember(extend) { mutableStateOf(extend || viewer.directTouch) }
    // The menu under the name, and in it the numbers of the connection, folded away until Quality is pressed.
    var menuOpen by remember { mutableStateOf(false) }
    var showStats by remember { mutableStateOf(false) }
    var dragging by remember { mutableStateOf(false) }
    var barShownAt by remember { mutableLongStateOf(SystemClock.uptimeMillis()) }
    // The bar of a screen that is looked at stays: after a few quiet seconds it only dims, so it is never a small handle to find at the top of the
    // screen. On a second screen the top of the picture belongs to the computer (its menu bar, the title bars of its windows), so there the bar goes
    // away altogether and a swipe down from the top edge, which also brings the bars of the system, brings it back.
    var barVisible by remember { mutableStateOf(true) }
    var barBounds by remember { mutableStateOf(Rect.Zero) }
    var nameBounds by remember { mutableStateOf(Rect.Zero) }

    fun touchBar() {
        barShownAt = SystemClock.uptimeMillis()
        barVisible = true
    }

    // Over a zoomed picture the bar is gone: a touch on its place, or a little under it for a thumb, brings it back. The touch handler
    // lives longer than one composition, so it reads this as it is now.
    val barRoom = with(density) { 24.dp.toPx() }
    val barTapNow by androidx.compose.runtime.rememberUpdatedState<(androidx.compose.ui.geometry.Offset) -> Boolean> { at ->
        val hidden = !barVisible && !extend && transform.zoom > 1.01f
        if (hidden && barBounds != Rect.Zero && at.y <= barBounds.bottom + barRoom && at.x in barBounds.left..barBounds.right) {
            touchBar()
            true
        } else {
            false
        }
    }

    val systemBarsShown = WindowInsets.statusBars.getTop(density) > 0
    LaunchedEffect(systemBarsShown) { if (systemBarsShown && extend) touchBar() }

    // The bar steps aside after a few seconds, but stays while there is something to read in it or the keyboard is up. Zoomed in, every
    // bit of the screen is for the picture: the bar goes altogether, also with the keyboard up, and a tap where it was brings it back.
    val settled = state is ViewerState.Streaming && picture && !stalled
    val zoomedIn = version >= 0 && transform.zoom > 1.01f
    LaunchedEffect(barShownAt, settled, keyboard, zoomedIn, menuOpen) {
        if (settled && !menuOpen && (!keyboard || zoomedIn)) {
            delay(BAR_MILLIS)
            barVisible = false
        } else {
            barVisible = true
        }
    }

    // ---- What the fingers do -----------------------------------------------------------------

    /** Where the pointer is on the picture: placed there by the phone while zoomed in, otherwise an estimate. */
    var pointerFx by remember { mutableStateOf(0.5f) }
    var pointerFy by remember { mutableStateOf(0.5f) }
    /** The phone put the pointer where it is, by a touch or while zoomed in, so it is not a guess. */
    var pointerKnown by remember { mutableStateOf(false) }
    /** Where on the picture the typing goes, kept in sight above the keyboard as it opens; null leaves the picture where it is. */
    var typingAt by remember { mutableStateOf<Pair<Float, Float>?>(null) }

    fun sendKey(usage: Int, keyMods: Int, text: String = "") {
        viewer.send(TandemMediaInput.Key(usage.toUInt(), true, keyMods.toUShort(), text))
        viewer.send(TandemMediaInput.Key(usage.toUInt(), false, keyMods.toUShort(), ""))
    }

    val slop = LocalViewConfiguration.current.touchSlop
    val output = remember(viewer, transform) {
        object : ViewerOutput {
            /** Zoomed in, the phone puts the pointer where it is and so knows where it is (see [pointerMove]). */
            private var placing = false

            override fun pointerMove(dx: Float, dy: Float) {
                val (x, y) = viewer.pointerMapper.move(dx, dy, transform.scale)
                if (x == 0 && y == 0) return
                if (transform.zoom > 1.02f && transform.videoWidth > 0f && transform.videoHeight > 0f) {
                    // Zoomed in, the pointer is placed by the phone: in the middle of what is shown when it starts, and from there it
                    // goes with the finger while the picture moves under it, so it stays in the middle. With relative moves the phone
                    // only guessed where the pointer was (from the middle of the screen, where it seldom is), and a picture centred on
                    // that guess left the real pointer beside it or off the screen.
                    if (!placing) {
                        val (cx, cy) = transform.toPicture(transform.viewWidth / 2f, transform.viewHeight / 2f)
                        pointerFx = cx
                        pointerFy = cy
                        placing = true
                    }
                    pointerFx = (pointerFx + x / transform.videoWidth).coerceIn(0f, 1f)
                    pointerFy = (pointerFy + y / transform.videoHeight).coerceIn(0f, 1f)
                    pointerKnown = true
                    viewer.send(TandemMediaInput.PointerAbs(pointerFx, pointerFy))
                    transform.centerOn(pointerFx, pointerFy)
                    version++
                    return
                }
                // Not zoomed: the computer moves its own pointer, with what its person may have done with the mouse in between.
                placing = false
                pointerKnown = false
                viewer.send(TandemMediaInput.PointerRel(x.toShort(), y.toShort()))
                if (transform.videoWidth > 0f && transform.videoHeight > 0f) {
                    pointerFx = (pointerFx + x / transform.videoWidth).coerceIn(0f, 1f)
                    pointerFy = (pointerFy + y / transform.videoHeight).coerceIn(0f, 1f)
                }
            }

            override fun pointerTo(x: Float, y: Float) {
                val (fx, fy) = transform.toPicture(x, y)
                pointerFx = fx
                pointerFy = fy
                pointerKnown = true
                // Put by a touch, so known: a move after it goes on from here when zoomed.
                placing = transform.zoom > 1.02f
                viewer.send(TandemMediaInput.PointerAbs(fx, fy))
            }

            override fun button(button: Int, down: Boolean, clicks: Int) {
                viewer.send(TandemMediaInput.Button(button.toUByte(), down, clicks.toUByte()))
            }

            override fun scroll(dx: Float, dy: Float) {
                val (x, y) = viewer.pointerMapper.scroll(dx, dy, transform.scale)
                if (x != 0 || y != 0) viewer.send(TandemMediaInput.Scroll(x.toShort(), y.toShort()))
            }

            override fun zoom(factor: Float, focalX: Float, focalY: Float) {
                // The fingers decide what is shown from here.
                typingAt = null
                transform.zoomBy(factor, focalX, focalY)
                version++
            }

            override fun pan(dx: Float, dy: Float) {
                typingAt = null
                transform.panBy(dx, dy)
                version++
            }

            override fun feedback(kind: ViewerFeedback) {
                haptics.performHapticFeedback(
                    when (kind) {
                        ViewerFeedback.Click -> HapticFeedbackType.TextHandleMove
                        ViewerFeedback.LongPress -> HapticFeedbackType.LongPress
                        ViewerFeedback.DragStart -> HapticFeedbackType.GestureThresholdActivate
                    },
                )
            }

            override fun dragging(active: Boolean) {
                dragging = active
            }
        }
    }
    val gestures = remember(output, slop) { ViewerGestures(ViewerConfig(slop = slop), output) }
    val fingers = remember(output, slop) {
        FingerGestures(slop, output) { x, y ->
            x >= transform.left && x <= transform.left + transform.pictureWidth && y >= transform.top && y <= transform.top + transform.pictureHeight
        }
    }
    gestures.direct = direct
    DisposableEffect(gestures, fingers) {
        onDispose {
            gestures.cancel()
            fingers.cancel()
        }
    }
    val streaming = state is ViewerState.Streaming
    LaunchedEffect(streaming) {
        if (!streaming) {
            gestures.cancel()
            fingers.cancel()
        }
    }

    // What cannot be done on the other phone yet is grey, and a tap on it says why: once in a while, not with every finger.
    val control = info?.control == true
    var toldAt by remember { mutableLongStateOf(0L) }
    fun tellWhyNot() {
        val now = SystemClock.uptimeMillis()
        if (now - toldAt < WHY_MILLIS) return
        toldAt = now
        val why = when {
            !streaming -> context.getString(R.string.screen_connecting, name)
            device?.missing("control") != null -> context.getString(R.string.phone_touch_why_access, name)
            else -> context.getString(R.string.phone_touch_why_policy, name)
        }
        android.widget.Toast.makeText(context, why, android.widget.Toast.LENGTH_LONG).show()
    }

    // The touch handler lives longer than one composition: it asks with what is true now.
    val whyNotNow by androidx.compose.runtime.rememberUpdatedState<() -> Unit> { tellWhyNot() }

    /** A button of the other phone: Back is 1, Home 2 and Recents 3 of the buttons of a mouse there (see `RemoteInput`). */
    fun phoneButton(button: Int) {
        viewer.send(TandemMediaInput.Button(button.toUByte(), true, 1u))
        viewer.send(TandemMediaInput.Button(button.toUByte(), false, 1u))
    }

    // A modifier switched on is held down on the computer until it is switched off, as a key that is pressed: for every key and click
    // in between. It used to count for the next key only, while the computer kept it held.
    fun holdModifier(bit: Int, down: Boolean) {
        viewer.send(TandemMediaInput.Key(Keys.modifierUsage(bit).toUInt(), down, mods.toUShort(), ""))
    }

    /** A modifier on the panel is down while a finger holds it, and comes up with that finger. */
    fun pressModifier(bit: Int, down: Boolean) {
        if ((mods and bit != 0) == down) return
        mods = if (down) mods or bit else mods and bit.inv()
        holdModifier(bit, down)
    }

    fun releaseModifiers() {
        for (bit in listOf(Keys.SHIFT, Keys.CTRL, Keys.ALT, Keys.META)) if (mods and bit != 0) {
            mods = mods and bit.inv()
            holdModifier(bit, false)
        }
    }

    fun typeText(text: String) {
        val armed = mods
        val plain = StringBuilder()
        fun flush() {
            if (plain.isNotEmpty()) viewer.send(TandemMediaInput.Text(plain.toString()))
            plain.clear()
        }
        for (char in text) {
            if (armed != 0 || char == '\n') {
                val stroke = MacKeys.strokeFor(char)
                val usage = stroke?.let { Keys.hidForMac(it.code) }
                if (stroke != null && usage != null) {
                    flush()
                    sendKey(usage, armed or stroke.mods)
                    continue
                }
            }
            plain.append(char)
        }
        flush()
    }

    fun pressKey(code: Short) {
        val usage = Keys.hidForMac(code) ?: return
        sendKey(usage, mods)
    }

    // The switches are on the keyboard: with it closed none stays held on the computer, out of sight.
    LaunchedEffect(keyboard) { if (!keyboard) releaseModifiers() }

    fun hardwareKey(event: KeyEvent): Boolean {
        if (!viewer.canControl) return false
        val down = when (event.type) {
            KeyEventType.KeyDown -> true
            KeyEventType.KeyUp -> false
            else -> return false
        }
        val usage = Keys.hidForAndroid(event.key.nativeKeyCode) ?: return false
        var keyMods = 0
        if (event.isShiftPressed) keyMods = keyMods or Keys.SHIFT
        if (event.isCtrlPressed) keyMods = keyMods or Keys.CTRL
        if (event.isAltPressed) keyMods = keyMods or Keys.ALT
        if (event.isMetaPressed) keyMods = keyMods or Keys.META
        viewer.send(TandemMediaInput.Key(usage.toUInt(), down, keyMods.toUShort(), ""))
        return true
    }

    BackHandler {
        if (keyboard) keyboard = false else onBack()
    }

    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }

    // ---- The screen ---------------------------------------------------------------------------

    // The keyboard covers the lower part of the screen. The picture is fitted in what is left above it, and moves there with
    // a spring as the keyboard comes and goes, so what you are typing into stays in sight.
    var rootWidth by remember { mutableStateOf(0f) }
    var rootHeight by remember { mutableStateOf(0f) }
    var panelHeight by remember { mutableStateOf(0f) }
    val reserved by androidx.compose.animation.core.animateFloatAsState(
        if (keyboard) panelHeight else 0f, TandemMotion.spatial(), label = "keyboardRoom",
    )
    // A zoomed picture goes up along with the keyboard, so the place being typed into is not under it: the password field low in
    // the middle of a locked Mac, or the pointer where the phone put it. Anywhere else nobody knows where the typing goes, and the
    // picture stays where the fingers left it.
    LaunchedEffect(keyboard) {
        typingAt = when {
            !keyboard -> null
            device?.platform == uniffi.tandem_core.TandemPlatform.MAC_OS && device.status.locked == true -> 0.5f to 1f
            pointerKnown -> pointerFx to pointerFy
            else -> null
        }
    }
    LaunchedEffect(rootWidth, rootHeight, reserved) {
        if (rootWidth > 0f && rootHeight > 0f) {
            transform.setView(rootWidth, (rootHeight - reserved).coerceAtLeast(rootHeight / 4f))
            if (keyboard) typingAt?.let { (fx, fy) -> transform.centerOn(fx, fy) }
            version++
        }
    }
    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black)
            .onSizeChanged {
                rootWidth = it.width.toFloat()
                rootHeight = it.height.toFloat()
            }
            .focusRequester(focus)
            .focusTarget()
            .onPreviewKeyEvent { if (keyboard) false else hardwareKey(it) },
    ) {
        // Reading the version is what makes the picture follow the fingers.
        val tick = version
        val picW = if (transform.videoWidth > 0f) transform.pictureWidth else transform.viewWidth
        val picH = if (transform.videoWidth > 0f) transform.pictureHeight else transform.viewHeight
        val picLeft = if (transform.videoWidth > 0f) transform.left else 0f
        val picTop = if (transform.videoWidth > 0f) transform.top else 0f

        VideoSurface(
            viewer = viewer,
            videoWidth = info?.width ?: 0,
            videoHeight = info?.height ?: 0,
            modifier = Modifier.layout { measurable, constraints ->
                val w = picW.roundToInt().coerceAtLeast(1)
                val h = picH.roundToInt().coerceAtLeast(1)
                val placeable = measurable.measure(Constraints.fixed(w, h))
                layout(constraints.maxWidth, constraints.maxHeight) { placeable.place(picLeft.roundToInt(), picTop.roundToInt()) }
            },
        )
        if (tick < 0) Box(Modifier.size(0.dp))

        // The fingers, over the picture.
        Box(
            Modifier
                .fillMaxSize()
                .then(
                    if (phone) {
                        Modifier.fingerTouch(fingers, canTouch = { viewer.canControl }, onTouch = ::touchBar, onRefused = { whyNotNow() })
                    } else {
                        // On a second screen a touch is a click and nothing else: it does not bring the bar back.
                        Modifier.viewerTouch(gestures, barTap = { barTapNow(it) }) { if (!extend) touchBar() }
                    },
                ),
        )

        Overlay(
            state = state,
            picture = picture,
            stalled = stalled,
            online = online,
            name = name,
            onRetry = { viewer.retry() },
            onClose = onBack,
            platform = device?.platform,
            // Locked, and it lets this phone unlock it: the fingerprint, the unlock, and the screen asked for again once it opened.
            onUnlock = if (device?.online == true && device.status.unlock == true && activity != null) {
                {
                    UnlockPrompt.ask(activity, device.name, onYes = {
                        graph.scope.launch {
                            runCatching { graph.host.engine?.unlock(id) }
                            kotlinx.coroutines.delay(2_000)
                            viewer.retry()
                        }
                    }, onNo = {})
                }
            } else {
                null
            },
        )

        // The slim bar at the top. It stays: a quiet bar is dimmed, a touch brings it back to full.
        val insets = WindowInsets.systemBars.union(WindowInsets.displayCutout)
        val barAlpha by androidx.compose.animation.core.animateFloatAsState(
            if (barVisible) 1f else if (extend || zoomedIn) 0f else 0.55f, TandemMotion.fadeSpec(), label = "barAlpha",
        )
        // Gone for good when it has faded out on a second screen or over a zoomed picture: an invisible bar would still take the touches.
        if (!(extend || zoomedIn) || barVisible || barAlpha > 0.02f) Box(Modifier.align(Alignment.TopCenter).graphicsLayer { alpha = barAlpha }) {
            ControlBar(
                name = name,
                online = online,
                state = state,
                stalled = stalled,
                control = control,
                dragging = dragging,
                keyboardOn = keyboard,
                direct = direct,
                showMode = !phone,
                keyboardReady = !phone || control,
                onRefused = ::tellWhyNot,
                menuOpen = menuOpen,
                modifier = Modifier.windowInsetsPadding(insets).padding(horizontal = 12.dp, vertical = 8.dp),
                onBarBounds = { barBounds = it },
                onNameBounds = { nameBounds = it },
                onClose = onBack,
                onKeyboard = {
                    keyboard = !keyboard
                    touchBar()
                },
                onMode = {
                    direct = !direct
                    viewer.directTouch = direct
                    touchBar()
                },
                onMenu = {
                    menuOpen = !menuOpen
                    touchBar()
                },
            )
        }

        // An open menu closes with a touch anywhere else, which does nothing more.
        if (menuOpen) Box(
            Modifier.fillMaxSize().pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false).consume()
                    menuOpen = false
                }
            },
        )

        // The menu hangs under the name, centred on it, and unfolds out of the bar.
        val playingHere by nl.markmaaktmedia.tandem.audio.ScreenSound.playingHere.collectAsState()
        AnimatedVisibility(
            visible = menuOpen,
            modifier = Modifier.layout { measurable, constraints ->
                val panel = measurable.measure(constraints.copy(minWidth = 0, minHeight = 0))
                val gap = 8.dp.roundToPx()
                val x = (nameBounds.center.x - panel.width / 2f).roundToInt().coerceIn(gap, (constraints.maxWidth - panel.width - gap).coerceAtLeast(gap))
                val y = (barBounds.bottom + gap).roundToInt()
                layout(constraints.maxWidth, constraints.maxHeight) { panel.place(x, y) }
            },
            enter = menuEnter(),
            exit = menuExit(),
        ) {
            val platform = device?.platform
            ViewerMenu(
                zoomed = zoomedIn,
                there = when {
                    phone -> R.string.screen_sound_on_that_phone
                    platform == uniffi.tandem_core.TandemPlatform.MAC_OS -> R.string.screen_sound_on_mac
                    else -> R.string.screen_sound_on_computer
                },
                thereIcon = platform?.let { nl.markmaaktmedia.tandem.ui.components.platformIcon(it) } ?: TandemIcons.Laptop,
                soundHere = id in playingHere,
                statsOpen = showStats,
                stats = stats,
                info = info,
                onFit = {
                    if (transform.zoom > 1.01f) {
                        transform.reset()
                        version++
                        menuOpen = false
                    } else {
                        android.widget.Toast.makeText(context, R.string.screen_fit_already, android.widget.Toast.LENGTH_SHORT).show()
                    }
                },
                onSound = { here -> nl.markmaaktmedia.tandem.audio.ScreenSound.choose(context, id, here) },
                onStats = { showStats = !showStats },
            )
        }

        if (phone) {
            AnimatedVisibility(
                visible = !keyboard,
                modifier = Modifier.align(Alignment.BottomCenter),
                enter = fadeIn(TandemMotion.fadeSpec()) + slideInVertically(TandemMotion.spatial()) { it },
                exit = fadeOut(TandemMotion.fadeSpec()) + slideOutVertically(TandemMotion.spatial()) { it },
            ) {
                // They float over the picture, which fills the screen, and dim with the bar when it is quiet.
                PhoneButtons(
                    ready = control,
                    modifier = Modifier.windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.displayCutout))
                        .padding(horizontal = 12.dp, vertical = 8.dp)
                        .graphicsLayer { alpha = barAlpha },
                    onButton = { touchBar(); phoneButton(it) },
                    onRefused = { touchBar(); tellWhyNot() },
                )
            }
        }

        AnimatedVisibility(
            visible = keyboard,
            modifier = Modifier.align(Alignment.BottomCenter),
            enter = fadeIn(TandemMotion.fadeSpec()) + slideInVertically(TandemMotion.spatial()) { it },
            exit = fadeOut(TandemMotion.fadeSpec()) + slideOutVertically(TandemMotion.spatial()) { it },
        ) {
            Column(
                Modifier
                    .onSizeChanged { panelHeight = it.height.toFloat() }
                    .fillMaxWidth()
                    .windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.displayCutout))
                    .imePadding()
                    .padding(12.dp)
                    .clip(androidx.compose.foundation.shape.RoundedCornerShape(28.dp))
                    .background(MaterialTheme.colorScheme.surfaceContainer.copy(alpha = 0.96f))
                    .padding(12.dp),
            ) {
                KeyboardPanel(
                    mods = mods,
                    onHoldMod = ::pressModifier,
                    onText = ::typeText,
                    onKey = ::pressKey,
                    keys = !phone,
                    secret = device != null && device.status.locked == true,
                )
            }
        }
    }
}

private const val BAR_MILLIS = 3500L

/** How long a reason why something cannot be done stays the only one, so a finger that keeps trying does not stack them. */
private const val WHY_MILLIS = 2500L

/**
 * Feeds the fingers on the picture of a phone to [FingerGestures], as they come: a finger there goes down the moment one goes down here.
 * Without [canTouch] a touch does nothing there, and says why.
 */
private fun Modifier.fingerTouch(
    fingers: FingerGestures,
    canTouch: () -> Boolean,
    onTouch: () -> Unit,
    onRefused: () -> Unit,
): Modifier = pointerInput(fingers) {
    awaitEachGesture {
        val first = awaitFirstDown(requireUnconsumed = false)
        first.consume()
        onTouch()
        if (!canTouch()) {
            onRefused()
            do {
                val event = awaitPointerEvent()
                event.changes.forEach { it.consume() }
            } while (event.changes.any { it.pressed })
            return@awaitEachGesture
        }
        try {
            fingers.onFrame(listOf(Touch(first.id.value, first.position.x, first.position.y)))
            while (true) {
                val event = awaitPointerEvent()
                val down = event.changes.filter { it.pressed }
                fingers.onFrame(down.map { Touch(it.id.value, it.position.x, it.position.y) })
                event.changes.forEach { it.consume() }
                if (down.isEmpty()) break
            }
        } finally {
            // A finger that goes away mid-gesture must not stay down on the other phone.
            fingers.cancel()
        }
    }
}

/** Back, Home and Recents of the other phone, one group in the same pill and of the same size as the buttons of the bar. */
@Composable
private fun PhoneButtons(ready: Boolean, modifier: Modifier, onButton: (Int) -> Unit, onRefused: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val buttons = listOf(
        Triple(TandemIcons.Back, R.string.phone_nav_back, 1),
        Triple(TandemIcons.Home, R.string.phone_nav_home, 2),
        Triple(TandemIcons.Recents, R.string.phone_nav_recents, 3),
    )
    Row(
        modifier
            .clip(PillShape)
            .background(scheme.surfaceContainer.copy(alpha = 0.94f))
            .padding(4.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        buttons.forEachIndexed { index, (icon, label, button) ->
            val press = rememberPressState()
            GroupButton(
                press = press, height = 40.dp, joins = Joins.row(index, buttons.size),
                colors = if (ready) GroupTone.neutral() else GroupTone.unavailable(),
                modifier = Modifier.width(48.dp),
                description = stringResource(label),
                onUp = { inside -> if (inside) { if (ready) onButton(button) else onRefused() } },
            ) { tint ->
                Icon(icon, null, tint = tint, modifier = Modifier.size(20.dp))
            }
        }
    }
}

/** Feeds the fingers on this element to the gestures, the way the trackpad of the remote screen does. */
private fun Modifier.viewerTouch(
    gestures: ViewerGestures,
    /** A touch that lands where a hidden bar was: it brings the bar back and goes no further. */
    barTap: (androidx.compose.ui.geometry.Offset) -> Boolean = { false },
    onTouch: () -> Unit,
): Modifier = pointerInput(gestures) {
    awaitEachGesture {
        val first = awaitFirstDown(requireUnconsumed = false)
        first.consume()
        if (barTap(first.position)) {
            // Up again without a click on the computer.
            do {
                val event = awaitPointerEvent()
                event.changes.forEach { it.consume() }
            } while (event.changes.any { it.pressed })
            return@awaitEachGesture
        }
        try {
            gestures.onFrame(first.uptimeMillis, listOf(Touch(first.id.value, first.position.x, first.position.y)))
            while (true) {
                val wait = gestures.deadline()?.let { (it - SystemClock.uptimeMillis()).coerceAtLeast(1L) }
                val event = if (wait == null) awaitPointerEvent() else withTimeoutOrNull(wait) { awaitPointerEvent() }
                if (event == null) {
                    gestures.onTimer(SystemClock.uptimeMillis())
                    continue
                }
                val down = event.changes.filter { it.pressed }
                gestures.onFrame(event.changes.maxOf { it.uptimeMillis }, down.map { Touch(it.id.value, it.position.x, it.position.y) })
                event.changes.forEach { it.consume() }
                if (down.isEmpty()) break
            }
        } finally {
            // A finger that goes away mid-gesture must not leave a button held on the Mac.
            gestures.cancel()
        }
    }
}

/** The surface the decoder draws on. It is as large as the picture is shown, so the phone does the scaling once. */
@Composable
private fun VideoSurface(viewer: ScreenViewer, videoWidth: Int, videoHeight: Int, modifier: Modifier) {
    AndroidView(
        modifier = modifier,
        factory = { context ->
            SurfaceView(context).apply {
                keepScreenOn = true
                holder.addCallback(object : SurfaceHolder.Callback {
                    override fun surfaceCreated(holder: SurfaceHolder) = viewer.setSurface(holder.surface)

                    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit

                    override fun surfaceDestroyed(holder: SurfaceHolder) = viewer.setSurface(null)
                })
            }
        },
        update = { surface ->
            // The buffer is the size of the video, so nothing is scaled before the compositor does it.
            if (videoWidth > 0 && videoHeight > 0) surface.holder.setFixedSize(videoWidth, videoHeight)
        },
    )
}

// ---- Bar --------------------------------------------------------------------------------------

@Composable
internal fun ControlBar(
    name: String,
    online: Boolean,
    state: ViewerState,
    stalled: Boolean,
    control: Boolean,
    dragging: Boolean,
    keyboardOn: Boolean,
    direct: Boolean,
    showMode: Boolean,
    keyboardReady: Boolean,
    onRefused: () -> Unit,
    menuOpen: Boolean,
    modifier: Modifier,
    onBarBounds: (Rect) -> Unit,
    onNameBounds: (Rect) -> Unit,
    onClose: () -> Unit,
    onKeyboard: () -> Unit,
    onMode: () -> Unit,
    onMenu: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier
            .onGloballyPositioned { onBarBounds(it.boundsInRoot()) }
            .clip(PillShape)
            .background(scheme.surfaceContainer.copy(alpha = 0.94f))
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        TandemIconButton(TandemIcons.Close, stringResource(R.string.screen_close), onClose)
        Row(
            Modifier
                .weight(1f, fill = false)
                .onGloballyPositioned { onNameBounds(it.boundsInRoot()) }
                .clip(PillShape)
                .bouncyClickable(onLongClick = onMenu, onClick = onMenu)
                .padding(start = 8.dp, end = 6.dp, top = 4.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            PresenceDot(online && state is ViewerState.Streaming && !stalled)
            Column {
                Text(name, style = MaterialTheme.typography.titleSmall, maxLines = 1)
                Text(
                    barStatus(state, stalled, online, control, dragging),
                    style = MaterialTheme.typography.labelSmall,
                    color = scheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
            // A small arrow says that the name opens something: the menu with fitting, sound and quality.
            val arrow by androidx.compose.animation.core.animateFloatAsState(if (menuOpen) 180f else 0f, TandemMotion.springy(), label = "menuArrow")
            Icon(
                TandemIcons.ChevronDown, stringResource(R.string.screen_menu), tint = scheme.onSurfaceVariant,
                modifier = Modifier.size(20.dp).graphicsLayer { rotationZ = arrow },
            )
        }
        // The two buttons are one group, like the buttons of the trackpad page: they touch each other with small corners
        // and round out one by one while a finger is on them.
        Row(horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            val modePress = rememberPressState()
            val keyboardPress = rememberPressState()
            // A phone is touched where the finger is, always: a switch for it would do nothing, so it is not there.
            if (showMode) GroupButton(
                press = modePress, height = 40.dp, joins = Joins.row(0, 2), colors = GroupTone.neutral(),
                // Round while it is on, like the buttons of the trackpad page: touching directly is the mode that is turned on.
                round = direct,
                modifier = Modifier.width(48.dp),
                description = stringResource(if (direct) R.string.screen_trackpad_mode else R.string.screen_touch_mode),
                onUp = { inside -> if (inside) onMode() },
            ) { tint ->
                Icon(if (direct) TandemIcons.Touch else TandemIcons.Mouse, null, tint = tint, modifier = Modifier.size(20.dp))
            }
            GroupButton(
                press = keyboardPress, height = 40.dp, joins = if (showMode) Joins.row(1, 2) else Joins.row(0, 1),
                colors = if (!keyboardReady) GroupTone.unavailable() else if (keyboardOn) GroupTone.selected() else GroupTone.neutral(),
                round = keyboardOn,
                modifier = Modifier.width(48.dp),
                description = stringResource(R.string.screen_keyboard),
                onUp = { inside -> if (inside) { if (keyboardReady) onKeyboard() else onRefused() } },
            ) { tint ->
                Icon(TandemIcons.Keyboard, null, tint = tint, modifier = Modifier.size(20.dp))
            }
        }
    }
}

@Composable
private fun barStatus(state: ViewerState, stalled: Boolean, online: Boolean, control: Boolean, dragging: Boolean): String = when {
    state is ViewerState.Streaming && !online -> stringResource(R.string.screen_reconnecting)
    state is ViewerState.Streaming && stalled -> stringResource(R.string.screen_no_picture)
    state is ViewerState.Streaming && dragging -> stringResource(R.string.remote_dragging)
    state is ViewerState.Streaming && control -> stringResource(R.string.remote_ready)
    state is ViewerState.Streaming -> stringResource(R.string.screen_view_only)
    state is ViewerState.Reconnecting -> stringResource(R.string.screen_reconnecting)
    state is ViewerState.Connecting || state is ViewerState.WaitingForApproval -> stringResource(R.string.pair_connecting)
    else -> stringResource(R.string.status_offline)
}

// ---- Overlays ---------------------------------------------------------------------------------

@Composable
private fun Overlay(
    state: ViewerState,
    picture: Boolean,
    stalled: Boolean,
    online: Boolean,
    name: String,
    onRetry: () -> Unit,
    onClose: () -> Unit,
    platform: uniffi.tandem_core.TandemPlatform? = null,
    onUnlock: (() -> Unit)? = null,
) {
    val extras = LocalTandemExtraColors.current
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        // Waiting for something: the pill from the icon, with a line that says for what.
        val loading = when (state) {
            ViewerState.Connecting -> stringResource(R.string.screen_connecting, name)
            ViewerState.WaitingForApproval -> stringResource(R.string.screen_waiting_approval, name)
            is ViewerState.Reconnecting -> if (!picture) stringResource(R.string.screen_reconnecting) else null
            ViewerState.Streaming -> if (!picture) stringResource(R.string.screen_first_picture) else null
            else -> null
        }
        AnimatedVisibility(
            visible = loading != null,
            enter = fadeIn(TandemMotion.fadeSpec()),
            exit = fadeOut(TandemMotion.fadeSpec()),
        ) {
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.padding(32.dp)) {
                PillLoader(label = loading ?: "")
                if (state == ViewerState.WaitingForApproval) {
                    Text(
                        stringResource(R.string.screen_waiting_approval_sub, name),
                        style = MaterialTheme.typography.bodyMedium,
                        color = Color.White.copy(alpha = 0.7f),
                        textAlign = TextAlign.Center,
                    )
                }
                if (state is ViewerState.Reconnecting) {
                    Text(
                        stringResource(R.string.screen_reconnecting_try, state.attempt),
                        style = MaterialTheme.typography.bodyMedium,
                        color = Color.White.copy(alpha = 0.7f),
                    )
                }
            }
        }

        // A picture that is there but stands still, or a link that is gone: a chip on top of the last picture.
        val notice = when {
            state is ViewerState.Reconnecting && picture -> stringResource(R.string.screen_reconnecting)
            state is ViewerState.Streaming && picture && !online -> stringResource(R.string.screen_reconnecting)
            state is ViewerState.Streaming && picture && stalled -> stringResource(R.string.screen_no_picture)
            else -> null
        }
        AnimatedVisibility(
            visible = notice != null,
            modifier = Modifier.align(Alignment.BottomCenter).windowInsetsPadding(WindowInsets.navigationBars).padding(24.dp),
            enter = fadeIn(TandemMotion.fadeSpec()) + scaleIn(TandemMotion.springy(), initialScale = 0.85f),
            exit = fadeOut(TandemMotion.fadeSpec()) + scaleOut(TandemMotion.fadeSpec(), targetScale = 0.9f),
        ) {
            Row(
                Modifier.clip(PillShape).background(extras.urgentContainer).padding(horizontal = 16.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Icon(TandemIcons.Sync, null, tint = extras.onUrgentContainer, modifier = Modifier.size(18.dp))
                Text(notice ?: "", style = MaterialTheme.typography.labelLarge, color = extras.onUrgentContainer)
            }
        }

        // Stopped on purpose at the Mac: the person there meant it, so the window goes, without a question to answer here.
        val stoppedThere = state is ViewerState.Ended && state.outcome == Outcome.StoppedByMac
        LaunchedEffect(stoppedThere) { if (stoppedThere) onClose() }

        // Over for good: why, and what to do about it.
        val finished = when (state) {
            is ViewerState.Ended -> when (state.outcome) {
                Outcome.StoppedByMac -> null
                // Not possible now: closing is what comes next, so that is the coloured button.
                Outcome.Denied -> Message(
                    TandemIcons.Shield, R.string.screen_denied_title,
                    if (platform == uniffi.tandem_core.TandemPlatform.ANDROID) R.string.screen_denied_body_phone else R.string.screen_denied_body,
                )
                Outcome.Busy -> Message(TandemIcons.Person, R.string.screen_busy_title, R.string.screen_busy_body, closeFirst = true)
                // What is missing, and what unlocks it, in the words of the system that computer runs.
                Outcome.Unavailable -> Message(
                    TandemIcons.Error, R.string.screen_unavailable_title,
                    when (platform) {
                        uniffi.tandem_core.TandemPlatform.MAC_OS -> R.string.screen_unavailable_body_mac
                        uniffi.tandem_core.TandemPlatform.LINUX -> R.string.screen_unavailable_body_linux
                        else -> R.string.screen_unavailable_body
                    },
                    closeFirst = true,
                )
                Outcome.Locked -> Message(
                    TandemIcons.Lock, R.string.screen_locked_title,
                    when {
                        onUnlock != null -> R.string.screen_locked_body_unlock
                        platform == uniffi.tandem_core.TandemPlatform.LINUX -> R.string.screen_locked_body_linux
                        platform == uniffi.tandem_core.TandemPlatform.WINDOWS -> R.string.screen_locked_body_windows
                        else -> R.string.screen_locked_body
                    },
                    closeFirst = true, unlock = onUnlock != null,
                )
                Outcome.NoAnswer -> Message(TandemIcons.Sleep, R.string.screen_noanswer_title, R.string.screen_noanswer_body)
                Outcome.Retry -> null
            }
            ViewerState.Lost -> Message(TandemIcons.CloudOff, R.string.screen_lost_title, R.string.screen_lost_body, named = false)
            is ViewerState.DecoderFailed -> Message(TandemIcons.Error, R.string.screen_decoder_title, R.string.screen_decoder_body, named = false)
            else -> null
        }
        AnimatedVisibility(
            visible = finished != null,
            enter = fadeIn(TandemMotion.fadeSpec()) + scaleIn(TandemMotion.springy(), initialScale = 0.9f),
            exit = fadeOut(TandemMotion.fadeSpec()),
        ) {
            // Kept while it fades out, when the state has already moved on.
            val shown = remember { mutableStateOf<Message?>(null) }
            if (finished != null) shown.value = finished
            shown.value?.let { message ->
                EndedCard(message, name, onRetry, onClose, onUnlock)
            }
        }
    }
}

private class Message(
    val icon: @Composable () -> Painter, val title: Int, val body: Int, val named: Boolean = true, val closeFirst: Boolean = false,
    val unlock: Boolean = false,
) {
    constructor(icon: Painter, title: Int, body: Int, named: Boolean = true, closeFirst: Boolean = false, unlock: Boolean = false) :
        this({ icon }, title, body, named, closeFirst, unlock)
}

@Composable
private fun EndedCard(message: Message, name: String, onRetry: () -> Unit, onClose: () -> Unit, onUnlock: (() -> Unit)? = null) {
    val scheme = MaterialTheme.colorScheme
    Column(
        Modifier
            .padding(24.dp)
            .clip(androidx.compose.foundation.shape.RoundedCornerShape(28.dp))
            .background(scheme.surfaceContainer)
            .padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        // The icon sits in a circle and is under half its size.
        Box(Modifier.size(72.dp).clip(CircleShape).background(scheme.secondaryContainer), contentAlignment = Alignment.Center) {
            Icon(message.icon(), null, tint = scheme.onSecondaryContainer, modifier = Modifier.size(30.dp))
        }
        Text(
            if (message.named) stringResource(message.title, name) else stringResource(message.title),
            style = MaterialTheme.typography.titleLarge,
            textAlign = TextAlign.Center,
        )
        Text(
            if (message.named) stringResource(message.body, name) else stringResource(message.body),
            style = MaterialTheme.typography.bodyMedium,
            color = scheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (message.unlock && onUnlock != null) {
                // Unlocking is what you came to do here; closing is the other choice.
                SecondaryPillButton(stringResource(R.string.screen_close), onClose)
                PrimaryPillButton(stringResource(R.string.unlock_row_title), onUnlock, icon = TandemIcons.Key)
            } else if (message.closeFirst) {
                SecondaryPillButton(stringResource(R.string.screen_try_again), onRetry)
                PrimaryPillButton(stringResource(R.string.screen_close), onClose)
            } else {
                SecondaryPillButton(stringResource(R.string.screen_close), onClose)
                PrimaryPillButton(stringResource(R.string.screen_try_again), onRetry, icon = TandemIcons.Refresh)
            }
        }
    }
}

// ---- Stats ------------------------------------------------------------------------------------

@Composable
private fun StatsLines(stats: ViewStats, info: StreamInfo?) {
    val scheme = MaterialTheme.colorScheme
    val delay = stats.decoder.delayMs + (stats.rttMs ?: 0) / 2
    val core = stats.core
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp),
        verticalArrangement = Arrangement.spacedBy(2.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            "${stringResource(R.string.screen_stats_fps, stats.decoder.fps)}  ·  ${stringResource(R.string.screen_stats_bitrate, stats.receivedBps / 1_000_000f)}  ·  ${stringResource(R.string.screen_stats_delay, delay)}",
            style = MaterialTheme.typography.labelLarge,
            textAlign = androidx.compose.ui.text.style.TextAlign.Center,
        )
        val detail = buildList {
            info?.let { add(stringResource(R.string.screen_stats_size, it.width, it.height)) }
            core?.let {
                add(stringResource(R.string.screen_stats_target, it.targetBitrate.toLong() / 1_000_000f))
                add(stringResource(R.string.screen_stats_lost, it.lost.toLong(), stats.decoder.framesDropped))
            }
            if (stats.decoder.codecName.isNotEmpty()) add(stats.decoder.codecName)
        }
        detail.forEach {
            Text(it, style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
        }
    }
}

/** The menu unfolds out of the bar, from under the name, and folds back into it. */
internal fun menuEnter() = fadeIn(TandemMotion.fadeSpec()) + expandVertically(TandemMotion.spatial(), expandFrom = Alignment.Top) +
    // Without a spring past its size: the words in it would visibly zoom.
    scaleIn(TandemMotion.spatial(), initialScale = 0.92f, transformOrigin = TransformOrigin(0.5f, 0f))

internal fun menuExit() = fadeOut(TandemMotion.fadeSpec()) + shrinkVertically(TandemMotion.spatial(), shrinkTowards = Alignment.Top) +
    scaleOut(TandemMotion.fadeSpec(), targetScale = 0.9f, transformOrigin = TransformOrigin(0.5f, 0f))

private val MenuWidth = 328.dp
private val MenuRow = 48.dp

/**
 * What the arrow by the name opens: the picture fitted to the screen again, where its sound plays, and how the connection does.
 * The numbers stay folded away behind Quality until they are wanted.
 */
@Composable
internal fun ViewerMenu(
    zoomed: Boolean,
    there: Int,
    thereIcon: Painter,
    soundHere: Boolean,
    statsOpen: Boolean,
    stats: ViewStats,
    info: StreamInfo?,
    onFit: () -> Unit,
    onSound: (here: Boolean) -> Unit,
    onStats: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    Column(
        Modifier
            .width(MenuWidth)
            .clip(androidx.compose.foundation.shape.RoundedCornerShape(28.dp))
            .background(scheme.surfaceContainer.copy(alpha = 0.96f))
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        // Grey while all of the screen is in view: a press says so.
        GroupButton(
            press = rememberPressState(), height = MenuRow, joins = Joins.None,
            colors = if (zoomed) GroupTone.neutral() else GroupTone.unavailable(),
            modifier = Modifier.fillMaxWidth(),
            description = stringResource(R.string.screen_fit),
            onUp = { inside -> if (inside) onFit() },
        ) { tint -> MenuLabel(TandemIcons.FitScreen, stringResource(R.string.screen_fit), tint, wide = true) }

        Text(
            stringResource(R.string.screen_menu_sound),
            style = MaterialTheme.typography.labelMedium,
            color = scheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 16.dp, top = 4.dp),
        )
        // Where it plays, as one group: the one in use is round and solid, like a switch that is on.
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(nl.markmaaktmedia.tandem.ui.remote.JoinGap)) {
            val places = listOf(Triple(false, thereIcon, stringResource(there)), Triple(true, TandemIcons.Phone, stringResource(R.string.screen_sound_on_this_phone)))
            places.forEachIndexed { index, (here, icon, label) ->
                val on = soundHere == here
                GroupButton(
                    press = rememberPressState(), height = MenuRow, joins = Joins.row(index, places.size),
                    colors = if (on) GroupTone.selected() else GroupTone.neutral(),
                    round = on,
                    modifier = Modifier.weight(1f),
                    description = label,
                    onUp = { inside -> if (inside && !on) onSound(here) },
                ) { tint -> MenuLabel(icon, label, tint) }
            }
        }

        GroupButton(
            press = rememberPressState(), height = MenuRow, joins = Joins.None,
            colors = GroupTone.neutral(),
            modifier = Modifier.fillMaxWidth(),
            description = stringResource(R.string.screen_stats_toggle),
            onUp = { inside -> if (inside) onStats() },
        ) { tint ->
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(TandemIcons.Cellular, null, tint = tint, modifier = Modifier.size(20.dp))
                Spacer(Modifier.width(10.dp))
                Text(stringResource(R.string.screen_menu_quality), style = MaterialTheme.typography.labelLarge, color = tint, maxLines = 1, modifier = Modifier.weight(1f))
                val arrow by androidx.compose.animation.core.animateFloatAsState(if (statsOpen) 180f else 0f, TandemMotion.springy(), label = "statsArrow")
                Icon(TandemIcons.ChevronDown, null, tint = tint, modifier = Modifier.size(20.dp).graphicsLayer { rotationZ = arrow })
            }
        }
        AnimatedVisibility(
            visible = statsOpen,
            enter = fadeIn(TandemMotion.fadeSpec()) + expandVertically(TandemMotion.spatial(), expandFrom = Alignment.Top),
            exit = fadeOut(TandemMotion.fadeSpec()) + shrinkVertically(TandemMotion.spatial(), shrinkTowards = Alignment.Top),
        ) {
            StatsLines(stats, info)
        }
    }
}

@Composable
private fun MenuLabel(icon: Painter, label: String, tint: Color, wide: Boolean = false) {
    // A row as wide as the menu starts at the left, as Quality does; half a row has its label in the middle.
    Row(
        (if (wide) Modifier.fillMaxWidth() else Modifier).padding(horizontal = if (wide) 16.dp else 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, null, tint = tint, modifier = Modifier.size(20.dp))
        Spacer(Modifier.width(if (wide) 10.dp else 8.dp))
        Text(label, style = MaterialTheme.typography.labelLarge, color = tint, maxLines = 1, overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis)
    }
}
