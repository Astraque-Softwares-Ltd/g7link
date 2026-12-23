// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import app.g7link.android.R
import app.g7link.core.OfflineCause
import app.g7link.core.WhyOffline
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

class WhyOfflineTest {
    private fun why(cause: OfflineCause, ownNetOk: Boolean = false, onPeer: Boolean = false) =
        WhyOffline(cause, ownNetOk, onWifi = false, onPeer = onPeer)

    @Test
    fun `only the causes this phone can judge get a sentence`() {
        val forTheList = setOf(
            OfflineCause.OWN_NO_ROUTE,
            OfflineCause.OWN_ASLEEP,
            OfflineCause.OWN_APP_CLOSED,
            OfflineCause.PEER_NO_NETWORK,
            OfflineCause.PEER_MOBILE_DATA,
            OfflineCause.PEER_OTHER_NETWORK,
            OfflineCause.PEER_NO_ROUTE,
            OfflineCause.UNKNOWN,
        )
        for (cause in OfflineCause.values()) {
            assertEquals(cause.name, cause in forTheList, whySentence(why(cause), awayMode = false) == null)
        }
    }

    @Test
    fun `nothing says Connect over mobile data is off here while it's on`() {
        assertEquals(R.string.why_mobile_data, whySentence(why(OfflineCause.OWN_MOBILE_DATA), awayMode = false))
        assertNull(whySentence(why(OfflineCause.OWN_MOBILE_DATA), awayMode = true))
        assertEquals(R.string.why_peer_asleep, whySentence(why(OfflineCause.PEER_ASLEEP), awayMode = true))
    }

    @Test
    fun `over the internet only, the switch named is the one that's off`() {
        val here = why(OfflineCause.INTERNET_ONLY, onPeer = false)
        assertEquals(R.string.why_internet_only, whySentence(here, awayMode = false))
        assertTrue("the button goes to it", namesOwnAwaySwitch(here, awayMode = false))

        val there = why(OfflineCause.INTERNET_ONLY, onPeer = true)
        assertEquals(R.string.why_internet_only_there, whySentence(there, awayMode = true))
        assertFalse("nothing to open here", namesOwnAwaySwitch(there, awayMode = true))
    }

    @Test
    fun `a switch flipped since the reason was judged is never misnamed`() {
        val here = why(OfflineCause.INTERNET_ONLY, onPeer = false)
        assertNull("it's on here now, and the PC's isn't known", whySentence(here, awayMode = true))
        assertFalse(namesOwnAwaySwitch(here, awayMode = true))

        val there = why(OfflineCause.INTERNET_ONLY, onPeer = true)
        assertEquals("now off here too", R.string.why_internet_only, whySentence(there, awayMode = false))
        assertTrue(namesOwnAwaySwitch(there, awayMode = false))
    }

    @Test
    fun `on mobile data with the switch off, the button goes to it`() {
        val mobile = why(OfflineCause.OWN_MOBILE_DATA)
        assertTrue(namesOwnAwaySwitch(mobile, awayMode = false))
        assertFalse("it's on now", namesOwnAwaySwitch(mobile, awayMode = true))
    }

    @Test
    fun `no other reason gets the button`() {
        val aboutTheSwitch = setOf(OfflineCause.OWN_MOBILE_DATA, OfflineCause.INTERNET_ONLY)
        for (cause in OfflineCause.values().filter { it !in aboutTheSwitch }) {
            for (awayMode in listOf(false, true)) {
                assertFalse(cause.name, namesOwnAwaySwitch(why(cause), awayMode))
            }
        }
    }

    @Test
    fun `the phone's network is called fine only when it was checked`() {
        assertEquals(R.string.why_silence, whySentence(why(OfflineCause.SILENCE), awayMode = false))
        assertEquals(R.string.why_silence_net_ok, whySentence(why(OfflineCause.SILENCE, ownNetOk = true), awayMode = false))
    }

    @Test
    fun `every cause has a label of its own in the list`() {
        val labels = OfflineCause.values().map(::dropLabelRes)
        assertEquals(labels.size, labels.toSet().size)
    }

    @Test
    fun `a length is said in its two largest units`() {
        assertEquals(DropLength(R.string.why_length_s, 0), dropLength(100L, 90L))
        assertEquals(DropLength(R.string.why_length_s, 59), dropLength(0L, 59L))
        assertEquals(DropLength(R.string.why_length_min, 1), dropLength(0L, 60L))
        assertEquals(DropLength(R.string.why_length_min, 59), dropLength(0L, 3_599L))
        assertEquals(DropLength(R.string.why_length_h_min, 1, 0), dropLength(0L, 3_600L))
        assertEquals(DropLength(R.string.why_length_h_min, 23, 59), dropLength(0L, 86_399L))
        assertEquals(DropLength(R.string.why_length_d_h, 1, 0), dropLength(0L, 86_400L))
        assertEquals(DropLength(R.string.why_length_d_h, 30, 2), dropLength(0L, 30L * 86_400L + 7_200L))
    }

    private val res: File = listOf(File("src/main/res"), File("app/src/main/res"), File("android/app/src/main/res"))
        .firstOrNull { it.isDirectory }
        ?: error("Could not locate src/main/res from ${File(".").absolutePath}")

    private fun strings(folder: String): Map<String, String> {
        val doc = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(File(res, "$folder/strings.xml"))
        val nodes = doc.getElementsByTagName("string")
        return (0 until nodes.length).associate { i ->
            val el = nodes.item(i) as Element
            el.getAttribute("name") to el.textContent
        }
    }

    private fun placeholders(text: String): List<String> =
        Regex("%\\d+\\\$[sd]").findAll(text).map { it.value }.sorted().toList()

    @Test
    fun `every language says each reason in its own words`() {
        val english = strings("values")
        val reasons = english.keys.filter { it.startsWith("why_") }
        assertTrue(reasons.isNotEmpty())
        val folders = res.listFiles { f -> f.name.startsWith("values-") && File(f, "strings.xml").isFile }.orEmpty()
        assertTrue("the six translated folders", folders.size >= 6)
        for (folder in listOf("values") + folders.map { it.name }) {
            val said = strings(folder)
            for (name in reasons) {
                val text = said[name].orEmpty()
                assertTrue("$folder/$name is missing", text.isNotBlank())
                assertEquals("$folder/$name placeholders", placeholders(english.getValue(name)), placeholders(text))
                // Units are the same in some languages.
                if (folder != "values" && !name.startsWith("why_length_")) {
                    assertNotEquals("$folder/$name is still English", english.getValue(name), text)
                }
            }
            // The switch is called what Settings calls it.
            val switch = said.getValue("guide_away_title")
            for (name in listOf("why_mobile_data", "why_internet_only", "why_internet_only_there")) {
                assertTrue("$folder/$name names “$switch”", switch in said.getValue(name))
            }
        }
    }
}
