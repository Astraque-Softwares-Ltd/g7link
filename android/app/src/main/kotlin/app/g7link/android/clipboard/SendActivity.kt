// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.clipboard

import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Process
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.annotation.StringRes
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.core.content.IntentCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.g7link.android.G7LinkApplication
import app.g7link.android.R
import app.g7link.android.core.Core
import app.g7link.android.core.Device
import app.g7link.android.core.openLinkOnPc
import app.g7link.android.core.remoteKey
import app.g7link.android.core.sendClipboard
import app.g7link.android.core.sendClipboardImage
import app.g7link.android.core.sendClipboardInBackground
import app.g7link.android.core.sendClipboardSensitive
import app.g7link.android.core.sendFiles
import app.g7link.android.core.startClipboardSend
import app.g7link.android.core.toastWhenSent
import app.g7link.android.files.OutgoingFiles
import app.g7link.android.ui.Preferences
import app.g7link.android.ui.theme.G7LinkTheme
import java.security.MessageDigest
import java.security.SecureRandom
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/**
 * Sends to the connected PCs: files or text shared from another app, or the
 * clipboard (from Home, the Quick Settings tile or the connection notification).
 * What's shared goes the moment it's shared; with several PCs online, the user
 * picks one first. File progress and the confirmation are notifications. The
 * clipboard first shows what was copied in a sheet, and goes from there.
 */
class SendActivity : ComponentActivity() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var sent = false
    /** The user picked the PC in G7 Link's own list, so a link opens there without asking again. */
    private var userShared = false
    /** Text or a link from another app: the user picks the PC first, even with only one. */
    private var askFirst = false
    /** The clipboard has been read for the sheet; it's read once, on the first focus. */
    private var clipRead = false
    private val clipSheet = mutableStateOf<ClipSheetState?>(null)
    private val clipClosing = mutableStateOf(false)
    /** A clipboard send still under way; says how it went in a toast if the sheet closes first. */
    private var clipSending: Deferred<Core.ClipSend>? = null
    private val pickFilesLauncher = registerForActivityResult(
        androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments(),
    ) { uris ->
        if (uris.isNullOrEmpty()) {
            finish()
        } else {
            sendFiles(uris, handoff = false)
        }
    }

    private sealed interface SharePayload {
        data class Files(val uris: List<Uri>, val handoff: Boolean) : SharePayload

        data class Link(val url: String, val text: String) : SharePayload

        data class Text(val text: String, val html: String?) : SharePayload
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val intent = intent ?: return finish()
        if (intent.action == ACTION_SEND_CLIPBOARD) {
            if (!isTrustedInternalCall(intent)) {
                finish()
                return
            }
            // The clipboard is read in onWindowFocusChanged: shown in the sheet first
            // when asked (Home), sent at once otherwise (tile, notification, widget).
            if (intent.getBooleanExtra(EXTRA_PREVIEW, false)) showClipboardSheet()
            return
        }
        if (intent.action == ACTION_SEND_FILES) {
            if (!isTrustedInternalCall(intent)) {
                finish()
                return
            }
            if (savedInstanceState == null) {
                pickFilesLauncher.launch(arrayOf("*/*"))
            }
            return
        }
        val payload = parseSharePayload(intent)
        if (payload == null) {
            val msg = if (intent.action == Intent.ACTION_SEND_MULTIPLE) {
                getString(R.string.transfer_nothing)
            } else {
                getString(R.string.clip_nothing_shared)
            }
            finishWith(msg)
            return
        }

        val share = intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE
        // Text and links from another app wait for the user to pick the PC here, even
        // the only one: nothing tells the share sheet apart from an app starting this
        // directly. Once picked here, the PC opens a link without asking again.
        askFirst = share && (payload is SharePayload.Text || payload is SharePayload.Link)
        dispatchImmediate(payload)
    }

    private fun isTrustedInternalCall(intent: Intent): Boolean {
        if (!isValidInternalToken(internalToken(this), intent.getStringExtra(EXTRA_INTERNAL_TOKEN))) {
            return false
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            val uid = launchedFromUid
            if (uid != Process.myUid() && uid != Process.SYSTEM_UID && !isSystemUid(uid)) {
                return false
            }
        }
        return true
    }

    private fun isSystemUid(uid: Int): Boolean {
        if (uid <= 0 || uid == Process.SYSTEM_UID) return true
        val pkgs = runCatching { packageManager.getPackagesForUid(uid) }.getOrNull().orEmpty()
        return pkgs.any { pkg ->
            val info = runCatching { packageManager.getApplicationInfo(pkg, 0) }.getOrNull()
            info != null && (info.flags and (ApplicationInfo.FLAG_SYSTEM or ApplicationInfo.FLAG_UPDATED_SYSTEM_APP)) != 0
        }
    }

    private fun grantedUrisInIntent(intent: Intent): Set<Uri> = buildSet {
        intent.data?.let { add(it) }
        val clip = intent.clipData
        if (clip != null) {
            for (i in 0 until clip.itemCount) {
                clip.getItemAt(i)?.uri?.let { add(it) }
            }
        }
    }

    /**
     * Only streams the sharing app granted us (Android adds the grant and the
     * ClipData for every shared stream), and never from providers holding
     * messages, contacts or settings, or our own: so another app can't make
     * us send what it couldn't read itself. No check of the sharer's own
     * access: MediaProvider enforces that inside, so Android can't answer it
     * for a gallery sharing its photos, and refusing those would break the
     * share sheet.
     */
    private fun allowedIncomingStreams(intent: Intent, raw: List<Uri>): List<Uri> {
        val hasGrantFlag = (intent.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION) != 0
        return filterGrantedStreamUris(
            hasReadGrantFlag = hasGrantFlag,
            streams = raw,
            clipUris = grantedUrisInIntent(intent),
            schemeOf = { it.scheme },
            authorityOf = { it.authority },
            appPackage = packageName,
        )
    }

    private fun parseSharePayload(intent: Intent): SharePayload? = when (intent.action) {
        Intent.ACTION_VIEW -> {
            val uri = intent.data
            if (uri != null && uri.scheme?.lowercase() == "geo") {
                val geo = uri.toString()
                SharePayload.Link(url = geo, text = geo)
            } else {
                null
            }
        }
        Intent.ACTION_SEND -> {
            val stream = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
            val validStreams = if (stream != null) allowedIncomingStreams(intent, listOf(stream)) else emptyList()
            val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
            val html = intent.getStringExtra(Intent.EXTRA_HTML_TEXT)?.takeIf(String::isNotBlank)
            val link = text?.let(::handoffUrl)
            when {
                validStreams.isNotEmpty() -> SharePayload.Files(uris = validStreams, handoff = true)
                stream != null -> null
                !text.isNullOrBlank() && link != null -> SharePayload.Link(url = link, text = text)
                !text.isNullOrBlank() -> SharePayload.Text(text = text, html = html)
                else -> null
            }
        }
        Intent.ACTION_SEND_MULTIPLE -> {
            val streams = IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
            val validStreams = if (streams.isNullOrEmpty()) emptyList() else allowedIncomingStreams(intent, streams)
            if (validStreams.isEmpty()) {
                null
            } else {
                SharePayload.Files(uris = validStreams, handoff = false)
            }
        }
        else -> null
    }

    private fun dispatchImmediate(payload: SharePayload) {
        when (payload) {
            is SharePayload.Files -> sendFiles(payload.uris, payload.handoff)
            is SharePayload.Link -> sendLink(payload.url, payload.text)
            is SharePayload.Text -> send(payload.text, payload.html)
        }
    }

    private fun targetPcId(): String? {
        val explicit = intent?.getStringExtra(EXTRA_PC_ID)?.takeIf { it.isNotBlank() }
        if (explicit != null) return explicit
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val shortcutId = intent?.getStringExtra(Intent.EXTRA_SHORTCUT_ID)
            DirectShareTargets.pcIdFromShortcutId(shortcutId)?.let { return it }
        }
        return null
    }

    /** Files go to one PC: the connected one, or the one the user picks (queueing if offline). */
    private fun sendFiles(uris: List<Uri>, handoff: Boolean = false) {
        sent = true
        val core = (application as G7LinkApplication).core
        val chosen = targetPcId()?.let { core.state.value.device(it) }
        if (chosen != null) {
            sendFilesTo(chosen, uris, handoff)
            return
        }
        val allPcs = core.state.value.devices
        val pcs = allPcs.filter { it.online }.ifEmpty { allPcs }
        when (pcs.size) {
            0 -> finishWith(getString(R.string.clip_no_pc))
            1 -> sendFilesTo(pcs[0], uris, handoff)
            else -> AlertDialog.Builder(this)
                .setTitle(R.string.transfer_pick_pc)
                .setItems(pcs.map { it.name }.toTypedArray()) { _, which -> sendFilesTo(pcs[which], uris, handoff) }
                .setOnCancelListener { finish() }
                .show()
        }
    }

    /**
     * Starts the transfer and closes. A connected PC's progress and the
     * confirmation show as notifications; an offline one queues, and says so.
     */
    private fun sendFilesTo(pc: Device, uris: List<Uri>, handoff: Boolean) {
        (application as G7LinkApplication).core.sendFiles(pc.id, uris, handoff)
        if (pc.online) finish() else finishWith(getString(R.string.send_queue_offline_toast, pc.name))
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        val currentIntent = intent ?: return
        if (!hasFocus || sent || currentIntent.action != ACTION_SEND_CLIPBOARD) return
        if (!isTrustedInternalCall(currentIntent)) {
            finish()
            return
        }
        if (clipRead) return
        clipRead = true
        if (!currentIntent.getBooleanExtra(EXTRA_PREVIEW, false)) {
            sendClipboardNow()
            return
        }
        val copiedAt = PhoneClipboard.copiedAt(this)
        clipSheet.value = when (val clip = PhoneClipboard.read(this)) {
            is PhoneClipboard.Read.Text -> ClipSheetState.Preview(
                CopiedClip.Text(clip.text, clip.html, link = webLink(clip.text) != null),
                copiedAt,
            )
            is PhoneClipboard.Read.Image -> ClipSheetState.Preview(CopiedClip.Image(clip.uri), copiedAt)
            is PhoneClipboard.Read.Sensitive -> ClipSheetState.Preview(CopiedClip.Hidden(clip.text), copiedAt)
            PhoneClipboard.Read.Private -> ClipSheetState.Note(getString(R.string.clip_private), isPrivate = true)
            PhoneClipboard.Read.Empty -> ClipSheetState.Empty
        }
    }

    /** Sends the clipboard without a sheet, as the tile, notification and widget always have. */
    private fun sendClipboardNow() {
        val pcId = targetPcId()
        when (val clip = PhoneClipboard.read(this)) {
            is PhoneClipboard.Read.Text -> send(clip.text, clip.html)
            is PhoneClipboard.Read.Image -> sendInBackground { sendClipboardImage(clip.uri, pcId) }
            is PhoneClipboard.Read.Sensitive -> sendInBackground { sendClipboardSensitive(clip.text, pcId) }
            PhoneClipboard.Read.Private -> finishWith(getString(R.string.clip_private))
            PhoneClipboard.Read.Empty -> finishWith(getString(R.string.clip_sheet_nothing_title))
        }
    }

    /** The Send clipboard sheet, once the clipboard is read; the activity closes with it. */
    private fun showClipboardSheet() {
        val core = (application as G7LinkApplication).core
        val preferences = Preferences(this)
        val pcId = targetPcId()
        setContent {
            val appearance by preferences.appearance.collectAsStateWithLifecycle()
            val state by core.state.collectAsStateWithLifecycle()
            val sheet by clipSheet
            val closing by clipClosing
            G7LinkTheme(appearance = appearance) {
                sheet?.let { current ->
                    ClipboardSheet(
                        state = current,
                        devices = state.devices,
                        pcId = pcId,
                        closing = closing,
                        onSend = ::sendCopied,
                        onPaste = ::pasteCopied,
                        onClose = { clipClosing.value = true },
                        onClosed = ::finish,
                    )
                }
            }
        }
    }

    /**
     * Sends what the sheet shows, where the clipboard always went: the chosen PC, or
     * every connected one (an offline one queues it, but never a password). The sheet
     * then says how it went.
     */
    private fun sendCopied() {
        val preview = clipSheet.value as? ClipSheetState.Preview ?: return
        if (preview.sending) return
        val core = (application as G7LinkApplication).core
        val pcId = targetPcId()
        val clip = preview.clip
        val sending = core.startClipboardSend {
            when (clip) {
                is CopiedClip.Text -> sendClipboard(clip.text, pcId, clip.html)
                is CopiedClip.Image -> sendClipboardImage(clip.uri, pcId)
                is CopiedClip.Hidden -> sendClipboardSensitive(clip.text, pcId)
            }
        }
        clipSending = sending
        clipSheet.value = preview.copy(sending = true)
        scope.launch {
            val result = sending.await()
            clipSending = null
            clipSheet.value = when (result) {
                // Done, with nothing more to do here: a toast says so and the sheet goes.
                is Core.ClipSend.Sent -> if (canPasteOn(result.pcIds)) {
                    ClipSheetState.Sent(clip, result.pcIds)
                } else {
                    finishWith(sentMessage(result.pcIds))
                    return@launch
                }
                is Core.ClipSend.Queued -> {
                    finishWith(result.message)
                    return@launch
                }
                is Core.ClipSend.Failed ->
                    ClipSheetState.Note(result.message.ifBlank { getString(R.string.error_generic) })
            }
        }
    }

    /** Whether the one PC [pcIds] names takes this phone's keys, so the sheet offers Paste there. */
    private fun canPasteOn(pcIds: List<String>): Boolean {
        val pc = pcIds.singleOrNull()?.let { (application as G7LinkApplication).core.state.value.device(it) }
        return pc != null && pc.online && !pc.isAndroid && pc.has("input.remote")
    }

    /** "On guchu's clipboard", or the names of the devices it went to. */
    private fun sentMessage(pcIds: List<String>): String {
        val state = (application as G7LinkApplication).core.state.value
        val sentTo = pcIds.mapNotNull { state.device(it) }
        val single = sentTo.singleOrNull()
        return if (single != null) {
            getString(R.string.clip_sheet_on_clipboard, single.name)
        } else {
            getString(R.string.clip_sent_to, sentTo.joinToString { it.name }.ifEmpty { getString(R.string.your_pc) })
        }
    }

    /** Presses Paste on the PC it went to, as the remote's Paste key does; closes once it's pressed. */
    private fun pasteCopied() {
        val sent = clipSheet.value as? ClipSheetState.Sent ?: return
        val pcId = sent.pcIds.singleOrNull() ?: return
        if (sent.pasting) return
        clipSheet.value = sent.copy(pasting = true, pasteProblem = null)
        val core = (application as G7LinkApplication).core
        core.remoteKey(pcId, "paste", emptyList()) { access ->
            runOnUiThread { onPasteDone(core, pcId, access) }
        }
    }

    private fun onPasteDone(core: Core, pcId: String, access: Core.RemoteAccess) {
        val sent = clipSheet.value as? ClipSheetState.Sent ?: return
        if (access == Core.RemoteAccess.Allowed) {
            clipClosing.value = true
            return
        }
        val name = core.state.value.nameOf(pcId)?.takeIf { it.isNotBlank() } ?: getString(R.string.your_pc)
        val problem = when (access) {
            Core.RemoteAccess.Denied -> getString(R.string.remote_denied_text, name)
            Core.RemoteAccess.Unsupported -> getString(R.string.remote_unsupported_text, name)
            else -> getString(R.string.error_not_connected)
        }
        clipSheet.value = sent.copy(pasting = false, pasteProblem = problem)
    }

    /**
     * A shared link, video with timestamp, or map location opens on the PC
     * (the one that takes links; the user picks when there are several).
     * With no such PC, it goes to the clipboard like other text.
     */
    private fun sendLink(url: String, text: String) {
        sent = true
        val core = (application as G7LinkApplication).core
        val chosenPcId = targetPcId()
        val open = { pc: Device -> scope.launch { finishWith(core.openLinkOnPc(pc.id, url, userShared)) }.let {} }
        if (chosenPcId != null) {
            val pc = core.state.value.device(chosenPcId)
            if (pc != null) {
                if (!pc.online || pc.has("device.links_to_pc")) {
                    pickPc(R.string.link_pick_pc, listOf(pc), open)
                } else {
                    send(text)
                }
                return
            }
        }
        val onlineLinkPcs = core.state.value.devices.filter { it.online && it.has("device.links_to_pc") }
        val pcs = onlineLinkPcs.ifEmpty {
            if (core.state.value.devices.none { it.online }) core.state.value.devices else emptyList()
        }
        if (pcs.isEmpty()) send(text) else pickPc(R.string.link_pick_pc, pcs, open)
    }

    /**
     * Goes on with the PC: at once when there's one, or once the user picks one
     * of several. For something another app sent here directly ([askFirst]),
     * the user picks even the only one, so nothing goes without them.
     */
    private fun pickPc(@StringRes title: Int, pcs: List<Device>, then: (Device) -> Unit) {
        if (pcs.size == 1 && !askFirst) return then(pcs[0])
        AlertDialog.Builder(this)
            .setTitle(title)
            .setItems(pcs.map { it.name }.toTypedArray()) { _, which ->
                // Picked here, in G7 Link: the user's own choice.
                userShared = true
                then(pcs[which])
            }
            .setOnCancelListener { finish() }
            .show()
    }

    private fun send(text: String, html: String? = null) {
        val core = (application as G7LinkApplication).core
        val pcs = core.state.value.devices.let { all -> all.filter { it.online }.ifEmpty { all } }
        if (askFirst && pcs.isNotEmpty()) {
            pickPc(R.string.transfer_pick_pc, pcs) { pc -> sendInBackground { sendClipboard(text, pc.id, html) } }
            return
        }
        val pcId = targetPcId()
        sendInBackground { sendClipboard(text, pcId, html) }
    }

    /** Hands the send to the app and closes at once; the outcome shows as a toast when the PC answers. */
    private fun sendInBackground(send: suspend Core.() -> Core.ClipSend) {
        (application as G7LinkApplication).core.sendClipboardInBackground(send)
        finishWith(getString(R.string.sending_clipboard))
    }

    private fun finishWith(message: String) {
        sent = true
        Toast.makeText(applicationContext, message, Toast.LENGTH_SHORT).show()
        finish()
    }

    override fun onDestroy() {
        clipSending?.takeIf { !it.isCompleted }?.let { (application as G7LinkApplication).core.toastWhenSent(it) }
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        /** The text as a web link, if it's one (apps often share "Title https://…"). */
        fun webLink(text: String): String? {
            val words = text.trim().split(Regex("\\s+"))
            val link = words.lastOrNull() ?: return null
            val lower = link.lowercase()
            val web = (lower.startsWith("https://") || lower.startsWith("http://")) && link.length in 9..4096
            // Only when the link is the point: alone, or after a short title.
            return link.takeIf { web && words.size <= 12 }
        }

        /**
         * Extracts a Handoff URL (web link, YouTube/video URL with timestamp,
         * `geo:` map URI, or street address converted to `geo:`) from shared text.
         */
        fun handoffUrl(text: String): String? {
            app.g7link.core.extractHandoffLink(text)?.let { return it.url }
            val suggestion = app.g7link.core.classifyClip(text)
            if (suggestion?.kind == app.g7link.core.ClipKind.STREET_ADDRESS) {
                return "geo:0,0?q=${Uri.encode(text.trim())}"
            }
            return webLink(text)
        }

        /** The system share sheet and app picker, by package (in Android, or the IntentResolver module). */
        private val SHARE_SHEETS = setOf("android", "com.android.intentresolver", "com.google.android.intentresolver")

        internal fun isShareSheet(pkg: String?): Boolean = pkg != null && pkg in SHARE_SHEETS

        const val ACTION_SEND_CLIPBOARD = "app.g7link.action.SEND_CLIPBOARD"
        private const val EXTRA_PREVIEW = "app.g7link.extra.CLIPBOARD_PREVIEW"
        const val ACTION_SEND_FILES = "app.g7link.action.SEND_FILES"
        const val EXTRA_PC_ID = "app.g7link.extra.PC_ID"
        private const val EXTRA_INTERNAL_TOKEN = "app.g7link.extra.INTERNAL_TOKEN"
        private const val PREFS_INTERNAL = "send_activity_internal"
        private const val KEY_TOKEN = "token"

        internal fun isValidInternalToken(expected: String, given: String?): Boolean {
            if (expected.isEmpty() || given.isNullOrEmpty()) return false
            return MessageDigest.isEqual(
                expected.toByteArray(Charsets.UTF_8),
                given.toByteArray(Charsets.UTF_8),
            )
        }

        internal fun <U> filterGrantedStreamUris(
            hasReadGrantFlag: Boolean,
            streams: List<U>,
            clipUris: Set<U>,
            schemeOf: (U) -> String?,
            authorityOf: (U) -> String?,
            appPackage: String,
        ): List<U> {
            if (!hasReadGrantFlag) return emptyList()
            return streams.filter { u ->
                u in clipUris && OutgoingFiles.isAllowedShareUri(schemeOf(u), authorityOf(u), appPackage)
            }
        }

        @Synchronized
        private fun internalToken(context: Context): String {
            val prefs = context.applicationContext.getSharedPreferences(PREFS_INTERNAL, Context.MODE_PRIVATE)
            val existing = prefs.getString(KEY_TOKEN, null)
            if (!existing.isNullOrEmpty()) return existing
            val bytes = ByteArray(24)
            SecureRandom().nextBytes(bytes)
            val generated = bytes.joinToString("") { "%02x".format(it) }
            prefs.edit().putString(KEY_TOKEN, generated).commit()
            return generated
        }

        /** [preview]: show what's on the clipboard first (Home's row); else send at once. */
        fun sendClipboardIntent(context: Context, pcId: String? = null, preview: Boolean = false): Intent =
            Intent(context, SendActivity::class.java)
                .setAction(ACTION_SEND_CLIPBOARD)
                .putExtra(EXTRA_INTERNAL_TOKEN, internalToken(context))
                .putExtra(EXTRA_PREVIEW, preview)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION)
                .apply {
                    if (!pcId.isNullOrEmpty()) putExtra(EXTRA_PC_ID, pcId)
                }

        fun sendFilesIntent(context: Context, pcId: String? = null): Intent =
            Intent(context, SendActivity::class.java)
                .setAction(ACTION_SEND_FILES)
                .putExtra(EXTRA_INTERNAL_TOKEN, internalToken(context))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION)
                .apply {
                    if (!pcId.isNullOrEmpty()) putExtra(EXTRA_PC_ID, pcId)
                }
    }
}
