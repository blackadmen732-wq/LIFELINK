import SwiftUI

@main
struct LifelinkApp: App {
    @StateObject private var core = Core()

    var body: some Scene {
        WindowGroup {
            ChatView()
                .environmentObject(core)
                .preferredColorScheme(.dark)
                .onAppear { core.startMesh() }
        }
    }
}
