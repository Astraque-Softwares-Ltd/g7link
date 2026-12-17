// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import app.g7link.android.elevated.AgentScreen.Outcome
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.util.Base64

class AgentScreenTest {
    private val habits = "com.example.habits"
    private val asking = "com.google.android.permissioncontroller"
    private val shot = byteArrayOf(1, 2, 3)
    private val save = ScreenElement("button", "Save 🏃", "disabled", 0.1f, 0.2f, 0.3f, 0.4f)

    private val typed = mutableListOf<String>()
    private var front: () -> String? = { habits }
    private var pictures = 0
    private var covers: () -> List<Cover> = { emptyList() }
    private var hidden = emptyList<Cover>()
    private val screen = AgentScreen(
        habits,
        covers = { covers() },
        front = { front() },
        input = { typed += it },
        size = { 1001 to 2001 },
        picture = { hide -> pictures++; hidden = hide(); shot },
        elements = { listOf(save) },
        answer = { _, _, _ -> },
        sleep = {},
    )

    private fun act(line: String) = screen.act(line.split(' '))

    @Test
    fun usesTheAppAndShowsIt() {
        val (outcome, picture, elements) = act("tap 0.5 0.25 0")
        assertEquals(Outcome.PICTURE, outcome)
        assertArrayEquals(shot, picture)
        assertEquals(listOf(save), elements)
        assertEquals(listOf("D 500.0 500.0", "U 500.0 500.0"), typed)
        typed.clear()

        val text = "two  words\nand a line"
        act("type ${Base64.getEncoder().encodeToString(text.toByteArray())}")
        act("scroll 0 1 0 3")
        act("back")
        assertEquals(listOf("T $text", "S 0.0 2000.0 0.0 3.0", "K 4"), typed)
    }

    @Test
    fun neitherSeesNorTouchesAnythingElse() {
        front = { asking }
        for (line in listOf("look", "tap 0.5 0.5 0", "type eA==", "scroll 0 0 0 1")) {
            val (outcome, picture, elements) = act(line)
            assertEquals(line, Outcome.OTHER_APP, outcome)
            assertNull(picture)
            assertEquals(emptyList<ScreenElement>(), elements)
        }
        assertEquals(emptyList<String>(), typed)
        assertEquals(0, pictures)
    }

    @Test
    fun backGetsOutOfWhatIsInFront() {
        front = { if (typed.isEmpty()) asking else habits }
        assertEquals(Outcome.PICTURE, act("back").first)
        assertEquals(listOf("K 4"), typed)
    }

    @Test
    fun aPictureTakenAsSomethingElseCameInFrontIsNotSent() {
        front = { if (pictures == 0) habits else asking }
        val (outcome, picture) = act("look")
        assertEquals(Outcome.OTHER_APP, outcome)
        assertNull(picture)
    }

    @Test
    fun whatCoversPartOfTheAppIsPaintedOverAndLeftAlone() {
        val suggestions = Cover(0, 500, 1001, 800)
        covers = { listOf(suggestions) }
        val (outcome, _, elements) = act("look")
        assertEquals(Outcome.PICTURE, outcome)
        assertEquals(listOf(suggestions), hidden)
        assertEquals(listOf("hidden", "button"), elements.map { it.role })
        assertEquals(Outcome.OTHER_APP, act("tap 0.5 0.3 0").first)
        assertEquals(Outcome.OTHER_APP, act("scroll 0.5 0.3 0 1").first)
        assertEquals(emptyList<String>(), typed)
        // Beside it, and typing into the app's own field, go on.
        assertEquals(Outcome.PICTURE, act("tap 0.5 0.9 0").first)
        assertEquals(Outcome.PICTURE, act("type eA==").first)
        covers = { listOf(suggestions.copy(focused = true)) }
        assertEquals(Outcome.OTHER_APP, act("type eA==").first)
        // All of it covered: there's nothing to show.
        covers = { listOf(Cover(0, 0, 1001, 2001)) }
        assertEquals(Outcome.OTHER_APP, act("look").first)
    }

    @Test
    fun whatCameWhileThePictureWasTakenIsPaintedOverToo() {
        val late = Cover(0, 0, 100, 100)
        covers = { if (pictures == 0) emptyList() else listOf(late) }
        assertEquals(Outcome.PICTURE, act("look").first)
        assertEquals(listOf(late), hidden)
    }

    @Test
    fun waitsForTheAppToOpenAndSaysWhenItClosed() {
        var asked = 0
        front = { if (++asked < 20) "" else habits }
        assertEquals(Outcome.PICTURE, act("look").first)
        front = { "" }
        assertEquals(Outcome.CLOSED, act("look").first)
    }

    @Test
    fun seesNothingWhenAndroidDoesNotSayWhatIsInFront() {
        front = { null }
        assertEquals(Outcome.FAILED, act("look").first)
        assertEquals(0, pictures)
    }

    @Test
    fun whatTheHelperSendsIsReadBack() {
        val sent = byteArrayOf(9, 9) + AgentScreen.pack(listOf(save, save.copy(text = "")), shot)
        val (elements, picture) = AgentScreen.unpack(sent, 2)
        assertEquals(listOf(save, save.copy(text = "")), elements)
        assertArrayEquals(shot, picture)
        assertEquals(0, AgentScreen.unpack(AgentScreen.pack(emptyList(), shot), 0).first.size)
    }

    @Test
    fun picturesAreScaledToWhatModelsTake() {
        assertEquals(1080 to 1500, AgentScreen.fit(1080, 1500))
        assertEquals(705 to 1568, AgentScreen.fit(1080, 2400))
        assertEquals(1568 to 705, AgentScreen.fit(2400, 1080))
    }
}
