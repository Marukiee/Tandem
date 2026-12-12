package nl.markmaaktmedia.tandem.screen

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import nl.markmaaktmedia.tandem.ui.remote.KeyboardPanel
import nl.markmaaktmedia.tandem.ui.theme.TandemTheme
import nl.markmaaktmedia.tandem.ui.theme.TandemIcons

/**
 * Debug builds only. The bar and the menu of the screen viewer, and its keyboard panel, over a made up picture, to see them
 * without a computer that shares its screen. Nothing is sent anywhere.
 *
 *     adb shell am start -n nl.markmaaktmedia.tandem.debug/nl.markmaaktmedia.tandem.screen.ViewerMenuPreview --ez menu true --ez stats true --ez here false --ez zoomed false --ez keyboard false
 */
class ViewerMenuPreview : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val extras = intent.extras
        fun flag(name: String, default: Boolean) = extras?.getBoolean(name, default) ?: default
        setContent {
            TandemTheme {
                var menu by remember { mutableStateOf(flag("menu", true)) }
                var stats by remember { mutableStateOf(flag("stats", false)) }
                var here by remember { mutableStateOf(flag("here", false)) }
                var keyboard by remember { mutableStateOf(flag("keyboard", false)) }
                var mods by remember { mutableIntStateOf(0) }
                // A locked computer: the field hides what is typed. With unlockAfter (ms) it unlocks on its own, to see the field empty.
                var secret by remember { mutableStateOf(flag("secret", false)) }
                val unlockAfter = extras?.getLong("unlockAfter", 0L) ?: 0L
                androidx.compose.runtime.LaunchedEffect(Unit) {
                    if (unlockAfter > 0) {
                        kotlinx.coroutines.delay(unlockAfter)
                        secret = false
                    }
                }
                val zoomed = flag("zoomed", false)
                Box(
                    Modifier.fillMaxSize().background(
                        Brush.linearGradient(listOf(Color(0xFF8C7B6B), Color(0xFFCDBFAE), Color(0xFF6F7C8E))),
                    ),
                ) {
                    Column(
                        Modifier.align(Alignment.TopCenter).windowInsetsPadding(WindowInsets.statusBars).padding(horizontal = 12.dp, vertical = 8.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        ControlBar(
                            name = "MacBook Pro", online = true, state = ViewerState.Streaming, stalled = false, control = true,
                            dragging = false, keyboardOn = keyboard, direct = false, showMode = true, keyboardReady = true, onRefused = {},
                            menuOpen = menu, modifier = Modifier, onBarBounds = {}, onNameBounds = {}, onClose = { finish() },
                            onKeyboard = { keyboard = !keyboard }, onMode = {}, onMenu = { menu = !menu },
                        )
                        androidx.compose.animation.AnimatedVisibility(visible = menu, enter = menuEnter(), exit = menuExit(), modifier = Modifier.padding(top = 8.dp)) {
                            ViewerMenu(
                                zoomed = zoomed, there = nl.markmaaktmedia.tandem.R.string.screen_sound_on_mac, thereIcon = TandemIcons.Laptop,
                                soundHere = here, statsOpen = stats,
                                stats = ViewStats(receivedBps = 18_400_000, rttMs = 12),
                                info = StreamInfo(3024, 1964, 60, 20_000_000, true),
                                onFit = {}, onSound = { here = it }, onStats = { stats = !stats },
                            )
                        }
                    }
                    if (keyboard) Box(
                        Modifier.align(Alignment.BottomCenter).fillMaxWidth()
                            .windowInsetsPadding(WindowInsets.navigationBars).imePadding().padding(12.dp)
                            .clip(androidx.compose.foundation.shape.RoundedCornerShape(28.dp))
                            .background(MaterialTheme.colorScheme.surfaceContainer.copy(alpha = 0.96f)).padding(12.dp),
                    ) {
                        KeyboardPanel(
                            mods = mods,
                            onHoldMod = { bit, down -> mods = if (down) mods or bit else mods and bit.inv() },
                            onText = {}, onKey = {},
                            secret = secret,
                        )
                    }
                }
            }
        }
    }
}
