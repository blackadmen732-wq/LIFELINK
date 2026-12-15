import SwiftUI
import UIKit

struct ChatView: View {
    @EnvironmentObject var core: Core
    @State private var selected: String?
    @State private var draft = ""
    @State private var adding = false
    @State private var card = ""

    private var peer: String? { selected ?? core.contacts.keys.sorted().first }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Image("Wordmark").resizable().scaledToFit().frame(height: 28)
                Spacer()
                VStack(alignment: .trailing) {
                    Text("\(core.peersNearby) nearby").font(.footnote).foregroundColor(.frostWhite)
                    Text(core.crowd).font(.caption2).foregroundColor(.softRose)
                }
            }.padding()

            HStack {
                Button("Copy my card") { UIPasteboard.general.string = core.myCard }
                Button("Add contact") { adding = true }
                Spacer()
            }.padding(.horizontal).tint(.electricRaspberry)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack {
                    ForEach(core.contacts.keys.sorted(), id: \.self) { id in
                        Button(core.contacts[id] ?? "Friend") { selected = id }
                            .padding(.horizontal, 12).padding(.vertical, 6)
                            .background(id == peer ? AnyShapeStyle(brandGradient) : AnyShapeStyle(Color.white.opacity(0.08)))
                            .clipShape(Capsule())
                            .foregroundColor(.frostWhite)
                    }
                }.padding(.horizontal)
            }

            ScrollView {
                LazyVStack(spacing: 6) {
                    ForEach(core.lines.filter { $0.peer == peer }) { line in
                        Bubble(line: line)
                    }
                }.padding()
            }

            HStack {
                TextField("Message (works without signal)", text: $draft)
                    .textFieldStyle(.roundedBorder)
                Button {
                    if let peer, !draft.isEmpty { core.send(to: peer, text: draft); draft = "" }
                } label: {
                    Text("Send").bold().padding(.horizontal, 16).padding(.vertical, 8)
                        .background(brandGradient).clipShape(Capsule()).foregroundColor(.frostWhite)
                }.disabled(peer == nil)
            }.padding()
        }
        .background(Color.midnightBlack.ignoresSafeArea())
        .alert("Add contact", isPresented: $adding) {
            TextField("Paste your friend's card", text: $card)
            Button("Add") { if let id = core.addContact(card) { selected = id }; card = "" }
            Button("Cancel", role: .cancel) { card = "" }
        } message: {
            Text("QR scanning comes next.")
        }
    }
}

private struct Bubble: View {
    let line: ChatLine

    var body: some View {
        HStack {
            if line.mine { Spacer() }
            VStack(alignment: .leading, spacing: 2) {
                Text(line.text).foregroundColor(.frostWhite)
                let meta = line.mine ? line.state : (line.hops > 1 ? "via \(line.hops) hops" : "")
                if !meta.isEmpty { Text(meta).font(.caption2).foregroundColor(.softRose) }
            }
            .padding(.horizontal, 14).padding(.vertical, 9)
            .background(line.mine ? AnyShapeStyle(brandGradient) : AnyShapeStyle(Color(white: 0.12)))
            .clipShape(RoundedRectangle(cornerRadius: 18))
            .frame(maxWidth: 300, alignment: line.mine ? .trailing : .leading)
            if !line.mine { Spacer() }
        }
    }
}
