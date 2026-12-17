package com.laoda.launcher.playback

import java.text.Normalizer
import java.util.Locale

internal object ChineseSubtitles {
    enum class Language { OTHER, TRADITIONAL, CHINESE, SIMPLIFIED }

    private val separators = Regex("[^a-z0-9\\p{sc=Han}]+")
    private val languageCodes = setOf("zh", "zho", "chi", "cmn", "yue")
    private val simplifiedCodes = setOf("chs", "gbk", "gb2312", "gb18030")
    private val traditionalCodes = setOf("cht", "big5", "big5hkscs")
    private val simplifiedNames = Regex("简体|簡體|简中|簡中|简英|簡英|简日|簡日|simplified")
    private val traditionalNames = Regex("繁体|繁體|繁中|繁英|繁日|正體|traditional")
    private val chineseNames = Regex("中文|汉语|漢語|华语|華語|国语|國語|普通话|普通話|中英|英中|中日|日中|中韩|中韓|chinese|mandarin|cantonese")
    private val mixedScripts = Regex("简繁|簡繁|繁简|繁簡")
    private val otherLanguage = Regex("english|japanese|korean|french|spanish|英文|英语|英語|日文|日语|日語|韩文|韓文|韩语|韓語")
    private val bilingualNames = Regex("双语|雙語|中英|英中|简英|簡英|繁英|中日|日中|简日|簡日|繁日|中韩|中韓|bilingual")
    private val forcedNames = Regex("强制|強制|仅外语|僅外語")

    internal data class Preference(
        val language: Language,
        val forced: Boolean,
        val bilingual: Boolean,
        val isDefault: Boolean,
    ) : Comparable<Preference> {
        override fun compareTo(other: Preference): Int = compareValuesBy(
            this, other, { !it.forced }, { it.language }, { !it.bilingual }, { it.isDefault },
        )
    }

    fun preference(language: String?, label: String?, forced: Boolean, isDefault: Boolean): Preference {
        val tag = normalize(language)
        val title = normalize(label)
        val tagParts = tag.split('-', '_')
        val words = title.split(separators)
        val chineseTag = tagParts.first() in languageCodes
        val chineseName = chineseNames.containsMatchIn(title) || words.any { it in languageCodes }
        val compactTitle = title.trim { !it.isLetterOrDigit() }
        val simpleName = simplifiedNames.containsMatchIn(title) || words.any { it in simplifiedCodes || it in setOf("hans", "简", "簡") } ||
            (compactTitle == "sc" || chineseName && "sc" in words)
        val traditionalName = traditionalNames.containsMatchIn(title) || words.any { it in traditionalCodes || it in setOf("hant", "繁") } ||
            (compactTitle == "tc" || chineseName && "tc" in words)
        val languageTagInName = words.windowed(2).firstOrNull { it[0] in languageCodes && it[1] in setOf("cn", "sg", "my", "tw", "hk", "mo") }
        val region = tagParts.getOrNull(1)?.takeIf { chineseTag } ?: languageTagInName?.get(1)
        val detected = when {
            (simpleName && traditionalName) || mixedScripts.containsMatchIn(title) -> Language.CHINESE
            simpleName -> Language.SIMPLIFIED
            traditionalName -> Language.TRADITIONAL
            tag in simplifiedCodes || (chineseTag && tagParts.any { it in simplifiedCodes || it == "hans" }) -> Language.SIMPLIFIED
            tag in traditionalCodes || (chineseTag && tagParts.any { it in traditionalCodes || it == "hant" }) -> Language.TRADITIONAL
            region in setOf("cn", "sg", "my") -> Language.SIMPLIFIED
            region in setOf("tw", "hk", "mo") -> Language.TRADITIONAL
            // Generic Chinese metadata can be wrong; a clearly foreign label takes precedence.
            !chineseName && otherLanguage.containsMatchIn(title) -> Language.OTHER
            chineseTag || chineseName -> Language.CHINESE
            else -> Language.OTHER
        }
        return Preference(detected, forced || "forced" in words || forcedNames.containsMatchIn(title),
            bilingualNames.containsMatchIn(title) || otherLanguage.containsMatchIn(title) || words.any { it in setOf("en", "eng", "ja", "jpn", "ko", "kor") },
            isDefault)
    }

    private fun normalize(value: String?): String =
        Normalizer.normalize(value.orEmpty(), Normalizer.Form.NFKC).trim().lowercase(Locale.ROOT)
}
