// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.settings

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class LogoCreditsTest {
    @Test
    fun headingsParagraphsAndBulletsReadAsText() {
        val blocks = parseNotice(
            """
            # Trademarks

            ## Other marks

            The apps show **three** groups,
            each next to what it names.

            - **Phone makers' marks**, in the desktop app.
            - **Distributions' marks**, in the Android app,
              and on the desktop's Home card.
            Not a heading: #1
            ### Closing ###
            """.trimIndent(),
        )
        assertEquals(
            listOf(
                NoticeBlock.Heading(1, "Trademarks"),
                NoticeBlock.Heading(2, "Other marks"),
                NoticeBlock.Paragraph("The apps show three groups, each next to what it names."),
                NoticeBlock.Bullet("Phone makers' marks, in the desktop app."),
                NoticeBlock.Bullet("Distributions' marks, in the Android app, and on the desktop's Home card. Not a heading: #1"),
                NoticeBlock.Heading(3, "Closing"),
            ),
            blocks,
        )
    }

    @Test
    fun aTableRowIsAnEntryWithItsColumnsNamed() {
        val blocks = parseNotice(
            """
            Intro.
            | Mark | Owner | Files | Terms |
            |---|:---|---:|:-:|
            | Debian | SPI | `distros/debian.svg` | CC BY-SA 3.0 (https://creativecommons.org/licenses/by-sa/3.0/) |
            | Tux |  | `tux.png` | Larry Ewing \| The GIMP |
            After.
            """.trimIndent(),
        )
        assertEquals(
            listOf(
                NoticeBlock.Paragraph("Intro."),
                NoticeBlock.Entry(
                    "Debian",
                    listOf(
                        "Owner" to "SPI",
                        "Files" to "distros/debian.svg",
                        "Terms" to "CC BY-SA 3.0 (https://creativecommons.org/licenses/by-sa/3.0/)",
                    ),
                ),
                // An empty cell is left out; an escaped pipe is a pipe.
                NoticeBlock.Entry("Tux", listOf("Files" to "tux.png", "Terms" to "Larry Ewing | The GIMP")),
                NoticeBlock.Paragraph("After."),
            ),
            blocks,
        )
    }

    @Test
    fun aTableWithoutAHeaderRowKeepsEveryRow() {
        assertEquals(
            listOf(NoticeBlock.Entry("a", listOf("" to "b")), NoticeBlock.Entry("c", emptyList())),
            parseNotice("| a | b |\n| c |"),
        )
    }

    @Test
    fun inlineMarksGoAndAddressesStayWhole() {
        assertEquals("Pop!_OS, File:Fedora_icon_(2021).svg", plainInline("**Pop!_OS**, `File:Fedora_icon_(2021).svg`"))
        assertEquals("Arch (https://archlinux.org/art/)", plainInline("[Arch](https://archlinux.org/art/)"))
        assertEquals("https://example.org/", plainInline("[https://example.org/](https://example.org/)"))
        assertEquals(emptyList<NoticeBlock>(), parseNotice(""))
        assertEquals(emptyList<NoticeBlock>(), parseNotice("\n\r\n  \n"))
    }

    /** The file the app ships (android/app/build.gradle.kts copies it): every row reads, and no Markdown is left in the text. */
    @Test
    fun theShippedTrademarksFileReadsCleanly() {
        val file = listOf(File("../../TRADEMARKS.md"), File("../TRADEMARKS.md"), File("TRADEMARKS.md"))
            .firstOrNull { it.isFile }
            ?: error("Could not locate TRADEMARKS.md from ${File(".").absolutePath}")
        val blocks = parseNotice(file.readText())
        val entries = blocks.filterIsInstance<NoticeBlock.Entry>()
        assertTrue("it has the marks' tables", entries.size > 10)
        for (entry in entries) {
            assertTrue("a row has its mark's name", entry.title.isNotBlank())
            assertTrue("${entry.title} has its owner and more", entry.fields.isNotEmpty())
            assertTrue("${entry.title}'s fields are named", entry.fields.all { (label, _) -> label.isNotBlank() })
        }
        assertTrue("Tux's credit is there", entries.any { it.title.startsWith("Tux") && it.fields.any { (_, v) -> "Larry Ewing" in v } })
        val text = blocks.joinToString("\n") {
            when (it) {
                is NoticeBlock.Heading -> it.text
                is NoticeBlock.Paragraph -> it.text
                is NoticeBlock.Bullet -> it.text
                is NoticeBlock.Entry -> it.title + it.fields.joinToString { (l, v) -> "$l $v" }
            }
        }
        assertFalse("no bold marks left", "**" in text)
        assertFalse("no code marks left", "`" in text)
        assertFalse("no table rule left", "|---" in text)
    }
}
