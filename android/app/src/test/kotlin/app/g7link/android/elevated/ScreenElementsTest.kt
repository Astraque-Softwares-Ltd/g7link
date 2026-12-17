// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreenElementsTest {
    private fun node(
        kind: String = "android.view.View",
        text: String = "",
        taps: Boolean = false,
        edits: Boolean = false,
        checked: Boolean? = null,
        children: List<ScreenNode> = emptyList(),
        box: IntArray = intArrayOf(0, 0, 100, 100),
    ) = ScreenNode(
        kind = kind, text = text, taps = taps, edits = edits, checked = checked, children = children,
        left = box[0], top = box[1], right = box[2], bottom = box[3],
    )

    private fun of(vararg roots: ScreenNode) = ScreenElements.of(roots.toList(), 200, 400)

    private fun names(vararg roots: ScreenNode) = of(*roots).map { "${it.role} ${it.text}".trim() }

    @Test
    fun onlyAnothersWindowsOverTheAppCoverIt() {
        fun window(pkg: String?, layer: Int) = ScreenWindow(pkg, layer, Cover(layer, 0, 10, 10))
        val windows = listOf(window("home", 0), window("app", 1), window("android", 2), window("app", 3), window(null, 4))
        assertEquals(listOf(2, 4), ScreenWindow.covers(windows, "app").map { it.left })
        assertEquals(emptyList<Cover>(), ScreenWindow.covers(windows, "other"))
    }

    @Test
    fun aRowIsNamedByTheWordsInItOnce() {
        val row = node(
            taps = true,
            children = listOf(
                node(text = "Run 5 km"),
                node(children = listOf(node(text = "Daily"))),
                node(kind = "android.widget.CheckBox", text = "Done", checked = false),
            ),
        )
        assertEquals(
            listOf("text Habits", "button Run 5 km, Daily", "checkbox Done"),
            names(node(children = listOf(node(text = "Habits"), row))),
        )
        assertEquals("not checked", of(row).last().state)
    }

    @Test
    fun whatAButtonSaysBesidesItsNameIsTold() {
        val card = node(text = "Open", taps = true, children = listOf(node(text = "Open"), node(text = "3 new")))
        assertEquals(listOf("button Open", "text 3 new"), names(card))
    }

    @Test
    fun aFieldTellsWhatWasTypedOrWhatItAsksFor() {
        val typed = node(text = "Run", edits = true)
        val empty = ScreenNode(hint = "Name", edits = true, focused = true, right = 50, bottom = 50)
        val secret = ScreenNode(text = "hunter2", hint = "Password", edits = true, password = true, right = 50, bottom = 50)
        assertEquals(listOf("field Run", "field Name", "field Password"), names(typed, empty, secret))
        assertEquals(listOf("", "empty, focused", "password"), of(typed, empty, secret).map { it.state })
        assertTrue(of(secret).none { "hunter2" in it.toString() })
    }

    @Test
    fun placesAreFractionsOfTheWindowAndOffItNothing() {
        val half = of(node(text = "a", box = intArrayOf(-50, 100, 100, 300))).single()
        assertEquals(listOf(0f, 0.25f, 0.5f, 0.5f), listOf(half.x, half.y, half.w, half.h))
        assertEquals(emptyList<ScreenElement>(), of(node(text = "a", box = intArrayOf(0, 400, 100, 500))))
        assertEquals(emptyList<ScreenElement>(), ScreenElements.of(listOf(node(text = "a")), 0, 0))
    }

    @Test
    fun onlySoManyAndOnlySoLong() {
        assertEquals(ScreenElements.MAX, of(node(children = List(500) { node(text = "row $it") })).size)
        // Cut within an emoji: the half that's left isn't text any more.
        assertEquals("a".repeat(119), of(node(text = "a".repeat(119) + "🏃")).single().text)
    }
}
