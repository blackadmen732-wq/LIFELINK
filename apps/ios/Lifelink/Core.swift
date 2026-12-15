import Foundation
import Security

struct ChatLine: Identifiable {
    let id: String
    let peer: String
    let text: String
    let mine: Bool
    var state: String
    var hops: UInt32 = 0
}

/// Holds the Rust engine. The identity secret is kept in the iOS Keychain
/// (this device only, after first unlock).
@MainActor
final class Core: ObservableObject {
    let engine: LifelinkEngine
    @Published var contacts: [String: String] = [:] // node id -> name
    @Published var lines: [ChatLine] = []
    @Published var peersNearby = 0
    @Published var crowd = "Sparse"
    private var mesh: MeshSession?
    private static let keychainAccount = "lifelink-identity"

    init() {
        let name = UserDefaults.standard.string(forKey: "name") ?? "Me"
        if let secret = Core.loadSecret(), let restored = try? LifelinkEngine.restore(secret: secret, displayName: name) {
            engine = restored
        } else {
            engine = LifelinkEngine.create(displayName: name)
            Core.saveSecret(engine.identitySecret())
        }
        for card in UserDefaults.standard.stringArray(forKey: "cards") ?? [] {
            if let id = try? engine.addContact(card: card, verified: true) {
                contacts[id] = (try? engine.contactName(node: id)) ?? "Friend"
            }
        }
    }

    var myCard: String { engine.contactCard() }

    func startMesh() {
        guard mesh == nil else { return }
        mesh = MeshSession(core: self)
        mesh?.start()
    }

    func addContact(_ card: String) -> String? {
        let card = card.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let id = try? engine.addContact(card: card, verified: true) else { return nil }
        var cards = UserDefaults.standard.stringArray(forKey: "cards") ?? []
        cards.append(card)
        UserDefaults.standard.set(cards, forKey: "cards")
        contacts[id] = (try? engine.contactName(node: id)) ?? "Friend"
        return id
    }

    func send(to peer: String, text: String) {
        guard let id = try? engine.sendText(to: peer, text: text) else { return }
        lines.append(ChatLine(id: id, peer: peer, text: text, mine: true, state: "Queued"))
        mesh?.pumpAll()
    }

    func handle(_ events: [EngineEvent]) {
        for event in events {
            switch event {
            case let .textReceived(from, messageId, text, hops):
                lines.append(ChatLine(id: messageId, peer: from, text: text, mine: false, state: "", hops: hops))
            case let .delivered(messageId), let .expired(messageId):
                refresh(messageId)
            default:
                break // locations, media progress and diagnostics: not shown in this shell yet
            }
        }
    }

    func refreshAll() {
        for line in lines where line.mine { refresh(line.id) }
        crowd = engine.crowdLevel()
    }

    private func refresh(_ id: String) {
        guard let state = try? engine.messageState(messageIdHex: id) else { return }
        let label: String
        switch state {
        case .queued: label = "Queued"
        case .sent: label = "Sent"
        case .delivered: label = "Delivered"
        case .expired: label = "Not delivered"
        case .unknown: return
        }
        if let i = lines.firstIndex(where: { $0.id == id }) { lines[i].state = label }
    }

    private static func loadSecret() -> Data? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrAccount as String: keychainAccount,
            kSecReturnData as String: true,
        ]
        var out: AnyObject?
        return SecItemCopyMatching(query as CFDictionary, &out) == errSecSuccess ? out as? Data : nil
    }

    private static func saveSecret(_ secret: Data) {
        let item: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrAccount as String: keychainAccount,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            kSecValueData as String: secret,
        ]
        SecItemDelete(item as CFDictionary)
        SecItemAdd(item as CFDictionary, nil)
    }
}
