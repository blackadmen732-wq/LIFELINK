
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

class NearbyMesh(context: Context) {

    private val client: ConnectionsClient =
        Nearby.getConnectionsClient(context)

    private val scope =
        CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private val endpointToNode =
        ConcurrentHashMap<String, String>()

    private val connected =
        ConcurrentHashMap.newKeySet<String>()

    private val myId = Core.engine.nodeId()

    fun start() {
        Log.i(TAG, "Starting mesh. Node ID: $myId")
        Log.i(TAG, "Service ID: $SERVICE_ID")

        client.startAdvertising(
            myId,
            SERVICE_ID,
            lifecycle,
            AdvertisingOptions.Builder()
                .setStrategy(Strategy.P2P_CLUSTER)
                .build()
        )
            .addOnSuccessListener {
                Log.i(TAG, "ADVERTISING_STARTED")
            }
            .addOnFailureListener {
                Log.e(TAG, "ADVERTISING_FAILED: ${it.message}", it)
            }

        client.startDiscovery(
            SERVICE_ID,
            discovery,
            DiscoveryOptions.Builder()
                .setStrategy(Strategy.P2P_CLUSTER)
                .build()
        )
            .addOnSuccessListener {
                Log.i(TAG, "DISCOVERY_STARTED")
            }
            .addOnFailureListener {
                Log.e(TAG, "DISCOVERY_FAILED: ${it.message}", it)
            }

        scope.launch {
            while (isActive) {
                runCatching {
                    pumpAll()
                    Core.handle(Core.engine.tick())
                    Core.refreshAll()
                }.onFailure {
                    Log.e(TAG, "MESH_PUMP_FAILED: ${it.message}", it)
                }

                delay(PUMP_MS)
            }
        }
    }

    fun stop() {
        Log.i(TAG, "Stopping mesh")

        scope.cancel()
        client.stopAllEndpoints()
        client.stopAdvertising()
        client.stopDiscovery()

        connected.clear()
        endpointToNode.clear()
    }

    fun pumpAll() {
        for (endpoint in connected) {
            val node = endpointToNode[endpoint] ?: continue

            val frames = runCatching {
                Core.engine.drainFor(node, BUDGET_PER_PUMP)
            }.getOrElse {
                Log.e(TAG, "DRAIN_FAILED for $node: ${it.message}", it)
                emptyList()
            }

            frames.forEach { send(endpoint, it) }
        }
    }

    private fun send(endpoint: String, frame: ByteArray) {
        val payload = if (
            frame.size <= ConnectionsClient.MAX_BYTES_DATA_SIZE
        ) {
            Payload.fromBytes(frame)
        } else {
            Payload.fromStream(ByteArrayInputStream(frame))
        }

        client.sendPayload(endpoint, payload)
            .addOnFailureListener {
                Log.e(
                    TAG,
                    "SEND_FAILED endpoint=$endpoint size=${frame.size}: ${it.message}",
                    it
                )
            }
    }

    private val discovery = object : EndpointDiscoveryCallback() {

        override fun onEndpointFound(
            endpointId: String,
            info: DiscoveredEndpointInfo
        ) {
            Log.i(
                TAG,
                "ENDPOINT_FOUND id=$endpointId name=${info.endpointName}"
            )

            endpointToNode[endpointId] = info.endpointName

            // Only the phone with the smaller ID initiates the connection.
            if (myId < info.endpointName) {
                Log.i(TAG, "REQUESTING_CONNECTION to ${info.endpointName}")

                client.requestConnection(myId, endpointId, lifecycle)
                    .addOnSuccessListener {
                        Log.i(TAG, "CONNECTION_REQUEST_SENT to ${info.endpointName}")
                    }
                    .addOnFailureListener {
                        Log.e(
                            TAG,
                            "CONNECTION_REQUEST_FAILED to ${info.endpointName}: ${it.message}",
                            it
                        )
                    }
            } else {
                Log.i(
                    TAG,
                    "Waiting for ${info.endpointName} to request connection"
                )
            }
        }

        override fun onEndpointLost(endpointId: String) {
            Log.w(TAG, "ENDPOINT_LOST id=$endpointId")
            if (endpointId !in connected) {
                endpointToNode.remove(endpointId)
            }
        }
    }

    private val lifecycle = object : ConnectionLifecycleCallback() {

        override fun onConnectionInitiated(
            endpointId: String,
            info: ConnectionInfo
        ) {
            Log.i(
                TAG,
                "CONNECTION_INITIATED id=$endpointId name=${info.endpointName}"
            )

            endpointToNode[endpointId] = info.endpointName

            client.acceptConnection(endpointId, payloads)
                .addOnSuccessListener {
                    Log.i(TAG, "CONNECTION_ACCEPTED id=$endpointId")
                }
                .addOnFailureListener {
                    Log.e(
                        TAG,
                        "CONNECTION_ACCEPT_FAILED id=$endpointId: ${it.message}",
                        it
                    )
                }
        }

        override fun onConnectionResult(
            endpointId: String,
            result: ConnectionResolution
        ) {
            if (!result.status.isSuccess) {
                Log.e(
                    TAG,
                    "CONNECTION_FAILED id=$endpointId status=${result.status.statusCode}"
                )
                endpointToNode.remove(endpointId)
                return
            }

            val node = endpointToNode[endpointId]

            if (node == null) {
                Log.e(TAG, "CONNECTION_SUCCEEDED but node mapping is missing")
                return
            }

            Log.i(TAG, "CONNECTION_ESTABLISHED id=$endpointId node=$node")

            connected += endpointId

            runCatching {
                Core.engine.onNeighbor(node, DEFAULT_RSSI)
            }.onFailure {
                Log.e(TAG, "ON_NEIGHBOR_FAILED: ${it.message}", it)
            }

            runCatching {
                send(endpointId, Core.engine.hello())
            }.onFailure {
                Log.e(TAG, "HELLO_SEND_FAILED: ${it.message}", it)
            }

            Core.onPeers(connected.size)
            pumpAll()
        }

        override fun onDisconnected(endpointId: String) {
            Log.w(TAG, "ENDPOINT_DISCONNECTED id=$endpointId")

            connected -= endpointId

            endpointToNode[endpointId]?.let { node ->
                runCatching {
                    Core.engine.onNeighborLost(node)
                }.onFailure {
                    Log.e(TAG, "NEIGHBOR_LOST_FAILED: ${it.message}", it)
                }
            }

            endpointToNode.remove(endpointId)
            Core.onPeers(connected.size)
        }
    }

    private val payloads = object : PayloadCallback() {

        override fun onPayloadReceived(
            endpointId: String,
            payload: Payload
        ) {
            val node = endpointToNode[endpointId] ?: run {
                Log.w(TAG, "PAYLOAD_FROM_UNKNOWN_ENDPOINT id=$endpointId")
                return
            }

            Log.i(
                TAG,
                "PAYLOAD_RECEIVED node=$node type=${payload.type}"
            )

            when (payload.type) {
                Payload.Type.BYTES -> {
                    deliver(node, payload.asBytes() ?: return)
                }

                Payload.Type.STREAM -> {
                    scope.launch(Dispatchers.IO) {
                        val bytes = payload.asStream()
                            ?.asInputStream()
                            ?.readBytes()
                            ?: return@launch

                        deliver(node, bytes)
                    }
                }

                else -> {
                    Log.w(TAG, "UNSUPPORTED_PAYLOAD_TYPE: ${payload.type}")
                }
            }
        }

        override fun onPayloadTransferUpdate(
            endpointId: String,
            update: PayloadTransferUpdate
        ) {
            Log.d(
                TAG,
                "PAYLOAD_TRANSFER endpoint=$endpointId " +
                    "status=${update.status} " +
                    "transferred=${update.bytesTransferred} " +
                    "total=${update.totalBytes}"
            )
        }
    }

    private fun deliver(node: String, frame: ByteArray) {
        Log.i(TAG, "FRAME_RECEIVED node=$node bytes=${frame.size}")

        runCatching {
            Core.engine.onFrame(node, frame)
        }
            .onSuccess {
                Core.handle(it)
            }
            .onFailure {
                Log.w(TAG, "FRAME_REJECTED from $node: ${it.message}", it)
            }

        pumpAll()
    }

    companion object {
        const val SERVICE_ID = "app.lifelink.leap"

        private const val TAG = "LeapMesh"
        private const val PUMP_MS = 500L
        private val BUDGET_PER_PUMP = 256u * 1024u
        private const val DEFAULT_RSSI = -70.0
    }
}
