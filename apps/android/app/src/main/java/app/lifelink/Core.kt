
package app.lifelink

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import uniffi.leap_ffi.EngineEvent
import uniffi.leap_ffi.LifelinkEngine
import uniffi.leap_ffi.MessageState
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Maximum attachment size accepted by the Rust FFI. */
private const val MAX_MEDIA_BYTES = 10 * 1024 * 1024

/** One chat line as the screen shows it. */
data class ChatLine(
    val id: String,
    val peer: String,
    val text: String,
    val mine: Boolean,
    val state: String,
    val hops: Int = 0,
    val mediaId: String? = null,
    val mime: String? = null,
    val fileName: String? = null,
    val mediaBytes: ByteArray? = null,
    val mediaProgress: Double = 0.0,
)

/** State shared with the UI. */
data class UiState(
    val myId: String = "",
    val myCard: String = "",
    val myName: String = "",
    val profileReady: Boolean = false,
    val contacts: Map<String, String> = emptyMap(),
    val lines: List<ChatLine> = emptyList(),
    val peersNearby: Int = 0,
    val crowd: String = "Sparse",
)

/**
 * Holds the Rust engine for the whole app.
 * The identity secret is wrapped with an AES-GCM key
 * that lives in the Android Keystore.
 */
object Core {

    lateinit var engine: LifelinkEngine
        private set

    private val _ui = MutableStateFlow(UiState())
    val ui: StateFlow<UiState> = _ui.asStateFlow()

    private const val PREFS = "lifelink"
    private const val KEY_ALIAS = "lifelink-identity-wrap"

    fun init(context: Context) {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val wrapped = prefs.getString("identity", null)
        val username = prefs.getString("username", null).orEmpty()
        val engineName = username.ifBlank { "Me" }

        engine = if (wrapped != null) {
            LifelinkEngine.restore(unwrap(wrapped), engineName)
        } else {
            LifelinkEngine.create(engineName).also {
                prefs.edit()
                    .putString("identity", wrap(it.identitySecret()))
                    .apply()
            }
        }

        val saved = prefs.getStringSet("cards", emptySet()).orEmpty()

        val contacts = saved.mapNotNull { card ->
            runCatching {
                engine.addContact(card, true)
            }.getOrNull()?.let { id ->
                id to (engine.contactName(id) ?: "Friend")
            }
        }.toMap()

        _ui.value = UiState(
            myId = engine.nodeId(),
            myCard = engine.contactCard(),
            myName = username,
            profileReady = username.isNotBlank(),
            contacts = contacts
        )
    }

    fun setUsername(context: Context, name: String): Result<Unit> =
        runCatching {
            val cleanName = name.trim()

            require(cleanName.length in 2..24) {
                "Username must contain 2–24 characters."
            }

            val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

            val wrapped = requireNotNull(
                prefs.getString("identity", null)
            ) {
                "Identity has not been initialized."
            }

            engine = LifelinkEngine.restore(unwrap(wrapped), cleanName)

            val saved = prefs.getStringSet("cards", emptySet()).orEmpty()

            val contacts = saved.mapNotNull { card ->
                runCatching {
                    engine.addContact(card, true)
                }.getOrNull()?.let { id ->
                    id to (engine.contactName(id) ?: "Friend")
                }
            }.toMap()

            prefs.edit()
                .putString("username", cleanName)
                .apply()

            _ui.update {
                it.copy(
                    myName = cleanName,
                    profileReady = true,
                    myId = engine.nodeId(),
                    myCard = engine.contactCard(),
                    contacts = contacts
                )
            }
        }

    fun addContact(context: Context, card: String): Result<String> =
        runCatching {
            val cleanCard = card.trim()
            val id = engine.addContact(cleanCard, true)

            val prefs = context.getSharedPreferences(
                PREFS,
                Context.MODE_PRIVATE
            )

            prefs.edit()
                .putStringSet(
                    "cards",
                    prefs.getStringSet("cards", emptySet()).orEmpty() + cleanCard
                )
                .apply()

            _ui.update {
                it.copy(
                    contacts = it.contacts +
                        (id to (engine.contactName(id) ?: "Friend"))
                )
            }

            id
        }

    fun send(to: String, text: String) {
        val id = engine.sendText(to, text)

        _ui.update {
            it.copy(
                lines = it.lines + ChatLine(
                    id = id,
                    peer = to,
                    text = text,
                    mine = true,
                    state = "Queued"
                )
            )
        }
    }

    /**
     * Reads an attachment selected by the user and sends it through
     * the Rust media transport.
     *
     * Call from a coroutine. File reading and sending run on IO.
     */
    suspend fun sendMedia(
        context: Context,
        to: String,
        uri: Uri
    ): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            val resolver = context.contentResolver

            val mime = resolver.getType(uri)
                ?: "application/octet-stream"

            val fileName = queryFileName(context, uri)
                ?: "attachment"

            val bytes = resolver.openInputStream(uri)?.use { input ->
                input.readBounded(MAX_MEDIA_BYTES)
            } ?: error("Could not open the selected file.")

            require(bytes.isNotEmpty()) {
                "The selected file is empty."
            }

            require(bytes.size <= MAX_MEDIA_BYTES) {
                "Attachments must be 10 MiB or smaller."
            }

            val messageIds = engine.sendMedia(
                to = to,
                mime = mime,
                data = bytes
            )

            val localId = messageIds.firstOrNull()
                ?: error("The media engine did not return a message ID.")

            _ui.update {
                it.copy(
                    lines = it.lines + ChatLine(
                        id = localId,
                        peer = to,
                        text = fileName,
                        mine = true,
                        state = "Queued",
                        mime = mime,
                        fileName = fileName,
                        mediaBytes = bytes,
                        mediaProgress = 1.0
                    )
                )
            }
        }
    }

    private fun queryFileName(context: Context, uri: Uri): String? {
        return runCatching {
            context.contentResolver.query(
                uri,
                arrayOf(OpenableColumns.DISPLAY_NAME),
                null,
                null,
                null
            )?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val index = cursor.getColumnIndex(
                        OpenableColumns.DISPLAY_NAME
                    )
                    if (index >= 0) cursor.getString(index) else null
                } else {
                    null
                }
            }
        }.getOrNull()
    }

    private fun java.io.InputStream.readBounded(maxBytes: Int): ByteArray {
        val output = java.io.ByteArrayOutputStream()
        val buffer = ByteArray(8 * 1024)
        var total = 0

        while (true) {
            val count = read(buffer)
            if (count == -1) break

            total += count
            require(total <= maxBytes) {
                "Attachments must be 10 MiB or smaller."
            }

            output.write(buffer, 0, count)
        }

        return output.toByteArray()
    }

    fun onPeers(count: Int) {
        _ui.update {
            it.copy(
                peersNearby = count,
                crowd = engine.crowdLevel()
            )
        }
    }

    fun handle(events: List<EngineEvent>) {
        for (e in events) {
            when (e) {
                is EngineEvent.TextReceived -> {
                    _ui.update {
                        it.copy(
                            lines = it.lines + ChatLine(
                                id = e.messageId,
                                peer = e.from,
                                text = e.text,
                                mine = false,
                                state = "",
                                hops = e.hops.toInt()
                            )
                        )
                    }
                }

                is EngineEvent.MediaReceived -> {
                    _ui.update { current ->
                        val alreadyAdded = current.lines.any {
                            it.mediaId == e.mediaId
                        }

                        if (alreadyAdded) {
                            current
                        } else {
                            current.copy(
                                lines = current.lines + ChatLine(
                                    id = e.messageId,
                                    peer = e.from,
                                    text = e.mime.substringAfter(
                                        '/',
                                        "attachment"
                                    ),
                                    mine = false,
                                    state = "Receiving",
                                    mediaId = e.mediaId,
                                    mime = e.mime,
                                    fileName = null
                                )
                            )
                        }
                    }

                    // The manifest may arrive after some chunks have
                    // already been received. Check whether it is complete.
                    completeIncomingMedia(e.mediaId)
                }

                is EngineEvent.MediaProgress -> {
                    val progress = e.originalProgress.toDouble()
                        .coerceIn(0.0, 1.0)

                    _ui.update { current ->
                        current.copy(
                            lines = current.lines.map { line ->
                                if (line.mediaId == e.mediaId) {
                                    line.copy(
                                        mediaProgress = progress,
                                        state = if (progress >= 1.0) {
                                            "Processing"
                                        } else {
                                            "Receiving"
                                        }
                                    )
                                } else {
                                    line
                                }
                            }
                        )
                    }

                    if (progress >= 1.0) {
                        completeIncomingMedia(e.mediaId)
                    }
                }

                is EngineEvent.Delivered -> refresh(e.messageId)

                is EngineEvent.Expired -> refresh(e.messageId)

                else -> Unit
            }
        }
    }

    private fun completeIncomingMedia(mediaId: String) {
        val bytes = runCatching {
            engine.mediaBytes(mediaId)
        }.getOrNull() ?: return

        _ui.update { current ->
            current.copy(
                lines = current.lines.map { line ->
                    if (line.mediaId == mediaId) {
                        line.copy(
                            mediaBytes = bytes,
                            mediaProgress = 1.0,
                            state = "Received"
                        )
                    } else {
                        line
                    }
                }
            )
        }
    }

    fun refreshAll() {
        _ui.value.lines
            .filter { it.mine }
            .forEach { refresh(it.id) }
    }

    private fun refresh(id: String) {
        val label = when (val state = engine.messageState(id)) {
            is MessageState.Queued -> "Queued"
            is MessageState.Sent -> "Sent"
            is MessageState.Delivered -> "Delivered"
            is MessageState.Expired -> "Not delivered"
            is MessageState.Unknown -> return
        }

        _ui.update { current ->
            current.copy(
                lines = current.lines.map {
                    if (it.id == id) it.copy(state = label) else it
                }
            )
        }
    }

    private fun wrapKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply {
            load(null)
        }

        (ks.getKey(KEY_ALIAS, null) as? SecretKey)?.let {
            return it
        }

        val gen = KeyGenerator.getInstance(
            KeyProperties.KEY_ALGORITHM_AES,
            "AndroidKeyStore"
        )

        gen.init(
            KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or
                    KeyProperties.PURPOSE_DECRYPT
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(
                    KeyProperties.ENCRYPTION_PADDING_NONE
                )
                .build()
        )

        return gen.generateKey()
    }

    private fun wrap(secret: ByteArray): String {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply {
            init(Cipher.ENCRYPT_MODE, wrapKey())
        }

        return Base64.encodeToString(
            cipher.iv + cipher.doFinal(secret),
            Base64.NO_WRAP
        )
    }

    private fun unwrap(s: String): ByteArray {
        val bytes = Base64.decode(s, Base64.NO_WRAP)

        val cipher = Cipher.getInstance("AES/GCM/NoPadding")

        cipher.init(
            Cipher.DECRYPT_MODE,
            wrapKey(),
            GCMParameterSpec(128, bytes.copyOfRange(0, 12))
        )

        return cipher.doFinal(bytes.copyOfRange(12, bytes.size))
    }
}
