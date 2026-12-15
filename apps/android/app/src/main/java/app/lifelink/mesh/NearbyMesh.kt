package app.lifelink.mesh

import android.content.Context
import android.util.Log
import app.lifelink.Core
import com.google.android.gms.nearby.Nearby
import com.google.android.gms.nearby.connection.AdvertisingOptions
import com.google.android.gms.nearby.connection.ConnectionInfo
import com.google.android.gms.nearby.connection.ConnectionLifecycleCallback
import com.google.android.gms.nearby.connection.ConnectionResolution
import com.google.android.gms.nearby.connection.ConnectionsClient
import com.google.android.gms.nearby.connection.DiscoveredEndpointInfo
import com.google.android.gms.nearby.connection.DiscoveryOptions
import com.google.android.gms.nearby.connection.EndpointDiscoveryCallback
import com.google.android.gms.nearby.connection.Payload
import com.google.android.gms.nearby.connection.PayloadCallback
import com.google.android.gms.nearby.connection.PayloadTransferUpdate
import com.google.android.gms.nearby.connection.Strategy
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.ByteArrayInputStream
import java.util.concurrent.ConcurrentHashMap

/**
 * Radio adapter: Google Nearby Connections in P2P_CLUSTER mode (Bluetooth, BLE and
 * Wi-Fi, many-to-many). It only moves bytes. Every routing decision is made by the
 * Rust engine: this class reports peers and frames in, and sends what
 * `drainFor` returns out.
 *
 * Each phone advertises its LEAP node id as its endpoint name, so an endpoint can
 * be mapped to a node without an extra round trip.
 *
 * Not yet tested on phones. Things to check first on real devices: connection
 * set-up time, the cap on simultaneous connections, and battery use while the
 * foreground service runs.
 */
class NearbyMesh(context: Context) {
    private val client: ConnectionsClient = Nearby.getConnectionsClient(context)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val endpointToNode = ConcurrentHashMap<String, String>()
    private val connected = ConcurrentHashMap.newKeySet<String>()
    private val myId = Core.engine.nodeId()

    fun start() {
        client.startAdvertising(
            myId, SERVICE_ID, lifecycle,
            AdvertisingOptions.Builder().setStrategy(Strategy.P2P_CLUSTER).build(),
        )
        client.startDiscovery(
            SERVICE_ID, discovery,
            DiscoveryOptions.Builder().setStrategy(Strategy.P2P_CLUSTER).build(),
        )
        scope.launch {
            while (isActive) {
                pumpAll()
                Core.handle(Core.engine.tick())
                Core.refreshAll()
                delay(PUMP_MS)
            }
        }
    }

    fun stop() {
        scope.cancel()
        client.stopAllEndpoints()
        client.stopAdvertising()
        client.stopDiscovery()
    }

    /** Ask the engine what to send to each connected peer, and send it. */
    fun pumpAll() {
        for (endpoint in connected) {
            val node = endpointToNode[endpoint] ?: continue
            val frames = runCatching { Core.engine.drainFor(node, BUDGET_PER_PUMP) }.getOrElse { emptyList() }
            frames.forEach { send(endpoint, it) }
        }
    }

    private fun send(endpoint: String, frame: ByteArray) {
        val payload = if (frame.size <= ConnectionsClient.MAX_BYTES_DATA_SIZE) {
            Payload.fromBytes(frame)
        } else {
            Payload.fromStream(ByteArrayInputStream(frame)) // large media chunks
        }
        client.sendPayload(endpoint, payload)
    }

    private val discovery = object : EndpointDiscoveryCallback() {
        override fun onEndpointFound(endpointId: String, info: DiscoveredEndpointInfo) {
            endpointToNode[endpointId] = info.endpointName
            // Only the phone with the smaller id dials, so two phones don't dial each other at once.
            if (myId < info.endpointName) client.requestConnection(myId, endpointId, lifecycle)
        }

        override fun onEndpointLost(endpointId: String) = Unit
    }

    private val lifecycle = object : ConnectionLifecycleCallback() {
        override fun onConnectionInitiated(endpointId: String, info: ConnectionInfo) {
            endpointToNode[endpointId] = info.endpointName
            client.acceptConnection(endpointId, payloads)
        }

        override fun onConnectionResult(endpointId: String, result: ConnectionResolution) {
            if (!result.status.isSuccess) return
            val node = endpointToNode[endpointId] ?: return
            connected += endpointId
            runCatching { Core.engine.onNeighbor(node, DEFAULT_RSSI) }
            send(endpointId, Core.engine.hello())
            Core.onPeers(connected.size)
            pumpAll()
        }

        override fun onDisconnected(endpointId: String) {
            connected -= endpointId
            endpointToNode[endpointId]?.let { runCatching { Core.engine.onNeighborLost(it) } }
            Core.onPeers(connected.size)
        }
    }

    private val payloads = object : PayloadCallback() {
        override fun onPayloadReceived(endpointId: String, payload: Payload) {
            val node = endpointToNode[endpointId] ?: return
            when (payload.type) {
                Payload.Type.BYTES -> deliver(node, payload.asBytes() ?: return)
                Payload.Type.STREAM -> scope.launch(Dispatchers.IO) {
                    val bytes = payload.asStream()?.asInputStream()?.readBytes() ?: return@launch
                    deliver(node, bytes)
                }
                else -> Unit
            }
        }

        override fun onPayloadTransferUpdate(endpointId: String, update: PayloadTransferUpdate) = Unit
    }

    private fun deliver(node: String, frame: ByteArray) {
        runCatching { Core.engine.onFrame(node, frame) }
            .onSuccess { Core.handle(it) }
            .onFailure { Log.w(TAG, "frame from $node refused: ${it.message}") }
        pumpAll() // replies such as acks go out straight away
    }

    companion object {
        const val SERVICE_ID = "app.lifelink.leap"
        private const val TAG = "LeapMesh"
        private const val PUMP_MS = 500L
        private val BUDGET_PER_PUMP = 256u * 1024u
        // Nearby Connections does not expose signal strength; the engine gets a neutral value.
        private const val DEFAULT_RSSI = -70.0
    }
}
