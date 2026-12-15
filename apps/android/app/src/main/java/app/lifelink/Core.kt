package app.lifelink

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import uniffi.leap_ffi.EngineEvent
import uniffi.leap_ffi.LifelinkEngine
import uniffi.leap_ffi.MessageState
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** One chat line as the screen shows it. */
data class ChatLine(
    val id: String,
    val peer: String,
    val text: String,
    val mine: Boolean,
    val state: String,
    val hops: Int = 0,
)

data class UiState(
    val myId: String = "",
    val myCard: String = "",
    val contacts: Map<String, String> = emptyMap(), // node id -> name
    val lines: List<ChatLine> = emptyList(),
    val peersNearby: Int = 0,
    val crowd: String = "Sparse",
)

/**
 * Holds the Rust engine for the whole app. The identity secret is wrapped with an
 * AES-GCM key that lives in the Android Keystore, so it never sits in plain text
 * on disk.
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
        val name = prefs.getString("name", "Me")!!
        engine = if (wrapped != null) {
            LifelinkEngine.restore(unwrap(wrapped), name)
        } else {
            LifelinkEngine.create(name).also {
                prefs.edit().putString("identity", wrap(it.identitySecret())).apply()
            }
        }
        // Contacts are kept by the app; the engine needs them re-added each launch.
        val saved = prefs.getStringSet("cards", emptySet())!!
        val contacts = saved.mapNotNull { card ->
            runCatching { engine.addContact(card, true) }.getOrNull()?.let { id -> id to (engine.contactName(id) ?: "Friend") }
        }.toMap()
        _ui.value = UiState(myId = engine.nodeId(), myCard = engine.contactCard(), contacts = contacts)
    }

    fun addContact(context: Context, card: String): Result<String> = runCatching {
        val id = engine.addContact(card.trim(), true)
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        prefs.edit().putStringSet("cards", prefs.getStringSet("cards", emptySet())!! + card.trim()).apply()
        _ui.update { it.copy(contacts = it.contacts + (id to (engine.contactName(id) ?: "Friend"))) }
        id
    }

    fun send(to: String, text: String) {
        val id = engine.sendText(to, text)
        _ui.update { it.copy(lines = it.lines + ChatLine(id, to, text, mine = true, state = "Queued")) }
    }

    fun onPeers(count: Int) = _ui.update { it.copy(peersNearby = count, crowd = engine.crowdLevel()) }

    fun handle(events: List<EngineEvent>) {
        for (e in events) when (e) {
            is EngineEvent.TextReceived -> _ui.update {
                it.copy(lines = it.lines + ChatLine(e.messageId, e.from, e.text, mine = false, state = "", hops = e.hops.toInt()))
            }
            is EngineEvent.Delivered -> refresh(e.messageId)
            is EngineEvent.Expired -> refresh(e.messageId)
            else -> Unit // locations, media progress and diagnostics: not shown in this shell yet
        }
    }

    fun refreshAll() = _ui.value.lines.filter { it.mine }.forEach { refresh(it.id) }

    private fun refresh(id: String) {
        val label = when (val s = engine.messageState(id)) {
            is MessageState.Queued -> "Queued"
            is MessageState.Sent -> "Sent"
            is MessageState.Delivered -> "Delivered"
            is MessageState.Expired -> "Not delivered"
            is MessageState.Unknown -> return
        }
        _ui.update { st -> st.copy(lines = st.lines.map { if (it.id == id) it.copy(state = label) else it }) }
    }

    private fun wrapKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(KEY_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build()
        )
        return gen.generateKey()
    }

    private fun wrap(secret: ByteArray): String {
        val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, wrapKey()) }
        return Base64.encodeToString(c.iv + c.doFinal(secret), Base64.NO_WRAP)
    }

    private fun unwrap(s: String): ByteArray {
        val b = Base64.decode(s, Base64.NO_WRAP)
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.DECRYPT_MODE, wrapKey(), GCMParameterSpec(128, b.copyOfRange(0, 12)))
        return c.doFinal(b.copyOfRange(12, b.size))
    }
}
