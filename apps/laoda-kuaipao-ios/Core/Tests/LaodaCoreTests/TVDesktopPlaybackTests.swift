import Foundation
import Testing
@testable import LaodaCore

struct TVDesktopPlaybackTests {
    @Test func playerSettingsDecodeCurrentChoicesAndAllowOlderTelevisions() throws {
        let playback = """
        "session":"test-session", "media":"test-video", "title":"Sample", "shortVideo":false,
        "playing":true, "playIntent":true, "loading":false, "positionMs":12000, "durationMs":60000, "seekable":true
        """
        let older = try JSONDecoder().decode(TVDesktopPlayback.self, from: Data("{\(playback)}".utf8))
        #expect(older.settings == nil)

        let payload = """
        { \(playback), "settings": {
          "audio":[], "subtitles":[], "quality":[], "qualityTitle":"线路", "speedLabel":"1.5×",
          "speed":[{"id":"1.5", "label":"1.5×", "available":true, "selected":true}]
        } }
        """
        let current = try JSONDecoder().decode(TVDesktopPlayback.self, from: Data(payload.utf8))
        #expect(current.settings?.speed.first?.id == "1.5")
        #expect(current.settings?.speed.first?.selected == true)
        #expect(current.settings?.qualityTitle == "线路")
    }
}
