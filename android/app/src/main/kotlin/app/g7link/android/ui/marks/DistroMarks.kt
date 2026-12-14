// SPDX-License-Identifier: GPL-3.0-or-later
// Generated from assets/marks/marks.json by `cargo xtask marks`. Do not edit.
package app.g7link.android.ui.marks

import androidx.annotation.DrawableRes
import app.g7link.android.R

/**
 * One of a mark's two slots, its symbol or its wordmark: the drawable for each theme, null where
 * that theme has no file (the other theme's is then drawn on a plate), and the drawn file's width
 * over height.
 */
internal class MarkSlot(
    val aspect: Float,
    @DrawableRes private val light: Int?,
    @DrawableRes private val dark: Int?,
) {
    /** The drawable for a dark or a light theme, or null when that theme has no file. */
    @DrawableRes
    fun drawable(dark: Boolean): Int? = if (dark) this.dark else light
}

/**
 * A Linux distribution's official mark (plans/device-marks.md), rendered from assets/marks/distros.
 * [token] is a PC's `distro` on the wire; [TUX], for a Linux PC without one, never is. [name] is the
 * owner's, never translated.
 */
internal class DistroMark private constructor(
    val token: String,
    val name: String,
    val symbol: MarkSlot?,
    val wordmark: MarkSlot?,
) {
    companion object {
        /** Linux's own mark, for a Linux PC whose distribution has none here. */
        val TUX = DistroMark(
            "tux",
            "Tux",
            symbol = MarkSlot(0.844f, R.drawable.mark_distro_tux, R.drawable.mark_distro_tux),
            wordmark = null,
        )

        /** Every distribution with a mark. */
        val ALL: List<DistroMark> = listOf(
            DistroMark(
                "ubuntu",
                "Ubuntu",
                symbol = MarkSlot(1f, R.drawable.mark_distro_ubuntu, R.drawable.mark_distro_ubuntu),
                wordmark = null,
            ),
            DistroMark(
                "debian",
                "Debian",
                symbol = MarkSlot(0.803f, R.drawable.mark_distro_debian, null),
                wordmark = null,
            ),
            DistroMark(
                "fedora",
                "Fedora",
                symbol = MarkSlot(1f, R.drawable.mark_distro_fedora, R.drawable.mark_distro_fedora),
                wordmark = null,
            ),
            DistroMark(
                "arch",
                "Arch Linux",
                symbol = null,
                wordmark = MarkSlot(3.009f, R.drawable.mark_distro_arch_wordmark, R.drawable.mark_distro_arch_wordmark_dark),
            ),
            DistroMark(
                "manjaro",
                "Manjaro",
                symbol = MarkSlot(1f, R.drawable.mark_distro_manjaro, R.drawable.mark_distro_manjaro),
                wordmark = null,
            ),
            DistroMark(
                "linuxmint",
                "Linux Mint",
                symbol = MarkSlot(1f, R.drawable.mark_distro_linuxmint, R.drawable.mark_distro_linuxmint),
                wordmark = null,
            ),
            DistroMark(
                "popos",
                "Pop!_OS",
                symbol = null,
                wordmark = MarkSlot(1.446f, R.drawable.mark_distro_popos_wordmark, null),
            ),
            DistroMark(
                "opensuse",
                "openSUSE",
                symbol = MarkSlot(1.543f, R.drawable.mark_distro_opensuse, R.drawable.mark_distro_opensuse),
                wordmark = null,
            ),
            DistroMark(
                "nixos",
                "NixOS",
                symbol = MarkSlot(1.077f, R.drawable.mark_distro_nixos, R.drawable.mark_distro_nixos),
                wordmark = null,
            ),
            DistroMark(
                "endeavouros",
                "EndeavourOS",
                symbol = MarkSlot(1.156f, R.drawable.mark_distro_endeavouros, R.drawable.mark_distro_endeavouros),
                wordmark = null,
            ),
            DistroMark(
                "elementary",
                "elementary OS",
                symbol = MarkSlot(1f, R.drawable.mark_distro_elementary, null),
                wordmark = null,
            ),
            DistroMark(
                "zorin",
                "Zorin OS",
                symbol = MarkSlot(1.154f, R.drawable.mark_distro_zorin, R.drawable.mark_distro_zorin),
                wordmark = null,
            ),
            DistroMark(
                "kali",
                "Kali Linux",
                symbol = MarkSlot(1f, R.drawable.mark_distro_kali, R.drawable.mark_distro_kali_dark),
                wordmark = null,
            ),
            DistroMark(
                "gentoo",
                "Gentoo",
                symbol = null,
                wordmark = MarkSlot(3.47f, R.drawable.mark_distro_gentoo_wordmark, null),
            ),
            DistroMark(
                "void",
                "Void",
                symbol = null,
                wordmark = MarkSlot(1.213f, R.drawable.mark_distro_void_wordmark, null),
            ),
            DistroMark(
                "alpine",
                "Alpine Linux",
                symbol = null,
                wordmark = MarkSlot(4.111f, R.drawable.mark_distro_alpine_wordmark, null),
            ),
            DistroMark(
                "rhel",
                "Red Hat Enterprise Linux",
                symbol = null,
                wordmark = MarkSlot(4.146f, R.drawable.mark_distro_rhel_wordmark, null),
            ),
            DistroMark(
                "centos",
                "CentOS",
                symbol = MarkSlot(1f, R.drawable.mark_distro_centos, R.drawable.mark_distro_centos),
                wordmark = null,
            ),
            DistroMark(
                "rocky",
                "Rocky Linux",
                symbol = MarkSlot(1f, R.drawable.mark_distro_rocky, R.drawable.mark_distro_rocky),
                wordmark = null,
            ),
            DistroMark(
                "almalinux",
                "AlmaLinux",
                symbol = MarkSlot(1.022f, R.drawable.mark_distro_almalinux, R.drawable.mark_distro_almalinux),
                wordmark = null,
            ),
            DistroMark(
                "garuda",
                "Garuda Linux",
                symbol = null,
                wordmark = MarkSlot(1f, R.drawable.mark_distro_garuda_wordmark, R.drawable.mark_distro_garuda_wordmark),
            ),
            DistroMark(
                "cachyos",
                "CachyOS",
                symbol = MarkSlot(1f, R.drawable.mark_distro_cachyos, R.drawable.mark_distro_cachyos),
                wordmark = null,
            ),
            DistroMark(
                "nobara",
                "Nobara",
                symbol = MarkSlot(1.062f, R.drawable.mark_distro_nobara, R.drawable.mark_distro_nobara),
                wordmark = null,
            ),
            DistroMark(
                "bazzite",
                "Bazzite",
                symbol = MarkSlot(1f, R.drawable.mark_distro_bazzite, R.drawable.mark_distro_bazzite),
                wordmark = null,
            ),
            DistroMark(
                "kdeneon",
                "KDE neon",
                symbol = MarkSlot(1f, R.drawable.mark_distro_kdeneon, R.drawable.mark_distro_kdeneon),
                wordmark = null,
            ),
            DistroMark(
                "mxlinux",
                "MX Linux",
                symbol = MarkSlot(1.104f, R.drawable.mark_distro_mxlinux, R.drawable.mark_distro_mxlinux),
                wordmark = null,
            ),
            DistroMark(
                "solus",
                "Solus",
                symbol = MarkSlot(1f, R.drawable.mark_distro_solus, R.drawable.mark_distro_solus),
                wordmark = null,
            ),
            DistroMark(
                "deepin",
                "deepin",
                symbol = null,
                wordmark = MarkSlot(3.905f, R.drawable.mark_distro_deepin_wordmark, R.drawable.mark_distro_deepin_wordmark),
            ),
            DistroMark(
                "steamos",
                "SteamOS",
                symbol = null,
                wordmark = MarkSlot(3.75f, R.drawable.mark_distro_steamos_wordmark, null),
            ),
            DistroMark(
                "slackware",
                "Slackware",
                symbol = null,
                wordmark = MarkSlot(4.662f, R.drawable.mark_distro_slackware_wordmark, null),
            ),
        )

        private val byToken: Map<String, DistroMark> = ALL.associateBy { it.token }

        /** The mark for a PC's `distro` token, or null for none or an unlisted one. */
        fun of(token: String?): DistroMark? = token?.let { byToken[it] }
    }
}
