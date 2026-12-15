import SwiftUI

// LIFELINK brand palette
extension Color {
    static let electricRaspberry = Color(red: 1.0, green: 0x25 / 255, blue: 0x6B / 255)
    static let electricViolet = Color(red: 0x8A / 255, green: 0, blue: 1.0)
    static let midnightBlack = Color(red: 0x0B / 255, green: 0x0B / 255, blue: 0x14 / 255)
    static let frostWhite = Color(red: 0xF5 / 255, green: 0xF6 / 255, blue: 0xFA / 255)
    static let softRose = Color(red: 1.0, green: 0xB3 / 255, blue: 0xD1 / 255)
}

let brandGradient = LinearGradient(colors: [.electricRaspberry, .electricViolet], startPoint: .leading, endPoint: .trailing)
