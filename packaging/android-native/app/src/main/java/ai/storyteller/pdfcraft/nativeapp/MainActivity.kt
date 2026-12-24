package ai.storyteller.pdfcraft.nativeapp

import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContract
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import com.google.androidgamesdk.GameActivity
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Hosts the native PdfCraft UI (Rust, egui; `apps/pdfcraft-android`) in a GameActivity.
 *
 * - The system-bar and keyboard insets are padding on the content view, so the native surface is
 *   laid out above the status bar, the navigation bar and the soft keyboard.
 * - Text input goes through [ImeView], a 1x1 focusable view with its own InputConnection.
 * - Files: PdfCraft works on paths, Android on content URIs. A picked or received document is
 *   copied into the app's cache (`docs/<n>/<name>`) and Rust links the copy to its URI. When
 *   PdfCraft saves the copy, Rust asks for a `write` and the copy goes back to the document.
 */
class MainActivity : GameActivity() {
    private val handler = Handler(Looper.getMainLooper())
    private lateinit var imeView: ImeView
    private var keyboardShown = false
    private var gpuDialogShown = false

    private companion object {
        /**
         * Whether an activity in this process has started the native UI loop. The loop (eframe) can run only
         * once per process, so a second activity (the system recreates MainActivity for a change it cannot be
         * told to handle itself, such as a resource overlay or a theme colour change) hands over to
         * [RestartActivity], which ends this process and starts a fresh one.
         */
        @Volatile
        var nativeStarted = false

        /** Copies in the cache older than this are removed at start-up (their links to the documents are gone). */
        const val CACHE_KEEP_MS = 7L * 24 * 60 * 60 * 1000

        /** A second Back within this time leaves the app (the first one is Escape for PdfCraft). */
        const val DOUBLE_BACK_MS = 1500L
    }

    /** This instance is the second one in the process: it only hands over to [RestartActivity] and finishes. */
    private var restarting = false
    private var lastBack = 0L

    /** Copies saved files back to their documents, one at a time and off the main thread. */
    private val writer = Executors.newSingleThreadExecutor()

    // ---------------------------------------------------------------------------------------
    // Requests from Rust (bridge.rs), one picker at a time

    private val requests = ArrayDeque<String>()
    private var pickerBusy = false
    private var pickId = 0L
    private var saveName = ""

    private val poll = object : Runnable {
        override fun run() {
            if (!gpuDialogShown && nativeGpuFailed()) {
                // The native side could not set up the GPU (see gpu_setup in android.rs). Say so instead of a blank screen.
                gpuDialogShown = true
                AlertDialog.Builder(this@MainActivity)
                    .setMessage("This phone's graphics driver isn't supported (GPU init failed). Please report this.")
                    .setCancelable(false)
                    .setPositiveButton("Close") { _, _ ->
                        finishAndRemoveTask()
                        handler.postDelayed({ android.os.Process.killProcess(android.os.Process.myPid()) }, 300)
                    }
                    .show()
            }
            while (true) {
                val line = nativeTakeRequest()
                if (line.isNullOrEmpty()) break
                requests.add(line)
            }
            nextRequest()
            nativeTakeClip()?.takeIf { it.isNotEmpty() }?.let { clipboard.setPrimaryClip(ClipData.newPlainText("PdfCraft", it.substring(1))) }
            val want = nativeWantsKeyboard()
            if (want != keyboardShown) {
                keyboardShown = want
                if (want) showKeyboard() else hideKeyboard()
            } else if (want && !imeView.isFocused) {
                // A tap on the game surface takes focus from ImeView: take it back only.
                imeView.requestFocus()
            }
            handler.postDelayed(this, 150)
        }
    }

    private class OpenDocs : ActivityResultContract<Pair<Boolean, Array<String>>, List<Uri>>() {
        override fun createIntent(context: Context, input: Pair<Boolean, Array<String>>) =
            Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                .setType(if (input.second.size == 1) input.second[0] else "*/*")
                .putExtra(Intent.EXTRA_MIME_TYPES, input.second)
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, input.first)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)

        override fun parseResult(resultCode: Int, intent: Intent?): List<Uri> {
            if (resultCode != RESULT_OK || intent == null) return emptyList()
            val clip = intent.clipData
            if (clip != null) return (0 until clip.itemCount).map { clip.getItemAt(it).uri }
            return listOfNotNull(intent.data)
        }
    }

    private class CreateDoc : ActivityResultContract<Pair<String, String>, Uri?>() {
        override fun createIntent(context: Context, input: Pair<String, String>) =
            Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType(input.second).putExtra(Intent.EXTRA_TITLE, input.first)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)

        override fun parseResult(resultCode: Int, intent: Intent?): Uri? = if (resultCode == RESULT_OK) intent?.data else null
    }

    private val openDocs = registerForActivityResult(OpenDocs()) { uris ->
        val paths = ArrayList<String>()
        val kept = ArrayList<String>()
        for (uri in uris) {
            try {
                keepAccess(uri)
                paths.add(copyIn(uri).path)
                kept.add(uri.toString())
            } catch (e: Exception) {
                android.util.Log.w("pdfcraft", "open failed: $e")
                android.widget.Toast.makeText(this, "Couldn't open ${displayName(uri)}: ${e.message ?: e}", android.widget.Toast.LENGTH_LONG).show()
            }
        }
        nativePicked(pickId, paths.joinToString("\n"), kept.joinToString("\n"), false)
        pickerBusy = false
        nextRequest()
    }

    private val createDoc = registerForActivityResult(CreateDoc()) { uri ->
        if (uri == null) {
            nativePicked(pickId, "", "", false)
        } else {
            keepAccess(uri)
            // PdfCraft writes this path; Rust copies it to the new document once it is written.
            val name = displayName(uri).ifEmpty { saveName }
            nativePicked(pickId, File(newDocDir(), name).path, uri.toString(), true)
        }
        pickerBusy = false
        nextRequest()
    }

    private fun nextRequest() {
        if (pickerBusy) return
        val line = requests.removeFirstOrNull() ?: return
        val f = line.split('\t')
        when (f[0]) {
            "write" -> {
                writeBack(Uri.parse(f[1]), File(f[2]))
                nextRequest()
            }
            "open" -> {
                pickerBusy = true
                pickId = f[1].toLong()
                openDocs.launch(Pair(f[2] == "1", f[3].split(',').toTypedArray()))
            }
            "save" -> {
                pickerBusy = true
                pickId = f[1].toLong()
                saveName = f[2]
                createDoc.launch(Pair(f[2], f[3]))
            }
            else -> nextRequest()
        }
    }

    /** Copies a saved local file back to its document, off the main thread. */
    private fun writeBack(uri: Uri, src: File) {
        writer.execute { doWriteBack(uri, src) }
    }

    /**
     * Takes a snapshot of the saved file first, so a change made while it is copied cannot tear the copy, then
     * writes the snapshot over the document and checks that every byte arrived. Rust is told how it went: a
     * failure is tried again a few times, and only a final failure is shown to the person.
     */
    private fun doWriteBack(uri: Uri, src: File) {
        val snapshot = File(cacheDir, "write-${System.nanoTime()}.tmp")
        var failure: Exception? = null
        try {
            src.inputStream().use { input -> snapshot.outputStream().use { input.copyTo(it) } }
            val out = contentResolver.openOutputStream(uri, "wt") ?: throw java.io.FileNotFoundException(uri.toString())
            val copied = out.use { o -> snapshot.inputStream().use { it.copyTo(o) }.also { o.flush() } }
            if (copied != snapshot.length()) throw java.io.IOException("only $copied of ${snapshot.length()} bytes were written")
        } catch (e: Exception) {
            failure = e
        } finally {
            snapshot.delete()
        }
        val err = failure
        val retry = nativeWriteDone(uri.toString(), err == null)
        if (err != null) {
            android.util.Log.w("pdfcraft", "write back to $uri failed: $err")
            if (!retry) runOnUiThread {
                android.widget.Toast.makeText(this, "Couldn't save to ${displayName(uri)}: ${err.message ?: err}. Use Save As.", android.widget.Toast.LENGTH_LONG).show()
            }
        }
    }

    /** Waits (briefly) for the queued write-backs, so they end before the app is sent away. */
    private fun flushWrites() {
        try {
            writer.submit {}.get(5, TimeUnit.SECONDS)
        } catch (e: Exception) {
            android.util.Log.w("pdfcraft", "write backs still running: $e")
        }
    }

    /** Removes cached copies and temporary files left by earlier runs: their links to the documents are gone. */
    private fun cleanCache() {
        val old = System.currentTimeMillis() - CACHE_KEEP_MS
        File(cacheDir, "docs").listFiles()?.filter { it.lastModified() < old }?.forEach { it.deleteRecursively() }
        cacheDir.listFiles { f -> f.name.startsWith("write-") && f.name.endsWith(".tmp") }?.forEach { it.delete() }
    }

    /** A new folder for one document under the cache, so the copy keeps its own name. */
    private fun newDocDir(): File = File(cacheDir, "docs/${System.nanoTime()}").apply { mkdirs() }

    /** Copies the document at [uri] into the cache, under its display name. */
    private fun copyIn(uri: Uri): File {
        val dest = File(newDocDir(), displayName(uri).ifEmpty { "document.pdf" })
        contentResolver.openInputStream(uri)?.use { input -> dest.outputStream().use { input.copyTo(it) } }
            ?: throw java.io.FileNotFoundException(uri.toString())
        return dest
    }

    /** Keep read and write access to a picked document after a restart, if the provider allows it. */
    private fun keepAccess(uri: Uri) {
        if (uri.scheme != "content") return
        try {
            contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        } catch (e: SecurityException) {
            try {
                contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            } catch (e2: SecurityException) {
                // Not persistable: the access lasts while the app runs.
            }
        }
    }

    /** The provider's display name for [uri] (path separators removed), or its last path segment. */
    private fun displayName(uri: Uri): String {
        val name = try {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        } catch (e: Exception) {
            null
        }
        return (name ?: uri.lastPathSegment ?: "").substringAfterLast('/').replace('\u0000', '_')
    }

    // ---------------------------------------------------------------------------------------
    // Lifecycle

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (nativeStarted) {
            // Recreated in a process whose UI loop already ran: restart the app. The old instance copied saved
            // files back in onDestroy. The helper runs in its own process, so it outlives this one.
            restarting = true
            startActivity(Intent(this, RestartActivity::class.java).putExtra("pid", android.os.Process.myPid()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            finish()
            return
        }
        nativeStarted = true
        cleanCache()
        val content = findViewById<View>(android.R.id.content)
        ViewCompat.setOnApplyWindowInsetsListener(content) { v, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime())
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            // The native side gets touch positions in window pixels, not relative to the padded surface.
            nativeSetInsets(bars.left, bars.top)
            WindowInsetsCompat.CONSUMED
        }
        imeView = ImeView()
        (content as FrameLayout).addView(imeView, FrameLayout.LayoutParams(1, 1))
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() = back()
        })
        clipboard.addPrimaryClipChangedListener(clipListener)
        reportNight(resources.configuration)
        nativeSetDensity(resources.configuration.densityDpi)
        handler.post(poll)
        // A restored instance (process death) must not reopen the document it was launched with.
        // A launch from Recents hands over the intent that first started the task: that document was opened already.
        val fromHistory = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        if (savedInstanceState == null && !fromHistory) handleIntent(intent)
    }

    // singleTask: a document opened from another app while PdfCraft runs arrives here.
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIntent(intent)
    }

    /** Open with (VIEW, EDIT) and Share (SEND): a document another app sent. */
    private fun handleIntent(intent: Intent) {
        val uri = when (intent.action) {
            Intent.ACTION_VIEW, Intent.ACTION_EDIT -> intent.data
            Intent.ACTION_SEND -> streamExtra(intent)
            else -> null
        } ?: return
        try {
            keepAccess(uri)
            nativeIncoming(copyIn(uri).path, if (uri.scheme == "content") uri.toString() else "")
        } catch (e: Exception) {
            android.widget.Toast.makeText(this, "Couldn't open ${displayName(uri)}: ${e.message ?: e}", android.widget.Toast.LENGTH_LONG).show()
        }
    }

    @Suppress("DEPRECATION") // minSdk 29: getParcelableExtra(String) is the form that works on every supported API.
    private fun streamExtra(intent: Intent): Uri? = intent.getParcelableExtra(Intent.EXTRA_STREAM)

    /**
     * Back: Escape for PdfCraft (it closes the open dialog, menu or panel). With the keyboard up,
     * Android hides the keyboard first.
     */
    private fun back() {
        nativeIme(4, "", KeyEvent.KEYCODE_ESCAPE, 0)
        // PdfCraft cannot say whether Escape closed something, so a second Back soon after leaves the app
        // (to the background: the process and the open document stay).
        val now = android.os.SystemClock.uptimeMillis()
        if (now - lastBack < DOUBLE_BACK_MS) {
            lastBack = 0L
            moveTaskToBack(true)
        } else {
            lastBack = now
        }
    }

    // GameActivity passes key events to the native side before the back dispatcher sees them.
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.keyCode == KeyEvent.KEYCODE_BACK) {
            if (event.action == KeyEvent.ACTION_UP) back()
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    private val clipboard by lazy { getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager }
    private val clipListener = ClipboardManager.OnPrimaryClipChangedListener { readClip() }

    /** Hand the system clip's text to Rust, which Paste reads. Android only lets the focused app read it. */
    private fun readClip() {
        val text = clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString() ?: return
        nativeClip(text)
    }

    // configChanges includes uiMode and density, so these arrive here instead of recreating the activity.
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        reportNight(newConfig)
        nativeSetDensity(newConfig.densityDpi)
    }

    private fun reportNight(c: Configuration) {
        val night = c.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
        window.decorView.setBackgroundColor(if (night) Color.rgb(18, 19, 23) else Color.rgb(250, 250, 250))
        WindowCompat.getInsetsController(window, window.decorView).run {
            isAppearanceLightStatusBars = !night
            isAppearanceLightNavigationBars = !night
        }
        nativeSetNight(night)
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!restarting && hasFocus) readClip()
    }

    // Android may stop a backgrounded process without warning: copy saved files back now.
    override fun onPause() {
        super.onPause()
        if (!restarting) syncNow()
    }

    override fun onStop() {
        super.onStop()
        if (!restarting) syncNow()
    }

    /** Queues the write-backs of files saved since the last look, and waits for them to end. */
    private fun syncNow() {
        nativeSyncSaved()
        while (true) {
            val line = nativeTakeRequest()
            if (line.isNullOrEmpty()) break
            requests.add(line)
        }
        nextRequest()
        flushWrites()
    }

    override fun onDestroy() {
        if (restarting) {
            // Nothing was set up in this instance; RestartActivity ends the process.
            super.onDestroy()
            return
        }
        syncNow()
        // The UI loop ends with the activity and cannot start twice in one process. When the activity is
        // finishing, end the process so the next launch is a cold start. When the system is only recreating
        // it, keep the process: the new instance's onCreate hands over to RestartActivity. The kill runs on its
        // own thread: super.onDestroy() can wait on the native loop.
        if (isFinishing) Thread { android.os.Process.killProcess(android.os.Process.myPid()) }.start()
        clipboard.removePrimaryClipChangedListener(clipListener)
        handler.removeCallbacks(poll)
        writer.shutdown()
        super.onDestroy()
    }

    private fun showKeyboard() {
        imeView.requestFocus()
        val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        imm.restartInput(imeView)
        imm.showSoftInput(imeView, 0)
    }

    private fun hideKeyboard() {
        val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        imm.hideSoftInputFromWindow(imeView.windowToken, 0)
    }

    // ---------------------------------------------------------------------------------------
    // Rust (apps/pdfcraft-android/src/android.rs)

    /** kind 0 commit, 1 composing text, 2 finish composing, 3 delete surrounding (a before, b after), 4 key (a = KeyEvent code). */
    private external fun nativeIme(kind: Int, text: String, a: Int, b: Int)
    private external fun nativeWantsKeyboard(): Boolean
    private external fun nativeGpuFailed(): Boolean
    private external fun nativeWriteDone(uri: String, ok: Boolean): Boolean
    private external fun nativeTakeRequest(): String?
    private external fun nativePicked(id: Long, paths: String, uris: String, saving: Boolean)
    private external fun nativeIncoming(path: String, uri: String)
    private external fun nativeSyncSaved()
    private external fun nativeTakeClip(): String?
    private external fun nativeClip(text: String)
    private external fun nativeSetNight(night: Boolean)
    private external fun nativeSetDensity(dpi: Int)
    private external fun nativeSetInsets(left: Int, top: Int)

    // ---------------------------------------------------------------------------------------
    // Keyboard

    private inner class ImeView : View(this@MainActivity) {
        init {
            isFocusable = true
            isFocusableInTouchMode = true
        }

        override fun onCheckIsTextEditor(): Boolean = true

        override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
            // PdfCraft's fields are short (form fields, comments, search): no suggestions, so the
            // keyboard commits what is typed and does not need the field's text around the caret.
            outAttrs.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_ACTION_NONE
            return Connection(this)
        }
    }

    private inner class Connection(view: View) : BaseInputConnection(view, false) {
        override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
            nativeIme(0, text?.toString() ?: "", 0, 0)
            return true
        }

        override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
            nativeIme(1, text?.toString() ?: "", 0, 0)
            return true
        }

        override fun finishComposingText(): Boolean {
            nativeIme(2, "", 0, 0)
            return true
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            nativeIme(3, "", beforeLength, afterLength)
            return true
        }

        override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean {
            nativeIme(3, "", beforeLength, afterLength)
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean {
            if (event.action == KeyEvent.ACTION_DOWN) nativeIme(4, "", event.keyCode, 0)
            return true
        }

        override fun performEditorAction(actionCode: Int): Boolean {
            nativeIme(4, "", KeyEvent.KEYCODE_ENTER, 0)
            return true
        }
    }
}
