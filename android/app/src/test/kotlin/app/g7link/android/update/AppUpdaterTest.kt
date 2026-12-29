// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.update

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppUpdaterTest {
    @Test
    fun versionsCompare() {
        assertTrue(AppUpdater.isNewer("0.1.0", "0.0.1"))
        assertTrue(AppUpdater.isNewer("1.0", "0.9.9"))
        assertTrue(AppUpdater.isNewer("0.2.0", "0.2.0-beta.1"))
        assertTrue(AppUpdater.isNewer("0.2.0-beta.2", "0.2.0-beta.1"))
        assertFalse(AppUpdater.isNewer("0.0.1", "0.0.1"))
        assertFalse(AppUpdater.isNewer("0.0.1", "0.1.0"))
        assertFalse(AppUpdater.isNewer("garbage", "0.1.0"))
        assertFalse(AppUpdater.isNewer("0.1.0-", "0.0.1"))
    }

    @Test
    fun nightliesSortByNumberBetweenReleases() {
        // Numbers, not text: 10 comes after 9.
        assertTrue(AppUpdater.isNewer("0.1.5-nightly.10", "0.1.5-nightly.9"))
        assertFalse(AppUpdater.isNewer("0.1.5-nightly.9", "0.1.5-nightly.10"))
        assertTrue(AppUpdater.isNewer("0.1.5-nightly.1", "0.1.4"))
        assertTrue(AppUpdater.isNewer("0.1.5", "0.1.5-nightly.42"))
        assertFalse(AppUpdater.isNewer("0.1.5-nightly.42", "0.1.5"))
        assertEquals(0, AppUpdater.compareVersions("0.1.5+abc", "0.1.5+def"))
        assertEquals(42, AppUpdater.nightlyBuild("0.1.5-nightly.42"))
        assertNull(AppUpdater.nightlyBuild("0.1.5"))
        assertNull(AppUpdater.nightlyBuild("0.2.0-beta.1"))
    }

    private fun feed(channel: String, version: String, files: String): org.json.JSONObject = org.json.JSONObject(
        """{"schema":1,"channel":"$channel","version":"$version","name":"Amber Clover",
            "notes":"https://github.com/Astraque-Softwares-Ltd/g7link/releases/tag/v$version","files":[$files]}""",
    )

    private fun apk(version: String, url: String = "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/v$version/G7Link-$version-android.apk") =
        """{"name":"G7Link-$version-android.apk","url":"$url","sha256":"${"A".repeat(64)}","size":1}"""

    @Test
    fun aGoodFeedGivesAnUpdateWithItsHashAndName() {
        val checked = AppUpdater.checkedFeed(feed("nightly", "0.1.5-nightly.7", apk("0.1.5-nightly.7")), AppUpdater.Channel.Nightly)
        val update = AppUpdater.feedUpdate(checked, "0.1.5-nightly.6")!!
        assertEquals("0.1.5-nightly.7", update.version)
        assertEquals("a".repeat(64), update.sha256)
        assertEquals("Amber Clover", update.name)
        assertNull(update.sumsUrl)
        // Not newer: nothing to install.
        assertNull(AppUpdater.feedUpdate(checked, "0.1.5-nightly.7"))
    }

    @Test
    fun whatAFeedSaysIsNewComesAlongWithTheSize() {
        val feed = feed("stable", "0.1.5", apk("0.1.5"))
        assertEquals(emptyList<AppUpdater.NewsLine>(), AppUpdater.feedUpdate(feed, "0.1.4")!!.news)
        assertEquals(1L, AppUpdater.feedUpdate(feed, "0.1.4")!!.size)
        val lines = org.json.JSONArray()
            .put(org.json.JSONObject("""{"kind":"added","text":"Auto-zoom"}"""))
            .put(org.json.JSONObject("""{"kind":"fixed","text":"a\u0007b"}"""))
            .put("not a line")
            .put(org.json.JSONObject().put("kind", "fixed").put("text", "x".repeat(5000)))
        repeat(9) { lines.put(org.json.JSONObject().put("kind", "fixed").put("text", "Fix $it")) }
        val news = AppUpdater.feedUpdate(feed.put("news", lines), "0.1.4")!!.news
        assertEquals(5, news.size)
        assertEquals(AppUpdater.NewsLine("added", "Auto-zoom"), news[0])
        assertEquals("Fix 0", news[1].text)
    }

    @Test
    fun feedsMustMatchTheirChannel() {
        fun fails(block: () -> Unit) = assertTrue(runCatching(block).isFailure)
        fails { AppUpdater.checkedFeed(feed("stable", "0.1.5-nightly.7", ""), AppUpdater.Channel.Nightly) }
        fails { AppUpdater.checkedFeed(feed("nightly", "0.1.5", ""), AppUpdater.Channel.Nightly) }
        fails { AppUpdater.checkedFeed(feed("stable", "latest", ""), AppUpdater.Channel.Stable) }
        fails { AppUpdater.checkedFeed(feed("stable", "0.1.5", "").put("schema", 2), AppUpdater.Channel.Stable) }
    }

    @Test
    fun filesFromElsewhereAreDropped() {
        val files = listOf(
            apk("0.1.5", url = "https://evil.example/G7Link-0.1.5-android.apk"),
            apk("0.1.5", url = "https://github.com/Astraque-Softwares-Ltd/g7link/releases/download/../../x.apk"),
        ).joinToString(",")
        val checked = AppUpdater.checkedFeed(feed("stable", "0.1.5", files), AppUpdater.Channel.Stable)
        assertEquals(0, checked.getJSONArray("files").length())
        assertNull(AppUpdater.feedUpdate(checked, "0.1.4"))
    }

    @Test
    fun aLookWhenTheAppOpensShowsAnUpdateAndKeepsWhatWaits() {
        fun update(version: String) = AppUpdater.Update(version, "", "", "", null)
        val new = update("0.1.6")
        for (state in listOf(AppUpdater.State.Idle, AppUpdater.State.UpToDate, AppUpdater.State.Failed(null, AppUpdater.Reason.Offline))) {
            assertEquals(AppUpdater.State.Available(new), AppUpdater.looked(state, new))
            assertEquals(AppUpdater.State.UpToDate, AppUpdater.looked(state, null))
        }
        val shown = AppUpdater.State.Available(update("0.1.5"))
        assertEquals("the same one again changes nothing", shown, AppUpdater.looked(shown, update("0.1.5")))
        assertEquals(AppUpdater.State.Available(new), AppUpdater.looked(shown, new))
        assertEquals("taken back", AppUpdater.State.UpToDate, AppUpdater.looked(shown, null))
        val waiting = listOf(
            AppUpdater.State.NeedsPermission(update("0.1.5")),
            AppUpdater.State.Failed(update("0.1.5"), AppUpdater.Reason.Install),
        )
        for (state in waiting) {
            assertEquals(state, AppUpdater.looked(state, update("0.1.5")))
            assertEquals(state, AppUpdater.looked(state, null))
            assertEquals(AppUpdater.State.Available(new), AppUpdater.looked(state, new))
        }
    }

    @Test
    fun theChannelComesFromTheVersion() {
        assertEquals(AppUpdater.Channel.Nightly, AppUpdater.channelOf("0.1.5-nightly.3"))
        assertEquals(AppUpdater.Channel.Stable, AppUpdater.channelOf("0.1.5"))
        assertFalse(AppUpdater.isPlainName("../x.apk"))
        assertTrue(AppUpdater.isPlainName("G7Link-0.1.5-android.apk"))
    }

    @Test
    fun findsTheApkHash() {
        val hash = "a".repeat(64)
        val sums = "$hash  G7Link-9.0.0-android.apk\n${"b".repeat(64)}  G7Link-9.0.0-x86_64.AppImage\n"
        assertEquals(hash, AppUpdater.listedHash(sums, "G7Link-9.0.0-android.apk"))
        assertNull(AppUpdater.listedHash(sums, "missing.apk"))
        assertEquals("c".repeat(64), AppUpdater.listedHash("${"C".repeat(64)} *x.apk", "x.apk"))
        assertNull(AppUpdater.listedHash("${"z".repeat(64)}  x.apk", "x.apk"))
        assertNull(AppUpdater.listedHash("${"../".repeat(21)}a  x.apk", "x.apk"))
    }

    @Test
    fun readsTheFullSizeFromContentRange() {
        assertEquals(49_362_916L, AppUpdater.rangeTotal("bytes 1048576-49362915/49362916"))
        assertNull(AppUpdater.rangeTotal("bytes 0-99/*"))
        assertNull(AppUpdater.rangeTotal(null))
        assertNull(AppUpdater.rangeTotal("garbage"))
    }
}
