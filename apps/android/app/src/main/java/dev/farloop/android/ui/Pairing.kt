package dev.farloop.android.ui

import android.Manifest
import android.content.pm.PackageManager
import android.os.SystemClock
import android.util.Size as PixelSize
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.Observer
import androidx.lifecycle.compose.LocalLifecycleOwner
import dev.farloop.android.CodeRefusal
import dev.farloop.android.PairedComputer
import dev.farloop.android.Pairing
import dev.farloop.android.QrAnalyzer
import dev.farloop.android.R
import java.util.concurrent.Executors
import kotlinx.coroutines.delay

/** What to say about a code the engine did not take. */
@Composable
private fun refusalText(refusal: CodeRefusal): String =
    // Something else than a pairing code was read: said in the app's own words. Any other
    // reason is the engine's to give.
    if (refusal.reason.contains("not a Farloop pairing code")) stringResource(R.string.not_a_pairing_code) else sentence(refusal.reason)

// MARK: Scanner

/**
 * Reads the pairing code with the camera. The preview and the decoding are the app's own
 * (CameraX and ZXing): no Play services, no network.
 */
@Composable
internal fun ScannerScreen(refusal: CodeRefusal?, nav: Nav, actions: Actions) {
    val context = LocalContext.current
    fun allowed() = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
    var granted by remember { mutableStateOf(allowed()) }
    var answered by remember { mutableStateOf(granted) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { given ->
        granted = given
        answered = true
    }
    // Asked for when the scanner opens, not before.
    LaunchedEffect(Unit) { if (!granted) ask.launch(Manifest.permission.CAMERA) }
    // Back from Settings, where the permission may have been given.
    LifecycleResumeEffect(Unit) {
        if (allowed()) granted = true
        onPauseOrDispose {}
    }

    // The permission is there and the camera still does not come up: another app holds
    // it, or the device says it has one and has none.
    var failed by remember { mutableStateOf(false) }

    val stage = when {
        failed -> ScannerStage.Failed
        granted -> ScannerStage.Viewfinder
        answered -> ScannerStage.Refused
        else -> ScannerStage.Asking
    }
    BackGesture(onBack = nav.back) {
        // One stage replaces another with `move`, as screens do: the camera does not cut
        // to the screen that says it cannot be used.
        Stages(stage, key = { it }) { shown ->
            when (shown) {
                ScannerStage.Failed -> NoCamera(
                    title = stringResource(R.string.camera_failed_title),
                    text = stringResource(R.string.camera_failed_text),
                    onClose = nav.back,
                ) {
                    PrimaryButton(stringResource(R.string.paste_instead), nav.paste)
                }
                ScannerStage.Viewfinder -> Viewfinder(refusal, nav, actions, onFailure = { failed = true })
                ScannerStage.Refused -> NoCamera(
                    title = stringResource(R.string.camera_refused_title),
                    text = stringResource(R.string.camera_refused_text),
                    onClose = nav.back,
                ) {
                    PrimaryButton(stringResource(R.string.open_settings), actions.openSettings)
                    Spacer(Modifier.height(6.dp))
                    PlainButton(stringResource(R.string.paste_instead), nav.paste, Modifier.fillMaxWidth())
                }
                // The system is asking.
                ScannerStage.Asking -> Box(
                    Modifier
                        .fillMaxSize()
                        .background(Color.Black)
                )
            }
        }
    }
}

/** What the scanner shows: the system's question, the camera, or why there is no camera. */
private enum class ScannerStage { Asking, Viewfinder, Refused, Failed }

@Composable
private fun Viewfinder(refusal: CodeRefusal?, nav: Nav, actions: Actions, onFailure: () -> Unit) {
    var torch by remember { mutableStateOf(false) }
    var hasTorch by remember { mutableStateOf(false) }
    // Where the reticle is, in the coordinates of the dimming layer that cuts its window.
    var scrim by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var window by remember { mutableStateOf<Rect?>(null) }

    // The same code is in view for many frames: it is handed over once, and again only
    // after a while. A code that was refused is so said again, as long as it is in view.
    var lastText by remember { mutableStateOf<String?>(null) }
    var lastAt by remember { mutableLongStateOf(0L) }
    val onText: (String) -> Unit = { text ->
        val now = SystemClock.elapsedRealtime()
        if (text != lastText || now - lastAt > RESCAN_MS) {
            lastText = text
            lastAt = now
            actions.pair(text)
        }
    }
    // What was said about a code goes away a moment after the code left the picture.
    LaunchedEffect(refusal?.serial) {
        if (refusal != null) {
            delay(RESCAN_MS + 1500)
            actions.dismissRefusal()
        }
    }

    LightBarsOverCamera()
    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black)
    ) {
        CameraPreview(torch = torch, onTorchKnown = { hasTorch = it }, onText = onText, onFailure = onFailure)
        // Everything outside the reticle is dimmed; the reticle itself is a clear window
        // with white corners.
        Canvas(
            Modifier
                .fillMaxSize()
                .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
                .onGloballyPositioned { scrim = it }
        ) {
            drawRect(Color.Black.copy(alpha = 0.58f))
            val clear = window ?: return@Canvas
            val radius = 32.dp.toPx()
            drawRoundRect(Color.Black, clear.topLeft, clear.size, CornerRadius(radius), blendMode = BlendMode.Clear)
            drawPath(corners(clear, radius, arm = 24.dp.toPx()), Color.White, style = Stroke(3.dp.toPx(), cap = StrokeCap.Round))
        }

        // White text has to stay readable over whatever the camera shows.
        val shade = Shadow(Color.Black.copy(alpha = 0.6f), blurRadius = 12f)
        BoxWithConstraints(
            Modifier
                .fillMaxSize()
                // What is said over the camera rises as the scanner comes in; the camera only fades.
                .rises()
                .windowInsetsPadding(WindowInsets.safeDrawing)
        ) {
            // In the upper middle, and smaller on a short or narrow screen.
            val side = minOf(280.dp, maxWidth - 112.dp, maxHeight * 0.42f)
            val above = maxHeight * 0.05f
            Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(start = ScreenMargin, end = ScreenMargin, top = 22.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    OverCameraButton(stringResource(R.string.close), onClick = nav.back) { Glyph(Glyph.Close, Color.White) }
                    Spacer(Modifier.weight(1f))
                    OverCameraButton(
                        stringResource(if (torch) R.string.flashlight_off else R.string.flashlight_on),
                        onClick = { torch = !torch },
                        enabled = hasTorch,
                        lit = torch,
                    ) { tint ->
                        Swap(torch, alignment = Alignment.Center) { on ->
                            Icon(painterResource(if (on) R.drawable.ic_flashlight_on else R.drawable.ic_flashlight_off), contentDescription = null, tint = tint)
                        }
                    }
                }
                Spacer(Modifier.height(above))
                Text(
                    stringResource(R.string.scan_title),
                    style = display(26f).copy(shadow = shade),
                    color = Color.White,
                    textAlign = TextAlign.Center,
                    modifier = Modifier
                        .padding(horizontal = ScreenMargin)
                        .semantics { heading() },
                )
                Spacer(Modifier.height(24.dp))
                // The reticle, in the upper middle. The canvas above cuts its window here.
                Box(
                    Modifier
                        .size(side)
                        .onGloballyPositioned { reticle -> window = scrim?.takeIf { it.isAttached }?.localBoundingBoxOf(reticle) }
                )
                Spacer(Modifier.height(24.dp))
                RichText(
                    pieces(stringResource(R.string.scan_hint)),
                    style = Type.body.copy(shadow = shade),
                    color = Color.White,
                    codeColor = Color.White,
                    chip = Color.White.copy(alpha = 0.2f),
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(horizontal = 40.dp),
                )
                Spacer(Modifier.height(16.dp))
                // Said, and scanning goes on. Nothing above moves when this comes and goes,
                // and it keeps its words while it leaves.
                Reveal(refusal?.let { refusalText(it) }) { words ->
                    Text(
                        words,
                        style = Type.note,
                        color = Paper.ink,
                        textAlign = TextAlign.Center,
                        modifier = Modifier
                            .padding(horizontal = 32.dp)
                            .background(Paper.fill, RoundedCornerShape(20.dp))
                            .padding(horizontal = 16.dp, vertical = 12.dp)
                            .semantics { liveRegion = LiveRegionMode.Polite },
                    )
                }
                Spacer(Modifier.weight(1f))
                TextButton(
                    onClick = nav.paste,
                    shape = CircleShape,
                    colors = ButtonDefaults.textButtonColors(contentColor = Color.White),
                    modifier = Modifier.heightIn(min = 50.dp),
                ) {
                    Text(stringResource(R.string.paste_instead), style = Type.button.copy(shadow = shade))
                }
                Spacer(Modifier.height(8.dp))
            }
        }
    }
}

/** What is said over the camera about a code that was not taken: paper and ink, whatever the theme. */
private object Paper {
    val fill = Color(0xFFF6F1E7)
    val ink = Color(0xFF14161A)
}

/** The four corners of the reticle: quarter circles with a short straight arm either side. */
private fun corners(window: Rect, radius: Float, arm: Float): Path = Path().apply {
    val (left, top, right, bottom) = listOf(window.left, window.top, window.right, window.bottom)
    val reach = radius + arm
    moveTo(left, top + reach)
    lineTo(left, top + radius)
    arcTo(Rect(left, top, left + 2 * radius, top + 2 * radius), 180f, 90f, false)
    lineTo(left + reach, top)
    moveTo(right - reach, top)
    lineTo(right - radius, top)
    arcTo(Rect(right - 2 * radius, top, right, top + 2 * radius), 270f, 90f, false)
    lineTo(right, top + reach)
    moveTo(right, bottom - reach)
    lineTo(right, bottom - radius)
    arcTo(Rect(right - 2 * radius, bottom - 2 * radius, right, bottom), 0f, 90f, false)
    lineTo(right - reach, bottom)
    moveTo(left + reach, bottom)
    lineTo(left + radius, bottom)
    arcTo(Rect(left, bottom - 2 * radius, left + 2 * radius, bottom), 90f, 90f, false)
    lineTo(left, bottom - reach)
}

/** A round translucent button that stays readable over whatever the camera shows: drawn 44 wide, touched over 48. */
@Composable
private fun OverCameraButton(label: String, onClick: () -> Unit, enabled: Boolean = true, lit: Boolean = false, sign: @Composable (tint: Color) -> Unit) {
    Box(
        Modifier
            .outset(2.dp)
            .size(48.dp)
            .clip(CircleShape)
            .clickable(enabled = enabled, onClickLabel = label, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        // Lit, or usable or not: a change of colour in place, `swap`.
        val fill by animateColorAsState(if (lit) Color.White else Color.Black.copy(alpha = if (enabled) 0.45f else 0.3f), Motion.swap(), label = "fill")
        val tint by animateColorAsState(if (lit) Color.Black else Color.White.copy(alpha = if (enabled) 1f else 0.4f), Motion.swap(), label = "tint")
        Box(
            Modifier
                .size(44.dp)
                .background(fill, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            sign(tint)
        }
    }
}

/** White status and navigation bar icons while the camera fills the screen, whatever the theme. */
@Composable
private fun LightBarsOverCamera() {
    val window = LocalActivity.current?.window ?: return
    DisposableEffect(window) {
        val bars = WindowCompat.getInsetsController(window, window.decorView)
        val status = bars.isAppearanceLightStatusBars
        val navigation = bars.isAppearanceLightNavigationBars
        bars.isAppearanceLightStatusBars = false
        bars.isAppearanceLightNavigationBars = false
        onDispose {
            bars.isAppearanceLightStatusBars = status
            bars.isAppearanceLightNavigationBars = navigation
        }
    }
}

/**
 * The camera's picture, full screen, with every frame also going to [QrAnalyzer]. The
 * camera is held only while this is on screen and the app is in front.
 */
@Composable
private fun CameraPreview(torch: Boolean, onTorchKnown: (Boolean) -> Unit, onText: (String) -> Unit, onFailure: () -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val view = remember {
        PreviewView(context).apply {
            // A texture, so the screen's fade and the back gesture's scaling apply to it.
            implementationMode = PreviewView.ImplementationMode.COMPATIBLE
            scaleType = PreviewView.ScaleType.FILL_CENTER
        }
    }
    var camera by remember { mutableStateOf<Camera?>(null) }
    val read by rememberUpdatedState(onText)
    val torchKnown by rememberUpdatedState(onTorchKnown)
    val failure by rememberUpdatedState(onFailure)

    DisposableEffect(owner) {
        val frames = Executors.newSingleThreadExecutor()
        val main = ContextCompat.getMainExecutor(context)
        val pending = ProcessCameraProvider.getInstance(context)
        var cameras: ProcessCameraProvider? = null
        var gone = false
        pending.addListener({
            if (gone) return@addListener
            try {
                val provider = pending.get()
                val preview = Preview.Builder().build().also { it.surfaceProvider = view.surfaceProvider }
                val analysis = ImageAnalysis.Builder()
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    // Enough for a pairing code that does not fill the picture.
                    .setResolutionSelector(
                        ResolutionSelector.Builder()
                            .setResolutionStrategy(ResolutionStrategy(PixelSize(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
                            .build()
                    )
                    .build()
                analysis.setAnalyzer(frames, QrAnalyzer { text -> main.execute { if (!gone) read(text) } })
                val lens = if (provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) CameraSelector.DEFAULT_BACK_CAMERA else CameraSelector.DEFAULT_FRONT_CAMERA
                provider.unbindAll()
                val bound = provider.bindToLifecycle(owner, lens, preview, analysis)
                cameras = provider
                camera = bound
                torchKnown(bound.cameraInfo.hasFlashUnit())
            } catch (_: Exception) {
                failure()
            }
        }, main)
        onDispose {
            gone = true
            cameras?.unbindAll()
            frames.shutdown()
        }
    }
    LaunchedEffect(camera, torch) {
        camera?.takeIf { it.cameraInfo.hasFlashUnit() }?.cameraControl?.enableTorch(torch)
    }
    // The picture comes up out of the black when the camera has one, not with a cut: `reveal`.
    var streaming by remember { mutableStateOf(false) }
    DisposableEffect(view, owner) {
        val watch = Observer<PreviewView.StreamState> { streaming = it == PreviewView.StreamState.STREAMING }
        view.previewStreamState.observe(owner, watch)
        onDispose { view.previewStreamState.removeObserver(watch) }
    }
    val picture by animateFloatAsState(if (streaming) 1f else 0f, Motion.reveal(), label = "picture")
    AndroidView(
        factory = { view },
        modifier = Modifier
            .fillMaxSize()
            .graphicsLayer { alpha = picture },
    )
}

/**
 * The scanner without a camera to show: the permission was refused, or the camera did not
 * start. Says why, and offers the ways on.
 */
@Composable
private fun NoCamera(title: String, text: String, onClose: () -> Unit, waysOn: @Composable ColumnScope.() -> Unit) {
    ScreenFrame(bottom = waysOn) {
        RoundButton(Glyph.Close, stringResource(R.string.close), onClose)
        Spacer(Modifier.height(26.dp))
        Statement(title, size = 34f, width = 112, modifier = Modifier.semantics { heading() })
        Spacer(Modifier.height(14.dp))
        Text(text, style = Type.bodyLarge, color = palette.ink2)
    }
}

// MARK: Pasting a code

/**
 * The pairing code as text, for when it cannot be scanned, and on a device with no camera
 * the only way to pair.
 */
@Composable
internal fun PasteScreen(refusal: CodeRefusal?, nav: Nav, actions: Actions) {
    // Plain `remember`, never saved with the activity: the code holds a one-time secret.
    var code by remember { mutableStateOf("") }
    BackGesture(onBack = nav.back) {
        ScreenFrame(bottom = { PrimaryButton(stringResource(R.string.pair), onClick = { actions.pair(code) }, enabled = code.isNotBlank()) }) {
            RoundButton(Glyph.Back, stringResource(R.string.back), nav.back)
            Spacer(Modifier.height(26.dp))
            Statement(stringResource(R.string.paste_title), size = 34f, width = 112, modifier = Modifier.semantics { heading() })
            Spacer(Modifier.height(14.dp))
            RichText(pieces(stringResource(R.string.scan_hint)), style = Type.body, color = palette.ink2)
            Spacer(Modifier.height(8.dp))
            RichText(pieces(stringResource(R.string.paste_text)), style = Type.body, color = palette.ink2)
            Spacer(Modifier.height(20.dp))
            // The field: monospaced, in a card.
            val field = stringResource(R.string.paste_field)
            BasicTextField(
                value = code,
                onValueChange = {
                    code = it
                    if (refusal != null) actions.dismissRefusal()
                },
                textStyle = Type.code.copy(lineHeight = 20.sp, color = palette.ink),
                cursorBrush = SolidColor(palette.ink),
                minLines = 3,
                maxLines = 5,
                // A password field in all but looks: the keyboard does not learn the code.
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
                modifier = Modifier
                    .fillMaxWidth()
                    .semantics { contentDescription = field },
                decorationBox = { inner ->
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .background(palette.surface, RoundedCornerShape(20.dp))
                            .padding(horizontal = 18.dp, vertical = 16.dp)
                    ) {
                        if (code.isEmpty()) Text(field, style = Type.code.copy(lineHeight = 20.sp), color = palette.ink3)
                        inner()
                    }
                },
            )
            // What is said about the code opens its room: the button under it slides, it does not jump.
            Reveal(refusal?.let { refusalText(it) }) { words ->
                Column {
                    Spacer(Modifier.height(8.dp))
                    Text(
                        words,
                        style = Type.rowDetail,
                        color = palette.red,
                        modifier = Modifier
                            .padding(horizontal = 4.dp)
                            .semantics { liveRegion = LiveRegionMode.Polite },
                    )
                }
            }
            Spacer(Modifier.height(12.dp))
            SmallPill(
                stringResource(R.string.paste_from_clipboard),
                onClick = {
                    actions.clipboardText()?.let { code = it.trim() }
                    actions.dismissRefusal()
                },
            )
        }
    }
}

// MARK: Pairing in progress, and how it ends

@Composable
internal fun PairingScreen(pairing: Pairing, computers: List<PairedComputer>, first: Boolean, nav: Nav, actions: Actions) {
    // How a pairing ended is an event: shown for the first time, the loop moves there from
    // the dots it was while the computer was answering.
    val from = TrackState.Pairing.takeIf { first }
    when (pairing) {
        is Pairing.Waiting -> {
            BackHandler(onBack = actions.cancelPairing)
            ScreenFrame(top = 150.dp, bottom = { PlainButton(stringResource(R.string.cancel), actions.cancelPairing, Modifier.fillMaxWidth()) }) {
                // The loop to this computer, not joined yet.
                LoopTrack(
                    TrackState.Pairing,
                    spoken = stringResource(R.string.track_pairing, pairing.computer),
                    left = TrackEnd(pairing.computer, stringResource(R.string.answering)),
                    right = TrackEnd(stringResource(R.string.this_phone)),
                    // This phone waits for the computer: the dots travel.
                    searching = true,
                )
                Spacer(Modifier.height(22.dp))
                Statement(
                    // The name stays in one piece where it has a hyphen.
                    stringResource(R.string.pairing_with, pairing.computer.replace('-', '\u2011')),
                    size = 40f,
                    width = 112,
                    modifier = Modifier.semantics {
                        heading()
                        liveRegion = LiveRegionMode.Polite
                    },
                )
                Spacer(Modifier.height(14.dp))
                Text(stringResource(R.string.pairing_keep), style = Type.bodyLarge, color = palette.ink2)
                Reveal(pairing.slow) {
                    Column(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
                        Spacer(Modifier.height(12.dp))
                        Text(stringResource(R.string.pairing_slow), style = Type.bodyLarge, color = palette.ink2)
                    }
                }
            }
        }

        is Pairing.Failed -> {
            BackHandler(onBack = actions.dismissPairing)
            ScreenFrame(
                top = 170.dp,
                bottom = {
                    PrimaryButton(
                        stringResource(R.string.scan_again),
                        onClick = {
                            actions.dismissPairing()
                            nav.scan()
                        },
                    )
                    Spacer(Modifier.height(6.dp))
                    PlainButton(stringResource(R.string.close), actions.dismissPairing, Modifier.fillMaxWidth())
                },
            ) {
                LoopTrack(TrackState.Ended, spoken = stringResource(R.string.track_ended), from = from)
                Spacer(Modifier.height(26.dp))
                Statement(
                    stringResource(R.string.not_paired),
                    size = 46f,
                    modifier = Modifier.semantics {
                        heading()
                        liveRegion = LiveRegionMode.Polite
                    },
                )
                Spacer(Modifier.height(14.dp))
                Text(sentence(pairing.reason), style = Type.lede, color = palette.ink2)
            }
        }

        is Pairing.Done -> {
            BackHandler(onBack = actions.dismissPairing)
            // How the computer that was just paired is reached. The engine puts it last.
            val computer = computers.lastOrNull { it.name == pairing.computer }
            val way = if (pairing.hosted) stringResource(R.string.through_its_tunnel) else computer?.address.orEmpty()
            ScreenFrame(top = 150.dp, bottom = { PrimaryButton(stringResource(R.string.done), actions.dismissPairing) }) {
                // The loop, whole: the computer and this phone are in reach of each other.
                LoopTrack(
                    TrackState.Idle,
                    spoken = stringResource(R.string.track_idle, pairing.computer),
                    left = TrackEnd(pairing.computer, way),
                    right = TrackEnd(stringResource(R.string.this_phone), stringResource(R.string.in_reach)),
                    // The loop closes for the first time, out and back.
                    from = from,
                )
                Spacer(Modifier.height(22.dp))
                Statement(
                    stringResource(R.string.paired),
                    size = 54f,
                    modifier = Modifier.semantics {
                        heading()
                        liveRegion = LiveRegionMode.Polite
                    },
                )
                Spacer(Modifier.height(14.dp))
                RichText(pieces(stringResource(R.string.paired_text), pairing.computer), style = Type.lede, color = palette.ink2)
                if (pairing.hosted) {
                    // No relay with push credentials is involved, so nothing can wake this phone.
                    Spacer(Modifier.height(12.dp))
                    Text(stringResource(R.string.paired_tunnel), style = Type.body, color = palette.ink2)
                }
            }
        }
    }
}

/** How long the scanner waits before it hands the same code over again. */
private const val RESCAN_MS = 3000L
