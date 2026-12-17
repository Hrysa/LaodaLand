package com.laoda.launcher.playback

import com.laoda.launcher.playback.ChineseSubtitles.Language
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ChineseSubtitlesTest {
    private fun preference(tag: String? = null, label: String? = null, forced: Boolean = false, default: Boolean = false) =
        ChineseSubtitles.preference(tag, label, forced, default)

    @Test fun recognizesScriptFromTagsAndNamesWithMissingOrGenericMetadata() {
        for ((tag, title) in listOf(
            "zh-Hans" to "", "zh-CN" to "", "cmn-SG" to "", null to "中文 (简体)",
            "und" to "Movie.CHS&ENG.ass", "zho" to "简英双语", null to "Chinese (SC)", null to "zh_CN",
            "zh-TW" to "简体中文", "zh-CHS" to "", null to "影片[简].srt",
        )) assertEquals("$tag / $title", Language.SIMPLIFIED, preference(tag, title).language)
        for ((tag, title) in listOf(
            "zh-Hant" to "", "zh-HK" to "", "yue-Hant-HK" to "", "zh" to "繁體中文",
            null to "CHT", null to "Chinese (Traditional)", null to "zh-TW",
        )) assertEquals("$tag / $title", Language.TRADITIONAL, preference(tag, title).language)
    }

    @Test fun doesNotGuessFromUnknownOrClearlyNonChineseNames() {
        for (title in listOf("Track 1", "English (GB)", "English for Christmas", "日本語", "Thai")) {
            assertEquals(title, Language.OTHER, preference("und", title).language)
        }
        assertEquals(Language.OTHER, preference("zh", "English").language)
        assertEquals(Language.CHINESE, preference("zh", null).language)
        assertEquals(Language.CHINESE, preference("und", "简繁字幕").language)
    }

    @Test fun prefersFullSimplifiedWithBilingualAndTraditionalAsFallbacks() {
        val simplified = preference(label = "简体中文")
        val bilingual = preference(label = "简英双语")
        val traditional = preference("zh-TW", default = true)
        assertTrue(simplified > bilingual)
        assertTrue(bilingual > traditional)
        assertTrue(traditional > preference("zh-CN", forced = true))
        assertTrue(traditional > preference(label = "简体中文 (forced)"))
    }
}
