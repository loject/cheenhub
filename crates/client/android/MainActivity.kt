package dev.dioxus.main

import android.app.Activity
import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Handler
import android.os.IBinder
import android.util.Log
import android.util.Range
import android.view.Surface
import androidx.credentials.CredentialManager
import androidx.credentials.CredentialManagerCallback
import androidx.credentials.CustomCredential
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetCredentialResponse
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialException
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import com.google.android.libraries.identity.googleid.GetSignInWithGoogleOption
import com.google.android.libraries.identity.googleid.GoogleIdTokenCredential
import com.google.android.libraries.identity.googleid.GoogleIdTokenParsingException
import org.json.JSONArray
import org.json.JSONObject
import ru.cheenhub.R
import java.text.ParseException
import java.text.SimpleDateFormat
import java.util.Locale
import java.util.TimeZone
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

typealias BuildConfig = ru.cheenhub.BuildConfig

class MainActivity : WryActivity() {
    private val captures = ConcurrentHashMap<Int, CaptureResources>()
    private var voiceAudioFocus: AudioFocusRequest? = null
    private var voiceAudioFocusRequested = false
    private val voiceAudioFocusChangeListener =
        AudioManager.OnAudioFocusChangeListener(::handleVoiceAudioFocusChange)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        CheenHubPushStore.setAppForeground(this, true)
        acceptNotificationIntent(intent)
    }

    override fun onStart() {
        super.onStart()
        nativeOnCheenHubVisibilityChanged(true)
        CheenHubPushStore.setAppForeground(this, true)
    }

    override fun onResume() {
        super.onResume()
        maybeRequestCheenHubFullScreenIntentAccess()
    }

    override fun onStop() {
        nativeOnCheenHubVisibilityChanged(false)
        CheenHubPushStore.setAppForeground(this, false)
        super.onStop()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        acceptNotificationIntent(intent)
    }

    private fun maybeRequestCheenHubFullScreenIntentAccess() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return

        if (
            checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) !=
            android.content.pm.PackageManager.PERMISSION_GRANTED
        ) {
            return
        }

        val notificationManager = getSystemService(NotificationManager::class.java)
        if (notificationManager.canUseFullScreenIntent()) {
            return
        }

        if (!CheenHubPushStore.markFullScreenIntentSettingsRequested(this)) {
            return
        }

        val settingsIntent = Intent(
            android.provider.Settings.ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT,
            Uri.parse("package:$packageName"),
        )

        runCatching {
            startActivity(settingsIntent)
            Log.i(
                CHEENHUB_PUSH_LOG_TAG,
                "Opened Android full-screen intent access settings",
            )
        }.onFailure { error ->
            Log.w(
                CHEENHUB_PUSH_LOG_TAG,
                "Could not open full-screen intent access settings: ${error.javaClass.simpleName}",
            )
        }
    }

    fun requestCheenHubNotificationPermission(requestCode: Int) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), requestCode)
        } else {
            nativeOnCheenHubPermissionResult(requestCode, true, false)
        }
    }

    fun requestCheenHubPushInstallation(requestId: Int) {
        val installationId = CheenHubPushStore.installationId(this)
        if (!CheenHubFirebase.initialize(this)) {
            nativeOnCheenHubPushInstallationResult(
                requestId,
                installationId,
                null,
                "firebase_not_configured",
            )
            return
        }
        FirebaseMessaging.getInstance().token.addOnCompleteListener { task ->
            val token = if (task.isSuccessful) task.result?.takeIf(String::isNotBlank) else null
            if (token != null) {
                CheenHubPushStore.saveFcmToken(this, token)
                Log.i(CHEENHUB_PUSH_LOG_TAG, "FCM installation is ready for synchronization")
            } else {
                Log.w(CHEENHUB_PUSH_LOG_TAG, "FCM token request failed")
            }
            nativeOnCheenHubPushInstallationResult(
                requestId,
                installationId,
                token,
                if (token == null) "fcm_token_unavailable" else null,
            )
        }
    }

    fun requestCheenHubGoogleIdToken(
        requestId: Int,
        serverClientId: String,
        nonce: String,
    ) {
        if (serverClientId.isBlank() || nonce.isBlank()) {
            Log.w(CHEENHUB_AUTH_LOG_TAG, "Google sign-in configuration is incomplete")
            nativeOnCheenHubGoogleIdTokenResult(
                requestId,
                null,
                "invalid_google_sign_in_configuration",
                false,
            )
            return
        }

        val option = GetSignInWithGoogleOption.Builder(serverClientId)
            .setNonce(nonce)
            .build()
        val request = GetCredentialRequest.Builder()
            .addCredentialOption(option)
            .build()
        Log.d(CHEENHUB_AUTH_LOG_TAG, "Opening Android Credential Manager for Google sign-in")
        CredentialManager.create(this).getCredentialAsync(
            this,
            request,
            CancellationSignal(),
            { command -> runOnUiThread(command) },
            object : CredentialManagerCallback<GetCredentialResponse, GetCredentialException> {
                override fun onResult(result: GetCredentialResponse) {
                    val credential = result.credential
                    if (
                        credential !is CustomCredential ||
                        credential.type !=
                        GoogleIdTokenCredential.TYPE_GOOGLE_ID_TOKEN_CREDENTIAL
                    ) {
                        Log.w(
                            CHEENHUB_AUTH_LOG_TAG,
                            "Credential Manager returned an unexpected credential type",
                        )
                        nativeOnCheenHubGoogleIdTokenResult(
                            requestId,
                            null,
                            "unexpected_credential_type",
                            false,
                        )
                        return
                    }
                    try {
                        val idToken = GoogleIdTokenCredential
                            .createFrom(credential.data)
                            .idToken
                        Log.i(CHEENHUB_AUTH_LOG_TAG, "Google ID token was received")
                        nativeOnCheenHubGoogleIdTokenResult(
                            requestId,
                            idToken,
                            null,
                            false,
                        )
                    } catch (_: GoogleIdTokenParsingException) {
                        Log.w(CHEENHUB_AUTH_LOG_TAG, "Google ID token response is invalid")
                        nativeOnCheenHubGoogleIdTokenResult(
                            requestId,
                            null,
                            "google_id_token_parse_failed",
                            false,
                        )
                    }
                }

                override fun onError(error: GetCredentialException) {
                    val cancelled = error is GetCredentialCancellationException
                    if (cancelled) {
                        Log.d(CHEENHUB_AUTH_LOG_TAG, "Google sign-in was cancelled")
                    } else {
                        Log.w(
                            CHEENHUB_AUTH_LOG_TAG,
                            "Google sign-in failed: ${error.javaClass.simpleName}",
                        )
                    }
                    nativeOnCheenHubGoogleIdTokenResult(
                        requestId,
                        null,
                        if (cancelled) null else error.javaClass.simpleName,
                        cancelled,
                    )
                }
            },
        )
    }

    fun openCheenHubUpdateDownload(downloadUrl: String): Boolean {
        val uri = runCatching { Uri.parse(downloadUrl) }.getOrNull()
        if (uri?.scheme != "https" || uri.host.isNullOrBlank()) {
            Log.w(CHEENHUB_UPDATE_LOG_TAG, "Rejected invalid application update URL")
            return false
        }

        return runCatching {
            val intent = Intent(Intent.ACTION_VIEW, uri).apply {
                addCategory(Intent.CATEGORY_BROWSABLE)
                selector = Intent(Intent.ACTION_MAIN)
                    .addCategory(Intent.CATEGORY_APP_BROWSER)
            }
            startActivity(intent)
            Log.i(CHEENHUB_UPDATE_LOG_TAG, "Application update download opened in browser")
            true
        }.getOrElse { error ->
            Log.w(
                CHEENHUB_UPDATE_LOG_TAG,
                "Application update browser could not be opened: ${error.javaClass.simpleName}",
            )
            false
        }
    }

    fun consumeCheenHubPendingDirectMessageConversationId(): String? =
        CheenHubPushStore.consumePendingConversationId(this)

    fun consumeCheenHubPendingFriendRequests(): Boolean =
        CheenHubPushStore.consumePendingFriendRequests(this)

    fun consumeCheenHubPendingDirectCallAction(): String? =
        CheenHubPushStore.consumePendingDirectCallAction(this)

    fun clearCheenHubPendingDirectCallAction(callId: String) {
        CheenHubPushStore.clearPendingDirectCallAction(this, callId)
    }

    fun setCheenHubActiveDirectMessageConversationId(conversationId: String?) {
        CheenHubPushStore.setActiveConversationId(this, conversationId)
    }

    fun clearCheenHubDirectMessageNotification(conversationId: String) {
        CheenHubPushStore.clearConversation(this, conversationId)
    }

    fun showCheenHubIncomingCallNotification(
        callId: String,
        conversationId: String,
        callerNickname: String,
    ) {
        if (CheenHubPushStore.isAppForeground(this)) return
        CheenHubCallNotifications.show(this, callId, conversationId, callerNickname)
    }

    fun clearCheenHubIncomingCallNotification(callId: String) {
        CheenHubCallNotifications.clear(this, callId)
    }

    private fun acceptNotificationIntent(intent: Intent?) {
        when (intent?.action) {
            CHEENHUB_ANSWER_DIRECT_CALL_ACTION,
            CHEENHUB_DECLINE_DIRECT_CALL_ACTION -> {
                val callId = intent.getStringExtra(CHEENHUB_CALL_ID_EXTRA)
                    ?.let { value -> runCatching { UUID.fromString(value).toString() }.getOrNull() }
                if (callId == null) {
                    Log.w(CHEENHUB_PUSH_LOG_TAG, "Incoming-call notification action rejected")
                    return
                }

                val accept = intent.action == CHEENHUB_ANSWER_DIRECT_CALL_ACTION
                val storedAction = if (accept) "accept" else "decline"
                val nativeAction = if (accept) {
                    DIRECT_CALL_NOTIFICATION_ACTION_ACCEPT
                } else {
                    DIRECT_CALL_NOTIFICATION_ACTION_DECLINE
                }

                // Сначала сохраняем действие. Если Activity поднялась раньше Rust provider,
                // оно будет подобрано после восстановления realtime-состояния.
                CheenHubPushStore.setPendingDirectCallAction(
                    this,
                    callId,
                    storedAction,
                )
                CheenHubCallNotifications.clear(this, callId)

                runCatching {
                    nativeOnCheenHubIncomingCallNotificationAction(callId, nativeAction)
                }.onFailure {
                    Log.d(
                        CHEENHUB_PUSH_LOG_TAG,
                        "Rust incoming-call action bridge is not ready; pending action was stored",
                    )
                }

                Log.i(
                    CHEENHUB_PUSH_LOG_TAG,
                    "Incoming-call notification action accepted; action=$storedAction",
                )
            }

            CHEENHUB_OPEN_DIRECT_MESSAGE_ACTION -> {
                val conversationId = intent.getStringExtra(CHEENHUB_CONVERSATION_ID_EXTRA)
                    ?.let { value -> runCatching { UUID.fromString(value).toString() }.getOrNull() }
                if (conversationId == null) {
                    Log.w(CHEENHUB_PUSH_LOG_TAG, "Direct-message notification intent rejected")
                    return
                }
                CheenHubPushStore.setPendingConversationId(this, conversationId)
                runCatching { nativeOnCheenHubDirectMessageNotificationOpened(conversationId) }
                    .onFailure {
                        Log.d(
                            CHEENHUB_PUSH_LOG_TAG,
                            "Native notification-open callback is not ready; pending destination was stored",
                        )
                    }
                Log.i(CHEENHUB_PUSH_LOG_TAG, "Direct-message notification intent accepted")
            }
            CHEENHUB_OPEN_FRIEND_REQUESTS_ACTION -> {
                CheenHubPushStore.setPendingFriendRequests(this)
                runCatching { nativeOnCheenHubFriendRequestNotificationOpened() }
                    .onFailure {
                        Log.d(
                            CHEENHUB_PUSH_LOG_TAG,
                            "Native friend-request callback is not ready; pending destination was stored",
                        )
                    }
                Log.i(CHEENHUB_PUSH_LOG_TAG, "Friend-request notification intent accepted")
            }
        }
    }

    fun requestCheenHubPermission(permission: String, requestCode: Int) {
        requestPermissions(arrayOf(permission), requestCode)
    }

    fun requestCheenHubMediaProjection(requestCode: Int) {
        val manager = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        startActivityForResult(manager.createScreenCaptureIntent(), requestCode)
    }

    fun startCheenHubForegroundService(kind: String) {
        if (kind == "voicePlayback") configureVoiceAudio()
        val intent = Intent(this, DioxusForegroundService::class.java)
            .setAction(DioxusForegroundService.ACTION_START)
            .putExtra(DioxusForegroundService.EXTRA_KIND, kind)
        startForegroundService(intent)
    }

    fun stopCheenHubForegroundService(kind: String) {
        if (kind == "voicePlayback") releaseVoiceAudio()
        val intent = Intent(this, DioxusForegroundService::class.java)
            .setAction(DioxusForegroundService.ACTION_STOP)
            .putExtra(DioxusForegroundService.EXTRA_KIND, kind)
        startService(intent)
    }

    fun updateCheenHubVoiceNotification(
        active: Boolean,
        targetKind: Int,
        targetId: String?,
        targetName: String?,
        microphoneState: Int,
    ) {
        val intent = Intent(this, DioxusForegroundService::class.java)
            .setAction(DioxusForegroundService.ACTION_UPDATE_VOICE_NOTIFICATION)
            .putExtra(DioxusForegroundService.EXTRA_VOICE_ACTIVE, active)
            .putExtra(DioxusForegroundService.EXTRA_VOICE_TARGET_KIND, targetKind)
            .putExtra(DioxusForegroundService.EXTRA_VOICE_TARGET_ID, targetId)
            .putExtra(DioxusForegroundService.EXTRA_VOICE_TARGET_NAME, targetName)
            .putExtra(DioxusForegroundService.EXTRA_VOICE_MICROPHONE_STATE, microphoneState)
        startService(intent)
    }

    fun startCheenHubCamera(
        captureId: Int,
        surface: Surface,
        width: Int,
        height: Int,
        frameRate: Int,
    ) {
        require(width > 0 && height > 0 && frameRate > 0) { "Invalid camera capture configuration" }
        check(!captures.containsKey(captureId)) { "Capture id is already active" }

        val cameraManager = getSystemService(CameraManager::class.java)
        val cameraId = selectCamera(cameraManager)
        // Camera2 и остановка захвата выполняются на одном looper без ожидания latch.
        val handler = Handler(mainLooper)
        val resources = CameraResources(handler, surface)
        captures[captureId] = resources
        fun fail(error: Throwable) {
            if (!captures.remove(captureId, resources)) return
            resources.close()
            Log.w("CheenHubCapture", "Camera2 capture failed: $captureId", error)
            if (resources.started) nativeOnCheenHubCaptureEnded(captureId)
            else nativeOnCheenHubCameraStarted(captureId, error.message ?: "Camera2 capture failed")
        }
        val timeout = Runnable { fail(IllegalStateException("Timed out while starting Camera2 capture")) }
        resources.timeout = timeout
        handler.postDelayed(timeout, CAPTURE_START_TIMEOUT_SECONDS * 1000)
        try {
            cameraManager.openCamera(cameraId, object : CameraDevice.StateCallback() {
                override fun onOpened(camera: CameraDevice) {
                    if (captures[captureId] !== resources) { camera.close(); return }
                    resources.camera = camera
                    runCatching {
                        val request = camera.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                            addTarget(surface)
                            set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
                            selectFpsRange(cameraManager, cameraId, frameRate)?.let {
                                set(CaptureRequest.CONTROL_AE_TARGET_FPS_RANGE, it)
                            }
                        }.build()
                        camera.createCaptureSession(listOf(surface), object : CameraCaptureSession.StateCallback() {
                            override fun onConfigured(session: CameraCaptureSession) {
                                if (captures[captureId] !== resources) { session.close(); return }
                                resources.session = session
                                runCatching { session.setRepeatingRequest(request, null, handler) }
                                    .onSuccess {
                                        handler.removeCallbacks(timeout)
                                        resources.started = true
                                        nativeOnCheenHubCameraStarted(captureId, null)
                                    }.onFailure(::fail)
                            }
                            override fun onConfigureFailed(session: CameraCaptureSession) {
                                session.close()
                                fail(IllegalStateException("Camera2 capture session configuration failed"))
                            }
                        }, handler)
                    }.onFailure(::fail)
                }
                override fun onDisconnected(camera: CameraDevice) {
                    camera.close()
                    fail(IllegalStateException("Camera was disconnected"))
                }
                override fun onError(camera: CameraDevice, error: Int) {
                    camera.close()
                    fail(IllegalStateException("Camera2 error: $error"))
                }
            }, handler)
        } catch (error: Throwable) {
            fail(error)
        }
    }

    fun cheenHubScreenDimensions(): Long {
        val (width, height) = if (android.os.Build.VERSION.SDK_INT >= 30) {
            val bounds = windowManager.maximumWindowMetrics.bounds
            bounds.width() to bounds.height()
        } else {
            resources.displayMetrics.widthPixels to resources.displayMetrics.heightPixels
        }
        return (width.toLong() shl 32) or (height.toLong() and 0xffffffffL)
    }

    fun startCheenHubScreenShare(
        captureId: Int,
        grant: Intent,
        surface: Surface,
        width: Int,
        height: Int,
    ) {
        require(width > 0 && height > 0) { "Invalid screen capture dimensions" }
        check(!captures.containsKey(captureId)) { "Capture id is already active" }
        val manager = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        val projection = manager.getMediaProjection(Activity.RESULT_OK, grant)
            ?: throw IllegalStateException("MediaProjection grant is no longer valid")
        val resources = ProjectionResources(projection, surface)
        captures[captureId] = resources
        projection.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() = captureEnded(captureId)
        }, Handler(mainLooper))
        try {
            resources.display = projection.createVirtualDisplay(
                "CheenHub screen share",
                width,
                height,
                resources.densityDpi,
                android.hardware.display.DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR,
                surface,
                null,
                null,
            )
        } catch (error: Throwable) {
            captures.remove(captureId)
            resources.close()
            throw error
        }
    }

    fun stopCheenHubCapture(captureId: Int) {
        captures.remove(captureId)?.close()
    }

    private fun captureEnded(captureId: Int) {
        val resources = captures.remove(captureId) ?: return
        resources.close()
        nativeOnCheenHubCaptureEnded(captureId)
    }

    private fun selectCamera(manager: CameraManager): String {
        return manager.cameraIdList.firstOrNull { id ->
            manager.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING) ==
                CameraCharacteristics.LENS_FACING_FRONT
        } ?: manager.cameraIdList.firstOrNull()
        ?: throw IllegalStateException("No Android camera is available")
    }

    private fun configureVoiceAudio() {
        if (voiceAudioFocusRequested) {
            Log.d(CHEENHUB_VOICE_LOG_TAG, "Voice audio focus is already requested")
            return
        }
        val manager = getSystemService(AudioManager::class.java)
        manager.mode = AudioManager.MODE_IN_COMMUNICATION
        val requestResult = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                        .build(),
                )
                .setWillPauseWhenDucked(true)
                .setOnAudioFocusChangeListener(voiceAudioFocusChangeListener)
                .build()
            voiceAudioFocus = request
            manager.requestAudioFocus(request)
        } else {
            @Suppress("DEPRECATION")
            manager.requestAudioFocus(
                voiceAudioFocusChangeListener,
                AudioManager.STREAM_VOICE_CALL,
                AudioManager.AUDIOFOCUS_GAIN,
            )
        }
        voiceAudioFocusRequested = requestResult == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        if (voiceAudioFocusRequested) {
            Log.i(CHEENHUB_VOICE_LOG_TAG, "Voice audio focus granted")
            nativeOnCheenHubVoiceAudioFocusChanged(AudioManager.AUDIOFOCUS_GAIN)
        } else {
            voiceAudioFocus = null
            manager.mode = AudioManager.MODE_NORMAL
            Log.w(
                CHEENHUB_VOICE_LOG_TAG,
                "Voice audio focus request failed; voice capture and playback will stay paused",
            )
            nativeOnCheenHubVoiceAudioFocusChanged(AudioManager.AUDIOFOCUS_LOSS)
        }
    }

    fun getCheenHubVoiceOutputRoute(): Int {
        val manager = getSystemService(AudioManager::class.java)
        if (!hasVoiceOutputRoutes(manager)) {
            Log.i(
                CHEENHUB_VOICE_LOG_TAG,
                "Voice output route switch is unavailable because speaker or earpiece is missing",
            )
            return VOICE_OUTPUT_UNSUPPORTED
        }
        val speakerEnabled = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            manager.communicationDevice?.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER
        } else {
            @Suppress("DEPRECATION")
            manager.isSpeakerphoneOn
        }
        return if (speakerEnabled) VOICE_OUTPUT_SPEAKER else VOICE_OUTPUT_EARPIECE
    }

    fun setCheenHubVoiceOutputRoute(speaker: Boolean): Boolean {
        val manager = getSystemService(AudioManager::class.java)
        if (!voiceAudioFocusRequested) {
            Log.w(
                CHEENHUB_VOICE_LOG_TAG,
                "Ignored voice output route change because no active voice call owns audio focus",
            )
            return false
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val requestedType = if (speaker) {
                AudioDeviceInfo.TYPE_BUILTIN_SPEAKER
            } else {
                AudioDeviceInfo.TYPE_BUILTIN_EARPIECE
            }
            val requestedDevice =
                manager.availableCommunicationDevices.firstOrNull { it.type == requestedType }
            if (requestedDevice == null) {
                manager.clearCommunicationDevice()
                Log.w(
                    CHEENHUB_VOICE_LOG_TAG,
                    "Voice output route unavailable; cleared explicit communication device",
                )
                return false
            }
            if (!manager.setCommunicationDevice(requestedDevice)) {
                manager.clearCommunicationDevice()
                Log.w(
                    CHEENHUB_VOICE_LOG_TAG,
                    "Android rejected voice output route; cleared explicit communication device",
                )
                return false
            }
        } else {
            if (!hasVoiceOutputRoutes(manager)) {
                @Suppress("DEPRECATION")
                manager.isSpeakerphoneOn = false
                Log.w(
                    CHEENHUB_VOICE_LOG_TAG,
                    "Voice output route unavailable; disabled legacy speakerphone override",
                )
                return false
            }
            @Suppress("DEPRECATION")
            manager.isSpeakerphoneOn = speaker
        }
        Log.i(
            CHEENHUB_VOICE_LOG_TAG,
            if (speaker) {
                "Voice output switched to speakerphone"
            } else {
                "Voice output switched to earpiece"
            },
        )
        return true
    }

    private fun hasVoiceOutputRoutes(manager: AudioManager): Boolean {
        val outputTypes = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            manager.availableCommunicationDevices.map(AudioDeviceInfo::getType)
        } else {
            manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS).map(AudioDeviceInfo::getType)
        }
        return AudioDeviceInfo.TYPE_BUILTIN_SPEAKER in outputTypes &&
            AudioDeviceInfo.TYPE_BUILTIN_EARPIECE in outputTypes
    }

    private fun handleVoiceAudioFocusChange(focusChange: Int) {
        when (focusChange) {
            AudioManager.AUDIOFOCUS_GAIN -> {
                Log.i(CHEENHUB_VOICE_LOG_TAG, "Voice audio focus gained")
            }
            AudioManager.AUDIOFOCUS_LOSS -> {
                Log.w(CHEENHUB_VOICE_LOG_TAG, "Voice audio focus lost")
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                Log.i(CHEENHUB_VOICE_LOG_TAG, "Voice audio focus lost temporarily")
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> {
                Log.i(
                    CHEENHUB_VOICE_LOG_TAG,
                    "Voice audio focus requested ducking; voice media will pause",
                )
            }
            else -> {
                Log.d(
                    CHEENHUB_VOICE_LOG_TAG,
                    "Ignored unknown voice audio focus change=$focusChange",
                )
                return
            }
        }
        nativeOnCheenHubVoiceAudioFocusChanged(focusChange)
    }

    private fun releaseVoiceAudio() {
        val manager = getSystemService(AudioManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            manager.clearCommunicationDevice()
        } else {
            @Suppress("DEPRECATION")
            manager.isSpeakerphoneOn = false
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            voiceAudioFocus?.let(manager::abandonAudioFocusRequest)
            voiceAudioFocus = null
        } else {
            @Suppress("DEPRECATION")
            manager.abandonAudioFocus(voiceAudioFocusChangeListener)
        }
        voiceAudioFocusRequested = false
        manager.mode = AudioManager.MODE_NORMAL
        Log.i(CHEENHUB_VOICE_LOG_TAG, "Voice audio focus released")
    }

    private fun selectFpsRange(manager: CameraManager, cameraId: String, requested: Int): Range<Int>? {
        val ranges = manager.getCameraCharacteristics(cameraId)
            .get(CameraCharacteristics.CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES)
            ?: return null
        return ranges.filter { requested in it }.minByOrNull { it.upper - it.lower }
            ?: ranges.minByOrNull { kotlin.math.abs(it.upper - requested) }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        val granted = grantResults.firstOrNull() == android.content.pm.PackageManager.PERMISSION_GRANTED
        val canAskAgain = permissions.firstOrNull()?.let(::shouldShowRequestPermissionRationale) ?: false
        nativeOnCheenHubPermissionResult(requestCode, granted, canAskAgain)
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        nativeOnCheenHubMediaProjectionResult(requestCode, resultCode == Activity.RESULT_OK, data)
    }

    private external fun nativeOnCheenHubPermissionResult(
        requestCode: Int,
        granted: Boolean,
        canAskAgain: Boolean,
    )

    private external fun nativeOnCheenHubMediaProjectionResult(
        requestCode: Int,
        granted: Boolean,
        data: Intent?,
    )

    private external fun nativeOnCheenHubCameraStarted(captureId: Int, error: String?)

    private external fun nativeOnCheenHubCaptureEnded(captureId: Int)

    private external fun nativeOnCheenHubPushInstallationResult(
        requestId: Int,
        installationId: String,
        token: String?,
        errorCode: String?,
    )

    private external fun nativeOnCheenHubGoogleIdTokenResult(
        requestId: Int,
        idToken: String?,
        errorCode: String?,
        cancelled: Boolean,
    )

    private external fun nativeOnCheenHubDirectMessageNotificationOpened(conversationId: String)

    private external fun nativeOnCheenHubFriendRequestNotificationOpened()

    private external fun nativeOnCheenHubIncomingCallNotificationAction(
        callId: String,
        action: Int,
    )

    private external fun nativeOnCheenHubVisibilityChanged(visible: Boolean)

    private external fun nativeOnCheenHubVoiceAudioFocusChanged(focusChange: Int)

    override fun onDestroy() {
        for ((captureId, capture) in captures.entries.toList()) {
            if (!captures.remove(captureId, capture)) continue
            capture.close()
            if (capture is CameraResources && !capture.started) {
                nativeOnCheenHubCameraStarted(captureId, "Camera2 activity destroyed")
            } else {
                nativeOnCheenHubCaptureEnded(captureId)
            }
        }
        releaseVoiceAudio()
        super.onDestroy()
    }

    private sealed interface CaptureResources {
        fun close()
    }

    private class CameraResources(
        private val handler: Handler,
        private val surface: Surface,
    ) : CaptureResources {
        var camera: CameraDevice? = null
        var session: CameraCaptureSession? = null
        var timeout: Runnable? = null
        var started = false

        override fun close() {
            timeout?.let(handler::removeCallbacks)
            runCatching { session?.stopRepeating() }
            session?.close()
            camera?.close()
            surface.release()
        }
    }

    private inner class ProjectionResources(
        private val projection: MediaProjection,
        private val surface: Surface,
    ) : CaptureResources {
        var display: android.hardware.display.VirtualDisplay? = null
        val densityDpi: Int get() = resources.configuration.densityDpi

        override fun close() {
            display?.release()
            projection.stop()
            surface.release()
        }
    }

    companion object {
        private const val CAPTURE_START_TIMEOUT_SECONDS = 5L
    }
}

private const val CHEENHUB_PUSH_LOG_TAG = "CheenHubPush"
private const val CHEENHUB_AUTH_LOG_TAG = "CheenHubAuth"
private const val CHEENHUB_UPDATE_LOG_TAG = "CheenHubUpdate"
private const val CHEENHUB_VOICE_LOG_TAG = "CheenHubVoice"
private const val VOICE_OUTPUT_UNSUPPORTED = 0
private const val VOICE_OUTPUT_EARPIECE = 1
private const val VOICE_OUTPUT_SPEAKER = 2
private const val CHEENHUB_OPEN_DIRECT_MESSAGE_ACTION =
    "ru.cheenhub.action.OPEN_DIRECT_MESSAGE"
private const val CHEENHUB_OPEN_FRIEND_REQUESTS_ACTION =
    "ru.cheenhub.action.OPEN_FRIEND_REQUESTS"
private const val CHEENHUB_ANSWER_DIRECT_CALL_ACTION =
    "ru.cheenhub.action.ANSWER_DIRECT_CALL"
private const val CHEENHUB_DECLINE_DIRECT_CALL_ACTION =
    "ru.cheenhub.action.DECLINE_DIRECT_CALL"
private const val CHEENHUB_CONVERSATION_ID_EXTRA = "cheenhub_conversation_id"
private const val CHEENHUB_CALL_ID_EXTRA = "cheenhub_call_id"
private const val CHEENHUB_CALLER_NICKNAME_EXTRA = "cheenhub_caller_nickname"
private const val CHEENHUB_CALL_EXPIRES_AT_EXTRA = "cheenhub_call_expires_at"
private const val DIRECT_CALL_NOTIFICATION_ACTION_ACCEPT = 1
private const val DIRECT_CALL_NOTIFICATION_ACTION_DECLINE = 2

class CheenHubApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        CheenHubPushStore.setAppForeground(this, false)
        CheenHubNotifications.ensureChannel(this)
        CheenHubFirebase.initialize(this)
    }
}

object CheenHubFirebase {
    private const val META_PROJECT_ID = "ru.cheenhub.firebase.project_id"
    private const val META_APPLICATION_ID = "ru.cheenhub.firebase.application_id"
    private const val META_API_KEY = "ru.cheenhub.firebase.api_key"
    private const val META_SENDER_ID = "ru.cheenhub.firebase.sender_id"
    private const val UNCONFIGURED_PREFIX = "CONFIGURE_CHEENHUB_"

    @Synchronized
    fun initialize(context: Context): Boolean {
        if (FirebaseApp.getApps(context).isNotEmpty()) return true
        val metadata = runCatching {
            context.packageManager.getApplicationInfo(
                context.packageName,
                android.content.pm.PackageManager.GET_META_DATA,
            ).metaData
        }.getOrElse { error ->
            Log.e(CHEENHUB_PUSH_LOG_TAG, "Firebase metadata lookup failed", error)
            return false
        }
        val projectId = metadata?.getString(META_PROJECT_ID).configuredValue()
        val applicationId = metadata?.getString(META_APPLICATION_ID).configuredValue()
        val apiKey = metadata?.getString(META_API_KEY).configuredValue()
        val senderId = metadata?.getString(META_SENDER_ID).configuredValue()
        if (projectId == null || applicationId == null || apiKey == null || senderId == null) {
            Log.w(
                CHEENHUB_PUSH_LOG_TAG,
                "FCM is disabled: configure Firebase project_id, application_id, api_key and sender_id metadata",
            )
            return false
        }
        val options = FirebaseOptions.Builder()
            .setProjectId(projectId)
            .setApplicationId(applicationId)
            .setApiKey(apiKey)
            .setGcmSenderId(senderId)
            .build()
        return runCatching {
            FirebaseApp.initializeApp(context, options)
            true
        }
            .onSuccess { Log.i(CHEENHUB_PUSH_LOG_TAG, "Firebase application initialized") }
            .onFailure { error ->
                Log.e(CHEENHUB_PUSH_LOG_TAG, "Firebase application initialization failed", error)
            }
            .getOrDefault(false)
    }

    private fun String?.configuredValue(): String? = this
        ?.trim()
        ?.takeIf { it.isNotEmpty() && !it.startsWith(UNCONFIGURED_PREFIX) }
}

class CheenHubFirebaseMessagingService : FirebaseMessagingService() {
    override fun onNewToken(token: String) {
        super.onNewToken(token)
        CheenHubPushStore.saveFcmToken(this, token)
        Log.i(CHEENHUB_PUSH_LOG_TAG, "FCM token was refreshed and stored")
    }

    override fun onMessageReceived(remoteMessage: RemoteMessage) {
        super.onMessageReceived(remoteMessage)
        val message = CheenHubDirectMessagePayload.parse(remoteMessage.data)
        if (message != null) {
            handleDirectMessage(message)
            return
        }
        val friendRequest = CheenHubFriendRequestPayload.parse(remoteMessage.data)
        if (friendRequest != null) {
            CheenHubNotifications.showFriendRequest(this, friendRequest)
            Log.i(CHEENHUB_PUSH_LOG_TAG, "Friend-request notification shown")
            return
        }
        val incomingCall = CheenHubIncomingCallPayload.parse(remoteMessage.data)
        if (incomingCall != null) {
            if (incomingCall.expiresAtMillis <= System.currentTimeMillis()) {
                CheenHubCallNotifications.clear(this, incomingCall.callId)
                Log.i(
                    CHEENHUB_PUSH_LOG_TAG,
                    "Ignored expired incoming-call push; call_id=${incomingCall.callId}",
                )
                return
            }

            if (CheenHubPushStore.isAppForeground(this)) {
                Log.d(
                    CHEENHUB_PUSH_LOG_TAG,
                    "Suppressed system incoming-call notification while app is foreground",
                )
                return
            }

            CheenHubCallNotifications.show(
                this,
                incomingCall.callId,
                incomingCall.conversationId,
                incomingCall.callerNickname,
                incomingCall.expiresAtMillis,
            )
            Log.i(
                CHEENHUB_PUSH_LOG_TAG,
                "Incoming-call CallStyle notification shown; call_id=${incomingCall.callId}",
            )
            return
        }

        val callEnded = CheenHubCallEndedPayload.parse(remoteMessage.data)
        if (callEnded != null) {
            CheenHubCallNotifications.clear(this, callEnded.callId)
            Log.i(
                CHEENHUB_PUSH_LOG_TAG,
                "Call-ended push applied; call_id=${callEnded.callId}; reason=${callEnded.endReason}",
            )
            return
        }

        Log.w(CHEENHUB_PUSH_LOG_TAG, "Rejected malformed or unsupported FCM data payload")
    }

    private fun handleDirectMessage(message: CheenHubDirectMessagePayload) {
        val history = CheenHubPushStore.appendMessage(this, message)
        if (history == null) {
            Log.d(
                CHEENHUB_PUSH_LOG_TAG,
                "Ignored duplicate direct-message push",
            )
            return
        }
        if (CheenHubPushStore.shouldSuppress(this, message.conversationId)) {
            CheenHubPushStore.clearConversation(this, message.conversationId)
            Log.d(
                CHEENHUB_PUSH_LOG_TAG,
                "Suppressed direct-message notification for active conversation",
            )
            return
        }
        CheenHubNotifications.showConversation(this, history)
        Log.i(
            CHEENHUB_PUSH_LOG_TAG,
            "Direct-message notification updated; messages=${history.messages.size}",
        )
    }
}

private data class CheenHubDirectMessagePayload(
    val messageId: String,
    val conversationId: String,
    val sequence: Long,
    val senderUserId: String,
    val senderNickname: String,
    val bodyPreview: String,
    val createdAtMillis: Long,
) {
    companion object {
        private const val SCHEMA_VERSION = "1"
        private const val KIND = "direct_message"
        private const val MAX_NICKNAME_LENGTH = 100
        private const val MAX_BODY_LENGTH = 500

        fun parse(data: Map<String, String>): CheenHubDirectMessagePayload? {
            if (data["schema_version"] != SCHEMA_VERSION || data["kind"] != KIND) return null
            val messageId = data["message_id"].validUuid() ?: return null
            val conversationId = data["conversation_id"].validUuid() ?: return null
            val sequence = data["message_seq"]?.toLongOrNull()?.takeIf { it > 0 } ?: return null
            val senderUserId = data["sender_user_id"].validUuid() ?: return null
            val nickname = data["sender_nickname"].boundedText(MAX_NICKNAME_LENGTH) ?: return null
            val body = data["body_preview"].boundedText(MAX_BODY_LENGTH) ?: return null
            val createdAt = parseTimestamp(data["created_at"] ?: return null) ?: return null
            return CheenHubDirectMessagePayload(
                messageId,
                conversationId,
                sequence,
                senderUserId,
                nickname,
                body,
                createdAt,
            )
        }

        private fun String?.validUuid(): String? = this?.let { value ->
            runCatching { UUID.fromString(value).toString() }.getOrNull()
        }

        private fun String?.boundedText(maxLength: Int): String? = this
            ?.trim()
            ?.takeIf {
                it.isNotEmpty() && it.codePointCount(0, it.length) <= maxLength
            }

        private fun parseTimestamp(value: String): Long? {
            value.toLongOrNull()?.takeIf { it > 0 }?.let { return it }
            val patterns = listOf(
                "yyyy-MM-dd'T'HH:mm:ss.SSSSSSSSSXXX",
                "yyyy-MM-dd'T'HH:mm:ss.SSSXXX",
                "yyyy-MM-dd'T'HH:mm:ssXXX",
            )
            for (pattern in patterns) {
                try {
                    return SimpleDateFormat(pattern, Locale.US).apply {
                        isLenient = false
                        timeZone = TimeZone.getTimeZone("UTC")
                    }.parse(value)?.time
                } catch (_: ParseException) {
                    // Следующий формат проверяется без вывода содержимого payload в лог.
                }
            }
            return null
        }
    }
}

private data class CheenHubFriendRequestPayload(
    val requestId: String,
    val requesterUserId: String,
    val requesterNickname: String,
    val createdAtMillis: Long,
) {
    companion object {
        private const val SCHEMA_VERSION = "1"
        private const val KIND = "friend_request"
        private const val MAX_NICKNAME_LENGTH = 100

        fun parse(data: Map<String, String>): CheenHubFriendRequestPayload? {
            if (data["schema_version"] != SCHEMA_VERSION || data["kind"] != KIND) return null
            val requestId = data["request_id"].validUuid() ?: return null
            val requesterUserId = data["requester_user_id"].validUuid() ?: return null
            val nickname = data["requester_nickname"].boundedText(MAX_NICKNAME_LENGTH) ?: return null
            val createdAt = parseTimestamp(data["created_at"] ?: return null) ?: return null
            return CheenHubFriendRequestPayload(
                requestId,
                requesterUserId,
                nickname,
                createdAt,
            )
        }

        private fun String?.validUuid(): String? = this?.let { value ->
            runCatching { UUID.fromString(value).toString() }.getOrNull()
        }

        private fun String?.boundedText(maxLength: Int): String? = this
            ?.trim()
            ?.takeIf {
                it.isNotEmpty() && it.codePointCount(0, it.length) <= maxLength
            }

        private fun parseTimestamp(value: String): Long? {
            value.toLongOrNull()?.takeIf { it > 0 }?.let { return it }
            val patterns = listOf(
                "yyyy-MM-dd'T'HH:mm:ss.SSSSSSSSSXXX",
                "yyyy-MM-dd'T'HH:mm:ss.SSSXXX",
                "yyyy-MM-dd'T'HH:mm:ssXXX",
            )
            for (pattern in patterns) {
                try {
                    return SimpleDateFormat(pattern, Locale.US).apply {
                        isLenient = false
                        timeZone = TimeZone.getTimeZone("UTC")
                    }.parse(value)?.time
                } catch (_: ParseException) {
                    // Следующий формат проверяется без вывода содержимого payload в лог.
                }
            }
            return null
        }
    }
}

private data class CheenHubIncomingCallPayload(
    val eventId: String,
    val callId: String,
    val conversationId: String,
    val callerUserId: String,
    val callerNickname: String,
    val expiresAtMillis: Long,
) {
    companion object {
        private const val SCHEMA_VERSION = "1"
        private const val KIND = "incoming_call"
        private const val MAX_NICKNAME_LENGTH = 100

        fun parse(data: Map<String, String>): CheenHubIncomingCallPayload? {
            if (data["schema_version"] != SCHEMA_VERSION || data["kind"] != KIND) return null
            val eventId = data["event_id"].validUuid() ?: return null
            val callId = data["call_id"].validUuid() ?: return null
            val conversationId = data["conversation_id"].validUuid() ?: return null
            val callerUserId = data["caller_user_id"].validUuid() ?: return null
            val callerNickname =
                data["caller_nickname"].boundedText(MAX_NICKNAME_LENGTH) ?: return null
            val expiresAt = parseTimestamp(data["expires_at"] ?: return null) ?: return null
            return CheenHubIncomingCallPayload(
                eventId,
                callId,
                conversationId,
                callerUserId,
                callerNickname,
                expiresAt,
            )
        }

        private fun String?.validUuid(): String? = this?.let { value ->
            runCatching { UUID.fromString(value).toString() }.getOrNull()
        }

        private fun String?.boundedText(maxLength: Int): String? = this
            ?.trim()
            ?.takeIf { it.isNotEmpty() && it.codePointCount(0, it.length) <= maxLength }

        private fun parseTimestamp(value: String): Long? {
            val patterns = listOf(
                "yyyy-MM-dd'T'HH:mm:ss.SSSSSSSSSXXX",
                "yyyy-MM-dd'T'HH:mm:ss.SSSXXX",
                "yyyy-MM-dd'T'HH:mm:ssXXX",
            )
            for (pattern in patterns) {
                try {
                    return SimpleDateFormat(pattern, Locale.US).apply {
                        isLenient = false
                        timeZone = TimeZone.getTimeZone("UTC")
                    }.parse(value)?.time
                } catch (_: ParseException) {
                    // Следующий формат.
                }
            }
            return null
        }
    }
}

private data class CheenHubCallEndedPayload(
    val eventId: String,
    val callId: String,
    val endReason: String,
    val endedAtMillis: Long,
    val expiresAtMillis: Long,
) {
    companion object {
        private const val SCHEMA_VERSION = "1"
        private const val KIND = "call_ended"
        private val END_REASONS = setOf("cancelled", "declined", "timed_out", "ended")

        fun parse(data: Map<String, String>): CheenHubCallEndedPayload? {
            if (data["schema_version"] != SCHEMA_VERSION || data["kind"] != KIND) return null
            val eventId = data["event_id"].validUuid() ?: return null
            val callId = data["call_id"].validUuid() ?: return null
            val endReason = data["end_reason"]?.takeIf(END_REASONS::contains) ?: return null
            val endedAt = parseTimestamp(data["ended_at"] ?: return null) ?: return null
            val expiresAt = parseTimestamp(data["expires_at"] ?: return null) ?: return null
            return CheenHubCallEndedPayload(
                eventId,
                callId,
                endReason,
                endedAt,
                expiresAt,
            )
        }

        private fun String?.validUuid(): String? = this?.let { value ->
            runCatching { UUID.fromString(value).toString() }.getOrNull()
        }

        private fun parseTimestamp(value: String): Long? {
            val patterns = listOf(
                "yyyy-MM-dd'T'HH:mm:ss.SSSSSSSSSXXX",
                "yyyy-MM-dd'T'HH:mm:ss.SSSXXX",
                "yyyy-MM-dd'T'HH:mm:ssXXX",
            )
            for (pattern in patterns) {
                try {
                    return SimpleDateFormat(pattern, Locale.US).apply {
                        isLenient = false
                        timeZone = TimeZone.getTimeZone("UTC")
                    }.parse(value)?.time
                } catch (_: ParseException) {
                    // Следующий формат.
                }
            }
            return null
        }
    }
}

private data class CheenHubConversationHistory(
    val conversationId: String,
    val senderUserId: String,
    val senderNickname: String,
    val messages: List<CheenHubStoredMessage>,
)

private data class CheenHubStoredMessage(
    val messageId: String,
    val sequence: Long,
    val bodyPreview: String,
    val createdAtMillis: Long,
)

private object CheenHubPushStore {
    private const val PREFERENCES = "cheenhub_push"
    private const val INSTALLATION_ID = "installation_id"
    private const val FCM_TOKEN = "fcm_token"
    private const val PENDING_CONVERSATION = "pending_conversation_id"
    private const val PENDING_FRIEND_REQUESTS = "pending_friend_requests"
    private const val PENDING_DIRECT_CALL_ACTION = "pending_direct_call_action"
    private const val ACTIVE_CONVERSATION = "active_conversation_id"
    private const val APP_FOREGROUND = "app_foreground"
    private const val FULL_SCREEN_INTENT_SETTINGS_REQUESTED =
        "full_screen_intent_settings_requested"
    private const val HISTORY = "direct_message_history"
    private const val MAX_CONVERSATIONS = 20
    private const val MAX_MESSAGES_PER_CONVERSATION = 10
    private const val MAX_SEEN_MESSAGE_IDS = 200

    fun installationId(context: Context): String = synchronized(this) {
        val preferences = preferences(context)
        preferences.getString(INSTALLATION_ID, null) ?: UUID.randomUUID().toString().also {
            preferences.edit().putString(INSTALLATION_ID, it).apply()
        }
    }

    fun saveFcmToken(context: Context, token: String) {
        if (token.isBlank()) return
        preferences(context).edit().putString(FCM_TOKEN, token).apply()
    }

    fun setPendingConversationId(context: Context, conversationId: String) {
        val normalized = conversationId.validUuidOrNull() ?: return
        preferences(context).edit().putString(PENDING_CONVERSATION, normalized).apply()
    }

    fun consumePendingConversationId(context: Context): String? = synchronized(this) {
        val preferences = preferences(context)
        preferences.getString(PENDING_CONVERSATION, null)?.also {
            preferences.edit().remove(PENDING_CONVERSATION).apply()
        }
    }

    fun setPendingFriendRequests(context: Context) {
        preferences(context).edit().putBoolean(PENDING_FRIEND_REQUESTS, true).apply()
    }

    fun consumePendingFriendRequests(context: Context): Boolean = synchronized(this) {
        val preferences = preferences(context)
        val pending = preferences.getBoolean(PENDING_FRIEND_REQUESTS, false)
        if (pending) preferences.edit().remove(PENDING_FRIEND_REQUESTS).apply()
        pending
    }

    fun setPendingDirectCallAction(
        context: Context,
        callId: String,
        action: String,
    ) {
        val normalized = callId.validUuidOrNull() ?: return
        if (action != "accept" && action != "decline") return
        preferences(context)
            .edit()
            .putString(PENDING_DIRECT_CALL_ACTION, "$action:$normalized")
            .apply()
    }

    fun consumePendingDirectCallAction(context: Context): String? = synchronized(this) {
        val preferences = preferences(context)
        val pending = preferences.getString(PENDING_DIRECT_CALL_ACTION, null)
        if (pending != null) {
            preferences.edit().remove(PENDING_DIRECT_CALL_ACTION).apply()
        }
        pending
    }

    fun clearPendingDirectCallAction(context: Context, callId: String) = synchronized(this) {
        val normalized = callId.validUuidOrNull() ?: return
        val preferences = preferences(context)
        val pending = preferences.getString(PENDING_DIRECT_CALL_ACTION, null)
        if (pending?.substringAfter(':') == normalized) {
            preferences.edit().remove(PENDING_DIRECT_CALL_ACTION).apply()
        }
    }

    fun setActiveConversationId(context: Context, conversationId: String?) {
        val editor = preferences(context).edit()
        val normalized = conversationId.validUuidOrNull()
        if (normalized == null) editor.remove(ACTIVE_CONVERSATION)
        else editor.putString(ACTIVE_CONVERSATION, normalized)
        editor.apply()
    }

    fun setAppForeground(context: Context, foreground: Boolean) {
        preferences(context).edit().putBoolean(APP_FOREGROUND, foreground).apply()
    }

    fun isAppForeground(context: Context): Boolean =
        preferences(context).getBoolean(APP_FOREGROUND, false)

    fun markFullScreenIntentSettingsRequested(context: Context): Boolean =
        synchronized(this) {
            val preferences = preferences(context)
            if (preferences.getBoolean(FULL_SCREEN_INTENT_SETTINGS_REQUESTED, false)) {
                return@synchronized false
            }

            preferences.edit()
                .putBoolean(FULL_SCREEN_INTENT_SETTINGS_REQUESTED, true)
                .apply()
            true
        }

    fun shouldSuppress(context: Context, conversationId: String): Boolean {
        val preferences = preferences(context)
        return preferences.getBoolean(APP_FOREGROUND, false) &&
            preferences.getString(ACTIVE_CONVERSATION, null) == conversationId
    }

    fun appendMessage(
        context: Context,
        payload: CheenHubDirectMessagePayload,
    ): CheenHubConversationHistory? = synchronized(this) {
        val root = readRoot(context)
        val seen = root.optJSONArray("seen_message_ids") ?: JSONArray()
        if ((0 until seen.length()).any { seen.optString(it) == payload.messageId }) return null
        seen.put(payload.messageId)
        while (seen.length() > MAX_SEEN_MESSAGE_IDS) removeFirst(seen)
        root.put("seen_message_ids", seen)

        val conversations = root.optJSONObject("conversations") ?: JSONObject()
        val conversation = conversations.optJSONObject(payload.conversationId) ?: JSONObject()
        val messages = conversation.optJSONArray("messages") ?: JSONArray()
        messages.put(
            JSONObject()
                .put("message_id", payload.messageId)
                .put("sequence", payload.sequence)
                .put("body_preview", payload.bodyPreview)
                .put("created_at", payload.createdAtMillis),
        )
        val sortedMessages = (0 until messages.length())
            .mapNotNull(messages::optJSONObject)
            .sortedWith(compareBy({ it.optLong("sequence") }, { it.optLong("created_at") }))
            .takeLast(MAX_MESSAGES_PER_CONVERSATION)
        val boundedMessages = JSONArray().apply { sortedMessages.forEach(::put) }
        conversation
            .put("sender_user_id", payload.senderUserId)
            .put("sender_nickname", payload.senderNickname)
            .put("updated_at", payload.createdAtMillis)
            .put("messages", boundedMessages)
        conversations.put(payload.conversationId, conversation)
        trimConversations(conversations, context)
        root.put("conversations", conversations)
        writeRoot(context, root)
        conversationHistory(payload.conversationId, conversation)
    }

    fun clearConversation(context: Context, conversationId: String) = synchronized(this) {
        val normalized = conversationId.validUuidOrNull() ?: return
        val root = readRoot(context)
        root.optJSONObject("conversations")?.remove(normalized)
        writeRoot(context, root)
        context.getSystemService(NotificationManager::class.java)
            .cancel(notificationTag(normalized), CheenHubNotifications.CONVERSATION_NOTIFICATION_ID)
    }

    private fun trimConversations(conversations: JSONObject, context: Context) {
        val ids = conversations.keys().asSequence().toList()
        if (ids.size <= MAX_CONVERSATIONS) return
        ids.sortedBy { conversations.optJSONObject(it)?.optLong("updated_at") ?: 0L }
            .take(ids.size - MAX_CONVERSATIONS)
            .forEach { id ->
                conversations.remove(id)
                context.getSystemService(NotificationManager::class.java)
                    .cancel(notificationTag(id), CheenHubNotifications.CONVERSATION_NOTIFICATION_ID)
            }
    }

    private fun conversationHistory(
        conversationId: String,
        conversation: JSONObject,
    ): CheenHubConversationHistory {
        val messages = conversation.optJSONArray("messages") ?: JSONArray()
        return CheenHubConversationHistory(
            conversationId,
            conversation.optString("sender_user_id"),
            conversation.optString("sender_nickname"),
            (0 until messages.length()).mapNotNull { index ->
                messages.optJSONObject(index)?.let { message ->
                    CheenHubStoredMessage(
                        message.optString("message_id"),
                        message.optLong("sequence"),
                        message.optString("body_preview"),
                        message.optLong("created_at"),
                    )
                }
            },
        )
    }

    private fun readRoot(context: Context): JSONObject {
        val stored = preferences(context).getString(HISTORY, null) ?: return JSONObject()
        return runCatching { JSONObject(stored) }.getOrElse {
            Log.w(CHEENHUB_PUSH_LOG_TAG, "Discarded invalid local notification history")
            JSONObject()
        }
    }

    private fun writeRoot(context: Context, root: JSONObject) {
        preferences(context).edit().putString(HISTORY, root.toString()).apply()
    }

    private fun removeFirst(array: JSONArray) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.KITKAT) array.remove(0)
    }

    private fun preferences(context: Context) =
        context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)

    private fun String?.validUuidOrNull(): String? = this?.let {
        runCatching { UUID.fromString(it).toString() }.getOrNull()
    }

    private fun notificationTag(conversationId: String) = "cheenhub_dm:$conversationId"
}

private object CheenHubNotifications {
    const val CONVERSATION_NOTIFICATION_ID = 2001
    private const val FRIEND_REQUEST_NOTIFICATION_ID = 2003
    private const val DIRECT_MESSAGES_CHANNEL_ID = "cheenhub_direct_messages"
    private const val FRIEND_REQUESTS_CHANNEL_ID = "cheenhub_friend_requests"

    fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val directMessages = NotificationChannel(
            DIRECT_MESSAGES_CHANNEL_ID,
            "Личные сообщения",
            NotificationManager.IMPORTANCE_HIGH,
        ).apply {
            description = "Уведомления о новых личных сообщениях CheenHub"
        }
        val friendRequests = NotificationChannel(
            FRIEND_REQUESTS_CHANNEL_ID,
            "Приглашения в друзья",
            NotificationManager.IMPORTANCE_HIGH,
        ).apply {
            description = "Уведомления о новых приглашениях в друзья CheenHub"
        }
        context.getSystemService(NotificationManager::class.java)
            .createNotificationChannels(listOf(directMessages, friendRequests))
    }

    fun showConversation(context: Context, history: CheenHubConversationHistory) {
        ensureChannel(context)
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            android.app.Notification.Builder(context, DIRECT_MESSAGES_CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            android.app.Notification.Builder(context)
        }
        val style = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val currentUser = android.app.Person.Builder()
                .setKey("cheenhub_current_user")
                .setName("Вы")
                .build()
            val sender = android.app.Person.Builder()
                .setKey(history.senderUserId)
                .setName(history.senderNickname)
                .build()
            android.app.Notification.MessagingStyle(currentUser).apply {
                isGroupConversation = false
                history.messages.forEach { message ->
                    addMessage(message.bodyPreview, message.createdAtMillis, sender)
                }
            }
        } else {
            @Suppress("DEPRECATION")
            android.app.Notification.MessagingStyle("Вы").apply {
                history.messages.forEach { message ->
                    addMessage(message.bodyPreview, message.createdAtMillis, history.senderNickname)
                }
            }
        }
        val intent = Intent(context, MainActivity::class.java)
            .setAction(CHEENHUB_OPEN_DIRECT_MESSAGE_ACTION)
            .putExtra(CHEENHUB_CONVERSATION_ID_EXTRA, history.conversationId)
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val pendingIntent = PendingIntent.getActivity(
            context,
            history.conversationId.hashCode(),
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = builder
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(history.senderNickname)
            .setContentText(history.messages.lastOrNull()?.bodyPreview ?: "Новое сообщение")
            .setCategory(android.app.Notification.CATEGORY_MESSAGE)
            .setAutoCancel(true)
            .setOnlyAlertOnce(false)
            .setShowWhen(true)
            .setWhen(history.messages.lastOrNull()?.createdAtMillis ?: System.currentTimeMillis())
            .setContentIntent(pendingIntent)
            .setStyle(style)
            .build()
        context.getSystemService(NotificationManager::class.java).notify(
            "cheenhub_dm:${history.conversationId}",
            CONVERSATION_NOTIFICATION_ID,
            notification,
        )
    }

    fun showFriendRequest(context: Context, request: CheenHubFriendRequestPayload) {
        ensureChannel(context)
        val intent = Intent(context, MainActivity::class.java)
            .setAction(CHEENHUB_OPEN_FRIEND_REQUESTS_ACTION)
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val pendingIntent = PendingIntent.getActivity(
            context,
            request.requestId.hashCode(),
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            android.app.Notification.Builder(context, FRIEND_REQUESTS_CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            android.app.Notification.Builder(context)
        }
        val notification = builder
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Новое приглашение в друзья")
            .setContentText("${request.requesterNickname} хочет добавить вас в друзья")
            .setCategory(android.app.Notification.CATEGORY_SOCIAL)
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(true)
            .setWhen(request.createdAtMillis)
            .setContentIntent(pendingIntent)
            .build()
        context.getSystemService(NotificationManager::class.java).notify(
            "cheenhub_friend_request:${request.requestId}",
            FRIEND_REQUEST_NOTIFICATION_ID,
            notification,
        )
    }
}

private object CheenHubCallNotifications {
    private const val NOTIFICATION_ID = 2002
    private const val CHANNEL_ID = "cheenhub_personal_calls"
    private const val RING_TIMEOUT_MILLIS = 45_000L

    fun show(
        context: Context,
        callId: String,
        conversationId: String,
        callerNickname: String,
        expiresAtMillis: Long = System.currentTimeMillis() + RING_TIMEOUT_MILLIS,
    ) {
        val normalizedCallId = validUuid(callId) ?: return
        val normalizedConversationId = validUuid(conversationId) ?: return
        val nickname = callerNickname.trim().takeIf { it.isNotEmpty() } ?: return

        val now = System.currentTimeMillis()
        if (expiresAtMillis <= now) {
            clear(context, normalizedCallId)
            return
        }

        val remainingMillis =
            (expiresAtMillis - now).coerceIn(1L, RING_TIMEOUT_MILLIS)

        ensureChannel(context)

        val contentIntent = PendingIntent.getActivity(
            context,
            normalizedCallId.hashCode(),
            Intent(context, MainActivity::class.java)
                .setAction(CHEENHUB_OPEN_DIRECT_MESSAGE_ACTION)
                .putExtra(CHEENHUB_CONVERSATION_ID_EXTRA, normalizedConversationId)
                .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        val answerIntent = callActionPendingIntent(
            context,
            normalizedCallId,
            CHEENHUB_ANSWER_DIRECT_CALL_ACTION,
        )
        val declineIntent = callActionPendingIntent(
            context,
            normalizedCallId,
            CHEENHUB_DECLINE_DIRECT_CALL_ACTION,
        )

        val fullScreenIntent = PendingIntent.getActivity(
            context,
            "$normalizedCallId:fullscreen".hashCode(),
            Intent(context, IncomingCallActivity::class.java)
                .putExtra(CHEENHUB_CALL_ID_EXTRA, normalizedCallId)
                .putExtra(
                    CHEENHUB_CONVERSATION_ID_EXTRA,
                    normalizedConversationId,
                )
                .putExtra(CHEENHUB_CALLER_NICKNAME_EXTRA, nickname)
                .putExtra(CHEENHUB_CALL_EXPIRES_AT_EXTRA, expiresAtMillis)
                .addFlags(
                    Intent.FLAG_ACTIVITY_NEW_TASK or
                        Intent.FLAG_ACTIVITY_SINGLE_TOP or
                        Intent.FLAG_ACTIVITY_NO_USER_ACTION,
                ),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            android.app.Notification.Builder(context, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            android.app.Notification.Builder(context)
        }

        builder
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Входящий звонок")
            .setContentText(nickname)
            .setCategory(android.app.Notification.CATEGORY_CALL)
            .setContentIntent(contentIntent)
            .setAutoCancel(false)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(true)
            .setWhen(now)
            .setVisibility(android.app.Notification.VISIBILITY_PUBLIC)

        // На разблокированном Android 13+ система всё равно предпочитает heads-up.
        // Когда устройство заблокировано и разрешение доступно, этот PendingIntent
        // становится полноценным экраном входящего звонка.
        builder.setFullScreenIntent(fullScreenIntent, true)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            val notificationManager =
                context.getSystemService(NotificationManager::class.java)
            if (!notificationManager.canUseFullScreenIntent()) {
                Log.w(
                    CHEENHUB_PUSH_LOG_TAG,
                    "Full-screen call access is not granted; Android will use lock-screen heads-up fallback",
                )
            }
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val caller = android.app.Person.Builder()
                .setKey("cheenhub:$normalizedCallId")
                .setName(nickname)
                .setImportant(true)
                .build()

            builder.setStyle(
                android.app.Notification.CallStyle.forIncomingCall(
                    caller,
                    declineIntent,
                    answerIntent,
                ),
            )
        } else {
            builder.addAction(
                android.app.Notification.Action.Builder(
                    Icon.createWithResource(
                        context,
                        android.R.drawable.ic_menu_close_clear_cancel,
                    ),
                    "Отклонить",
                    declineIntent,
                ).build(),
            )
            builder.addAction(
                android.app.Notification.Action.Builder(
                    Icon.createWithResource(
                        context,
                        android.R.drawable.ic_menu_call,
                    ),
                    "Ответить",
                    answerIntent,
                ).build(),
            )
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            builder.setTimeoutAfter(remainingMillis)
        } else {
            @Suppress("DEPRECATION")
            builder
                .setPriority(android.app.Notification.PRIORITY_MAX)
                .setDefaults(android.app.Notification.DEFAULT_ALL)
        }

        context.getSystemService(NotificationManager::class.java)
            .notify(
                notificationTag(normalizedCallId),
                NOTIFICATION_ID,
                builder.build(),
            )

        Log.i(
            CHEENHUB_PUSH_LOG_TAG,
            "Incoming-call system notification shown; call_id=$normalizedCallId",
        )
    }

    fun clear(context: Context, callId: String) {
        val normalizedCallId = validUuid(callId) ?: return
        context.getSystemService(NotificationManager::class.java)
            .cancel(notificationTag(normalizedCallId), NOTIFICATION_ID)
        IncomingCallActivity.dismiss(normalizedCallId)
    }

    private fun callActionPendingIntent(
        context: Context,
        callId: String,
        action: String,
    ): PendingIntent {
        val requestCode = "$callId:$action".hashCode()
        val intent = Intent(context, MainActivity::class.java)
            .setAction(action)
            .putExtra(CHEENHUB_CALL_ID_EXTRA, callId)
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)

        return PendingIntent.getActivity(
            context,
            requestCode,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return

        val channel = NotificationChannel(
            CHANNEL_ID,
            "Личные звонки",
            NotificationManager.IMPORTANCE_HIGH,
        ).apply {
            description = "Уведомления о входящих личных звонках CheenHub"
            lockscreenVisibility = android.app.Notification.VISIBILITY_PUBLIC

            val attributes = AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                .build()

            setSound(
                android.provider.Settings.System.DEFAULT_RINGTONE_URI,
                attributes,
            )
            enableVibration(true)
        }

        context.getSystemService(NotificationManager::class.java)
            .createNotificationChannel(channel)
    }

    private fun validUuid(value: String): String? =
        runCatching { UUID.fromString(value).toString() }.getOrNull()

    private fun notificationTag(callId: String) = "cheenhub_call:$callId"
}


class IncomingCallActivity : Activity() {
    private var callId: String? = null
    private val timeoutHandler = Handler(android.os.Looper.getMainLooper())
    private var timeoutRunnable: Runnable? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        requestWindowFeature(android.view.Window.FEATURE_NO_TITLE)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(true)
            setTurnScreenOn(true)
        } else {
            @Suppress("DEPRECATION")
            window.addFlags(
                android.view.WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or
                    android.view.WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON,
            )
        }

        window.addFlags(
            android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON,
        )

        val normalizedCallId = intent
            ?.getStringExtra(CHEENHUB_CALL_ID_EXTRA)
            ?.let { value ->
                runCatching { UUID.fromString(value).toString() }.getOrNull()
            }

        val callerNickname = intent
            ?.getStringExtra(CHEENHUB_CALLER_NICKNAME_EXTRA)
            ?.trim()
            ?.takeIf(String::isNotEmpty)

        val expiresAtMillis =
            intent?.getLongExtra(CHEENHUB_CALL_EXPIRES_AT_EXTRA, 0L) ?: 0L

        if (
            normalizedCallId == null ||
            callerNickname == null ||
            expiresAtMillis <= System.currentTimeMillis()
        ) {
            finish()
            return
        }

        callId = normalizedCallId
        visibleActivity = java.lang.ref.WeakReference(this)

        buildIncomingCallUi(callerNickname)

        val remaining =
            (expiresAtMillis - System.currentTimeMillis()).coerceAtLeast(1L)

        timeoutRunnable = Runnable {
            CheenHubCallNotifications.clear(this, normalizedCallId)
            finish()
        }.also { runnable ->
            timeoutHandler.postDelayed(runnable, remaining)
        }

        Log.i(
            CHEENHUB_PUSH_LOG_TAG,
            "Full-screen incoming-call activity shown; call_id=$normalizedCallId",
        )
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)

        val nextCallId = intent
            .getStringExtra(CHEENHUB_CALL_ID_EXTRA)
            ?.let { value ->
                runCatching { UUID.fromString(value).toString() }.getOrNull()
            }

        if (nextCallId != callId) {
            recreate()
        }
    }

    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        // Входящий звонок должен закрываться только lifecycle-событием
        // либо явным действием пользователя.
    }

    override fun onDestroy() {
        timeoutRunnable?.let(timeoutHandler::removeCallbacks)
        timeoutRunnable = null

        if (visibleActivity?.get() === this) {
            visibleActivity = null
        }

        super.onDestroy()
    }

    private fun buildIncomingCallUi(callerNickname: String) {
        window.statusBarColor = android.graphics.Color.rgb(9, 9, 11)
        window.navigationBarColor = android.graphics.Color.rgb(9, 9, 11)

        val root = android.widget.LinearLayout(this).apply {
            orientation = android.widget.LinearLayout.VERTICAL
            gravity = android.view.Gravity.CENTER
            setPadding(dp(28), dp(48), dp(28), dp(48))
            setBackgroundColor(android.graphics.Color.rgb(9, 9, 11))
        }

        val status = android.widget.TextView(this).apply {
            text = "Входящий звонок"
            textSize = 15f
            gravity = android.view.Gravity.CENTER
            setTextColor(android.graphics.Color.rgb(147, 197, 253))
        }

        val avatar = android.widget.TextView(this).apply {
            text = callerNickname
                .trim()
                .firstOrNull()
                ?.uppercase()
                ?: "?"
            textSize = 38f
            gravity = android.view.Gravity.CENTER
            setTextColor(android.graphics.Color.WHITE)

            background = android.graphics.drawable.GradientDrawable().apply {
                shape = android.graphics.drawable.GradientDrawable.OVAL
                setColor(android.graphics.Color.rgb(39, 39, 42))
                setStroke(dp(1), android.graphics.Color.rgb(82, 82, 91))
            }

            layoutParams = android.widget.LinearLayout.LayoutParams(
                dp(112),
                dp(112),
            ).apply {
                topMargin = dp(34)
            }
        }

        val name = android.widget.TextView(this).apply {
            text = callerNickname
            textSize = 27f
            gravity = android.view.Gravity.CENTER
            setTextColor(android.graphics.Color.WHITE)

            layoutParams = android.widget.LinearLayout.LayoutParams(
                android.widget.LinearLayout.LayoutParams.MATCH_PARENT,
                android.widget.LinearLayout.LayoutParams.WRAP_CONTENT,
            ).apply {
                topMargin = dp(24)
            }
        }

        val subtitle = android.widget.TextView(this).apply {
            text = "Голосовой звонок • CheenHub"
            textSize = 14f
            gravity = android.view.Gravity.CENTER
            setTextColor(android.graphics.Color.rgb(161, 161, 170))

            layoutParams = android.widget.LinearLayout.LayoutParams(
                android.widget.LinearLayout.LayoutParams.MATCH_PARENT,
                android.widget.LinearLayout.LayoutParams.WRAP_CONTENT,
            ).apply {
                topMargin = dp(8)
            }
        }

        val spacer = android.view.View(this).apply {
            layoutParams = android.widget.LinearLayout.LayoutParams(
                1,
                0,
                1f,
            )
        }

        val actions = android.widget.LinearLayout(this).apply {
            orientation = android.widget.LinearLayout.HORIZONTAL
            gravity = android.view.Gravity.CENTER
        }

        val decline = callButton(
            text = "Отклонить",
            background = android.graphics.Color.rgb(220, 38, 38),
        ) {
            dispatchCallAction(CHEENHUB_DECLINE_DIRECT_CALL_ACTION)
        }

        val answer = callButton(
            text = "Ответить",
            background = android.graphics.Color.rgb(22, 163, 74),
        ) {
            dispatchCallAction(CHEENHUB_ANSWER_DIRECT_CALL_ACTION)
        }

        actions.addView(
            decline,
            android.widget.LinearLayout.LayoutParams(
                0,
                dp(58),
                1f,
            ).apply {
                marginEnd = dp(8)
            },
        )

        actions.addView(
            answer,
            android.widget.LinearLayout.LayoutParams(
                0,
                dp(58),
                1f,
            ).apply {
                marginStart = dp(8)
            },
        )

        root.addView(status)
        root.addView(avatar)
        root.addView(name)
        root.addView(subtitle)
        root.addView(spacer)
        root.addView(
            actions,
            android.widget.LinearLayout.LayoutParams(
                android.widget.LinearLayout.LayoutParams.MATCH_PARENT,
                android.widget.LinearLayout.LayoutParams.WRAP_CONTENT,
            ),
        )

        setContentView(root)
    }

    private fun callButton(
        text: String,
        background: Int,
        onClick: () -> Unit,
    ): android.widget.Button =
        android.widget.Button(this).apply {
            this.text = text
            textSize = 15f
            isAllCaps = false
            setTextColor(android.graphics.Color.WHITE)
            backgroundTintList =
                android.content.res.ColorStateList.valueOf(background)
            setOnClickListener { onClick() }
        }

    private fun dispatchCallAction(action: String) {
        val activeCallId = callId ?: return

        val mainIntent = Intent(this, MainActivity::class.java)
            .setAction(action)
            .putExtra(CHEENHUB_CALL_ID_EXTRA, activeCallId)
            .addFlags(
                Intent.FLAG_ACTIVITY_CLEAR_TOP or
                    Intent.FLAG_ACTIVITY_SINGLE_TOP,
            )

        startActivity(mainIntent)
        CheenHubCallNotifications.clear(this, activeCallId)
        finish()
    }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density).toInt()

    companion object {
        @Volatile
        private var visibleActivity:
            java.lang.ref.WeakReference<IncomingCallActivity>? = null

        fun dismiss(callId: String) {
            val activity = visibleActivity?.get() ?: return
            if (activity.callId != callId) return

            activity.runOnUiThread {
                if (!activity.isFinishing) {
                    activity.finish()
                }
            }
        }
    }
}


class DioxusForegroundService : Service() {
    private val activeKindCounts = linkedMapOf<String, Int>()
    private var voiceNotification: ActiveVoiceNotification? = null
    private var nextVoiceNotificationSessionId = 1L

    override fun onCreate() {
        super.onCreate()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                CHANNEL_ID,
                "Активные звонки и медиа",
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = "Управление активным голосовым подключением и медиа CheenHub"
            }
            getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_UPDATE_VOICE_NOTIFICATION -> {
                updateVoiceNotification(intent)
                if (activeKindCounts.isNotEmpty()) {
                    publishForeground()
                } else {
                    stopSelfResult(startId)
                }
                return START_NOT_STICKY
            }
            ACTION_TOGGLE_VOICE_MICROPHONE -> {
                dispatchVoiceNotificationAction(intent, VOICE_ACTION_TOGGLE_MICROPHONE)
                return START_NOT_STICKY
            }
            ACTION_LEAVE_VOICE -> {
                dispatchVoiceNotificationAction(intent, VOICE_ACTION_LEAVE)
                return START_NOT_STICKY
            }
        }

        val kind = intent?.getStringExtra(EXTRA_KIND) ?: return START_NOT_STICKY
        if (intent.action == ACTION_STOP) {
            val count = activeKindCounts[kind] ?: 0
            if (count <= 1) {
                activeKindCounts.remove(kind)
            } else {
                activeKindCounts[kind] = count - 1
            }
            if (activeKindCounts.isEmpty()) {
                Log.i(CHEENHUB_VOICE_LOG_TAG, "Foreground media ownership released")
                stopSelf()
            } else {
                publishForeground()
            }
            return START_NOT_STICKY
        }

        activeKindCounts[kind] = (activeKindCounts[kind] ?: 0) + 1
        publishForeground()
        Log.i(
            CHEENHUB_VOICE_LOG_TAG,
            "Foreground media ownership acquired; kind=$kind count=${activeKindCounts[kind]}",
        )
        return START_NOT_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun publishForeground() {
        val activeVoice = voiceNotification?.takeIf {
            activeKindCounts.containsKey(VOICE_PLAYBACK_KIND)
        }
        val notification = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            android.app.Notification.Builder(this, CHANNEL_ID)
        } else {
            @Suppress("DEPRECATION")
            android.app.Notification.Builder(this)
        }
        notification
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(activeVoice?.title() ?: "CheenHub")
            .setContentText(activeVoice?.microphoneText() ?: "Активная медиа-сессия")
            .setContentIntent(openAppPendingIntent())
            .setOngoing(true)
            .setOnlyAlertOnce(true)
        if (activeVoice != null) {
            notification.addAction(
                android.app.Notification.Action.Builder(
                    Icon.createWithResource(this, android.R.drawable.ic_btn_speak_now),
                    activeVoice.microphoneActionLabel(),
                    voiceActionPendingIntent(ACTION_TOGGLE_VOICE_MICROPHONE, activeVoice),
                ).build(),
            )
            notification.addAction(
                android.app.Notification.Action.Builder(
                    Icon.createWithResource(this, android.R.drawable.ic_menu_close_clear_cancel),
                    activeVoice.leaveActionLabel(),
                    voiceActionPendingIntent(ACTION_LEAVE_VOICE, activeVoice),
                ).build(),
            )
        }
        val builtNotification = notification.build()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(
                NOTIFICATION_ID,
                builtNotification,
                serviceTypes(activeKindCounts.keys),
            )
        } else {
            startForeground(NOTIFICATION_ID, builtNotification)
        }
    }

    private fun updateVoiceNotification(intent: Intent) {
        if (!intent.getBooleanExtra(EXTRA_VOICE_ACTIVE, false)) {
            if (voiceNotification != null) {
                nextVoiceNotificationSessionId += 1
                voiceNotification = null
                Log.i(CHEENHUB_VOICE_LOG_TAG, "Active voice notification cleared")
            }
            return
        }

        val targetKind = intent.getIntExtra(EXTRA_VOICE_TARGET_KIND, 0)
        val targetId = intent.getStringExtra(EXTRA_VOICE_TARGET_ID)?.takeIf { it.isNotBlank() }
        val targetName = intent.getStringExtra(EXTRA_VOICE_TARGET_NAME)?.trim()
        val microphoneState = intent.getIntExtra(EXTRA_VOICE_MICROPHONE_STATE, MICROPHONE_OFF)
        if (targetKind !in setOf(TARGET_SERVER_ROOM, TARGET_DIRECT_CALL) || targetId == null) {
            Log.w(
                CHEENHUB_VOICE_LOG_TAG,
                "Active voice notification update rejected; target_kind=$targetKind",
            )
            return
        }
        val previous = voiceNotification
        val sessionId = if (previous == null || previous.targetId != targetId) {
            nextVoiceNotificationSessionId++
            nextVoiceNotificationSessionId
        } else {
            previous.sessionId
        }
        voiceNotification = ActiveVoiceNotification(
            targetKind = targetKind,
            targetId = targetId,
            targetName = targetName?.takeIf { it.isNotBlank() }
                ?: if (targetKind == TARGET_DIRECT_CALL) "Собеседник" else "Голосовая комната",
            microphoneState = microphoneState.coerceIn(MICROPHONE_OFF, MICROPHONE_UNAVAILABLE),
            sessionId = sessionId,
        )
        Log.i(
            CHEENHUB_VOICE_LOG_TAG,
            "Active voice notification updated; target_kind=$targetKind microphone_state=$microphoneState",
        )
    }

    private fun dispatchVoiceNotificationAction(intent: Intent, action: Int) {
        val activeVoice = voiceNotification
        val expectedSessionId = intent.getLongExtra(EXTRA_VOICE_SESSION_ID, 0L)
        if (activeVoice == null || expectedSessionId != activeVoice.sessionId) {
            Log.w(
                CHEENHUB_VOICE_LOG_TAG,
                "Stale voice notification action ignored; action=$action",
            )
            return
        }
        runCatching { nativeOnCheenHubVoiceNotificationAction(action) }
            .onSuccess {
                Log.i(
                    CHEENHUB_VOICE_LOG_TAG,
                    "Voice notification action delivered; action=$action target_kind=${activeVoice.targetKind}",
                )
            }
            .onFailure { error ->
                Log.e(
                    CHEENHUB_VOICE_LOG_TAG,
                    "Voice notification action delivery failed; action=$action",
                    error,
                )
            }
    }

    private fun openAppPendingIntent(): PendingIntent {
        val intent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        return PendingIntent.getActivity(
            this,
            OPEN_APP_REQUEST_CODE,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun voiceActionPendingIntent(
        action: String,
        activeVoice: ActiveVoiceNotification,
    ): PendingIntent {
        val requestCode = activeVoice.sessionId.hashCode() xor action.hashCode()
        val intent = Intent(this, DioxusForegroundService::class.java)
            .setAction(action)
            .putExtra(EXTRA_VOICE_SESSION_ID, activeVoice.sessionId)
        return PendingIntent.getService(
            this,
            requestCode,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun serviceTypes(kinds: Set<String>): Int = kinds.fold(0) { types, kind ->
        types or when (kind) {
            "voicePlayback" -> ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
            "microphone" -> ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            "camera" -> ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
            "mediaProjection" -> ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
            else -> 0
        }
    }

    private external fun nativeOnCheenHubVoiceNotificationAction(action: Int)

    private data class ActiveVoiceNotification(
        val targetKind: Int,
        val targetId: String,
        val targetName: String,
        val microphoneState: Int,
        val sessionId: Long,
    ) {
        fun title(): String = if (targetKind == TARGET_DIRECT_CALL) {
            "Звонок с $targetName"
        } else {
            "Голосовая комната: $targetName"
        }

        fun microphoneText(): String = when (microphoneState) {
            MICROPHONE_STARTING -> "Микрофон включается…"
            MICROPHONE_LIVE -> "Микрофон включён"
            MICROPHONE_UNAVAILABLE -> "Микрофон недоступен"
            else -> "Микрофон выключен"
        }

        fun microphoneActionLabel(): String = when (microphoneState) {
            MICROPHONE_STARTING, MICROPHONE_LIVE -> "Выключить микрофон"
            else -> "Включить микрофон"
        }

        fun leaveActionLabel(): String = if (targetKind == TARGET_DIRECT_CALL) {
            "Завершить звонок"
        } else {
            "Выйти"
        }
    }

    companion object {
        const val ACTION_START = "ru.cheenhub.action.START_MEDIA_SERVICE"
        const val ACTION_STOP = "ru.cheenhub.action.STOP_MEDIA_SERVICE"
        const val ACTION_UPDATE_VOICE_NOTIFICATION =
            "ru.cheenhub.action.UPDATE_VOICE_NOTIFICATION"
        const val ACTION_TOGGLE_VOICE_MICROPHONE =
            "ru.cheenhub.action.TOGGLE_VOICE_MICROPHONE"
        const val ACTION_LEAVE_VOICE = "ru.cheenhub.action.LEAVE_VOICE"
        const val EXTRA_KIND = "kind"
        const val EXTRA_VOICE_ACTIVE = "voiceActive"
        const val EXTRA_VOICE_TARGET_KIND = "voiceTargetKind"
        const val EXTRA_VOICE_TARGET_ID = "voiceTargetId"
        const val EXTRA_VOICE_TARGET_NAME = "voiceTargetName"
        const val EXTRA_VOICE_MICROPHONE_STATE = "voiceMicrophoneState"
        const val EXTRA_VOICE_SESSION_ID = "voiceSessionId"
        private const val VOICE_PLAYBACK_KIND = "voicePlayback"
        private const val TARGET_SERVER_ROOM = 1
        private const val TARGET_DIRECT_CALL = 2
        private const val MICROPHONE_OFF = 0
        private const val MICROPHONE_STARTING = 1
        private const val MICROPHONE_LIVE = 2
        private const val MICROPHONE_UNAVAILABLE = 3
        private const val VOICE_ACTION_TOGGLE_MICROPHONE = 1
        private const val VOICE_ACTION_LEAVE = 2
        private const val OPEN_APP_REQUEST_CODE = 1001
        private const val CHANNEL_ID = "cheenhub_active_media"
        private const val NOTIFICATION_ID = 1001
    }
}
