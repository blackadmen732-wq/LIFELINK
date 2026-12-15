import Foundation
import MultipeerConnectivity

/// Radio adapter: Apple MultipeerConnectivity (Bluetooth, peer-to-peer Wi-Fi and
/// local Wi-Fi). It only moves bytes; the Rust engine makes every routing
/// decision. Each phone uses its LEAP node id as its peer name.
///
/// Not yet tested on phones. iOS stops advertising when the app is suspended, so
/// background relaying on iPhone is much more limited than on Android; that is a
/// known platform limit to measure on devices (P2 in the plan).
@MainActor
final class MeshSession: NSObject {
    static let serviceType = "lifelink-leap"
    private static let budgetPerPump: UInt32 = 256 * 1024

    private unowned let core: Core
    private let me: MCPeerID
    private let session: MCSession
    private let advertiser: MCNearbyServiceAdvertiser
    private let browser: MCNearbyServiceBrowser
    private var timer: Timer?

    init(core: Core) {
        self.core = core
        me = MCPeerID(displayName: core.engine.nodeId())
        session = MCSession(peer: me, securityIdentity: nil, encryptionPreference: .none) // AEGIS encrypts end to end
        advertiser = MCNearbyServiceAdvertiser(peer: me, discoveryInfo: nil, serviceType: Self.serviceType)
        browser = MCNearbyServiceBrowser(peer: me, serviceType: Self.serviceType)
        super.init()
        session.delegate = self
        advertiser.delegate = self
        browser.delegate = self
    }

    func start() {
        advertiser.startAdvertisingPeer()
        browser.startBrowsingForPeers()
        timer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            Task { @MainActor in
                guard let self else { return }
                self.pumpAll()
                self.core.handle(self.core.engine.tick())
                self.core.refreshAll()
            }
        }
    }

    /// Ask the engine what to send to each connected peer, and send it.
    func pumpAll() {
        for peer in session.connectedPeers {
            guard let frames = try? core.engine.drainFor(peer: peer.displayName, budgetBytes: Self.budgetPerPump) else { continue }
            for frame in frames {
                try? session.send(frame, toPeers: [peer], with: .reliable)
            }
        }
    }

    private func connected(_ peer: MCPeerID) {
        try? core.engine.onNeighbor(peer: peer.displayName, rssiDbm: -70) // MPC does not expose signal strength
        try? session.send(core.engine.hello(), toPeers: [peer], with: .reliable)
        core.peersNearby = session.connectedPeers.count
        pumpAll()
    }

    private func lost(_ peer: MCPeerID) {
        try? core.engine.onNeighborLost(peer: peer.displayName)
        core.peersNearby = session.connectedPeers.count
    }

    private func received(_ data: Data, from peer: MCPeerID) {
        if let events = try? core.engine.onFrame(from: peer.displayName, frame: data) {
            core.handle(events)
        }
        pumpAll() // acks go out straight away
    }
}

extension MeshSession: MCSessionDelegate {
    nonisolated func session(_ session: MCSession, peer peerID: MCPeerID, didChange state: MCSessionState) {
        Task { @MainActor in
            switch state {
            case .connected: self.connected(peerID)
            case .notConnected: self.lost(peerID)
            default: break
            }
        }
    }

    nonisolated func session(_ session: MCSession, didReceive data: Data, fromPeer peerID: MCPeerID) {
        Task { @MainActor in self.received(data, from: peerID) }
    }

    nonisolated func session(_ session: MCSession, didReceive stream: InputStream, withName streamName: String, fromPeer peerID: MCPeerID) {}
    nonisolated func session(_ session: MCSession, didStartReceivingResourceWithName resourceName: String, fromPeer peerID: MCPeerID, with progress: Progress) {}
    nonisolated func session(_ session: MCSession, didFinishReceivingResourceWithName resourceName: String, fromPeer peerID: MCPeerID, at localURL: URL?, withError error: Error?) {}
}

extension MeshSession: MCNearbyServiceAdvertiserDelegate {
    nonisolated func advertiser(_ advertiser: MCNearbyServiceAdvertiser, didReceiveInvitationFromPeer peerID: MCPeerID, withContext context: Data?, invitationHandler: @escaping (Bool, MCSession?) -> Void) {
        Task { @MainActor in invitationHandler(true, self.session) }
    }
}

extension MeshSession: MCNearbyServiceBrowserDelegate {
    nonisolated func browser(_ browser: MCNearbyServiceBrowser, foundPeer peerID: MCPeerID, withDiscoveryInfo info: [String: String]?) {
        Task { @MainActor in
            // Only the phone with the smaller id invites, so two phones don't invite each other at once.
            if self.me.displayName < peerID.displayName {
                browser.invitePeer(peerID, to: self.session, withContext: nil, timeout: 10)
            }
        }
    }

    nonisolated func browser(_ browser: MCNearbyServiceBrowser, lostPeer peerID: MCPeerID) {}
}
