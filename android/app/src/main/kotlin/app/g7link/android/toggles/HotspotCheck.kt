// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.toggles

/**
 * Whether the hotspot came on after a PC asked for it. Elevated's helper takes the
 * command without saying how it went, so the hotspot itself is looked at a little
 * later ([lookLater], [CHECK_AFTER_MS] on), and one that's still off is asked of
 * the user ([ask]).
 */
internal class HotspotCheck(
    private val isOn: () -> Boolean?,
    private val ask: () -> Unit,
    private val lookLater: (() -> Unit) -> Unit,
) {
    private var asked = 0

    /** A PC asked for the hotspot [on] or off, and the helper took it ([taken]) or isn't there. */
    @Synchronized
    fun requested(on: Boolean, taken: Boolean) {
        // The newest request counts: turned off since, there's nothing to ask for.
        val request = ++asked
        when {
            !on -> Unit
            !taken -> ask()
            else -> lookLater { look(request) }
        }
    }

    @Synchronized
    private fun look(request: Int) {
        // Null is a phone that doesn't say: nothing to go by.
        if (request == asked && isOn() == false) ask()
    }

    companion object {
        /** The helper gives Android ten seconds, then tries the older commands. */
        const val CHECK_AFTER_MS = 13_000L
    }
}
