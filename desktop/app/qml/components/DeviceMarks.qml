// SPDX-License-Identifier: GPL-3.0-or-later
// Generated from assets/marks/marks.json by `cargo xtask marks`. Do not edit.
pragma Singleton
import QtQuick

// The phone makers' and Linux distributions' marks (plans/device-marks.md),
// drawn by DeviceMark. For each token: its owner's name for it, never
// translated, and its two slots. A slot is null, or the file for each theme
// (null where that theme has none: the other theme's file is then drawn on
// a plate) and the drawn file's width over height.
QtObject {
    readonly property var makers: ({
        "google": {
            name: "Google",
            symbol: { light: "qrc:/marks/makers/google.svg", dark: "qrc:/marks/makers/google.svg", aspect: 1 },
            wordmark: null
        },
        "samsung": {
            name: "Samsung",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/samsung.wordmark.png", dark: "qrc:/marks/makers/samsung.wordmark.dark.png", aspect: 3.765 }
        },
        "xiaomi": {
            name: "Xiaomi",
            symbol: { light: "qrc:/marks/makers/xiaomi.svg", dark: "qrc:/marks/makers/xiaomi.svg", aspect: 1 },
            wordmark: null
        },
        "redmi": {
            name: "Redmi",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/redmi.wordmark.svg", dark: null, aspect: 4.01 }
        },
        "poco": {
            name: "POCO",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/poco.wordmark.svg", dark: "qrc:/marks/makers/poco.wordmark.svg", aspect: 1.767 }
        },
        "oppo": {
            name: "OPPO",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/oppo.wordmark.svg", dark: null, aspect: 4.206 }
        },
        "realme": {
            name: "realme",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/realme.wordmark.svg", dark: "qrc:/marks/makers/realme.wordmark.svg", aspect: 3.2 }
        },
        "vivo": {
            name: "vivo",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/vivo.wordmark.svg", dark: "qrc:/marks/makers/vivo.wordmark.svg", aspect: 3.82 }
        },
        "huawei": {
            name: "HUAWEI",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/huawei.wordmark.svg", dark: null, aspect: 4.444 }
        },
        "honor": {
            name: "HONOR",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/honor.wordmark.svg", dark: null, aspect: 3.833 }
        },
        "motorola": {
            name: "Motorola",
            symbol: { light: null, dark: "qrc:/marks/makers/motorola.dark.svg", aspect: 1 },
            wordmark: null
        },
        "nokia": {
            name: "Nokia",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/nokia.wordmark.svg", dark: null, aspect: 5.926 }
        },
        "hmd": {
            name: "HMD",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/hmd.wordmark.svg", dark: null, aspect: 2.333 }
        },
        "sony": {
            name: "Sony",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/sony.wordmark.svg", dark: null, aspect: 5.682 }
        },
        "asus": {
            name: "ASUS",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/asus.wordmark.svg", dark: null, aspect: 4.762 }
        },
        "nothing": {
            name: "Nothing",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/nothing.wordmark.svg", dark: null, aspect: 5.569 }
        },
        "fairphone": {
            name: "Fairphone",
            symbol: null,
            wordmark: { light: null, dark: "qrc:/marks/makers/fairphone.wordmark.dark.svg", aspect: 4.458 }
        },
        "tecno": {
            name: "TECNO",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/tecno.wordmark.svg", dark: "qrc:/marks/makers/tecno.wordmark.svg", aspect: 4.967 }
        },
        "infinix": {
            name: "Infinix",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/infinix.wordmark.svg", dark: null, aspect: 4.597 }
        },
        "itel": {
            name: "itel",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/itel.wordmark.svg", dark: "qrc:/marks/makers/itel.wordmark.svg", aspect: 2 }
        },
        "zte": {
            name: "ZTE",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/zte.wordmark.svg", dark: null, aspect: 2.787 }
        },
        "nubia": {
            name: "nubia",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/nubia.wordmark.svg", dark: "qrc:/marks/makers/nubia.wordmark.svg", aspect: 1.667 }
        },
        "lenovo": {
            name: "Lenovo",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/lenovo.wordmark.svg", dark: "qrc:/marks/makers/lenovo.wordmark.svg", aspect: 4.762 }
        },
        "oneplus": {
            name: "OnePlus",
            symbol: { light: "qrc:/marks/makers/oneplus.png", dark: "qrc:/marks/makers/oneplus.png", aspect: 1 },
            wordmark: null
        },
        "iqoo": {
            name: "iQOO",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/iqoo.wordmark.svg", dark: null, aspect: 4.228 }
        },
        "tcl": {
            name: "TCL",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/tcl.wordmark.svg", dark: "qrc:/marks/makers/tcl.wordmark.svg", aspect: 1.677 }
        },
        "sharp": {
            name: "Sharp",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/sharp.wordmark.svg", dark: "qrc:/marks/makers/sharp.wordmark.svg", aspect: 7.018 }
        },
        "meizu": {
            name: "Meizu",
            symbol: null,
            wordmark: { light: "qrc:/marks/makers/meizu.wordmark.svg", dark: "qrc:/marks/makers/meizu.wordmark.svg", aspect: 5.556 }
        }
    })
    readonly property var distros: ({
        "ubuntu": {
            name: "Ubuntu",
            symbol: { light: "qrc:/marks/distros/ubuntu.svg", dark: "qrc:/marks/distros/ubuntu.svg", aspect: 1 },
            wordmark: null
        },
        "debian": {
            name: "Debian",
            symbol: { light: "qrc:/marks/distros/debian.svg", dark: null, aspect: 0.803 },
            wordmark: null
        },
        "fedora": {
            name: "Fedora",
            symbol: { light: "qrc:/marks/distros/fedora.svg", dark: "qrc:/marks/distros/fedora.svg", aspect: 1 },
            wordmark: null
        },
        "arch": {
            name: "Arch Linux",
            symbol: null,
            wordmark: { light: "qrc:/marks/distros/arch.wordmark.svg", dark: "qrc:/marks/distros/arch.wordmark.dark.svg", aspect: 3.009 }
        },
        "manjaro": {
            name: "Manjaro",
            symbol: { light: "qrc:/marks/distros/manjaro.svg", dark: "qrc:/marks/distros/manjaro.svg", aspect: 1 },
            wordmark: null
        },
        "linuxmint": {
            name: "Linux Mint",
            symbol: { light: "qrc:/marks/distros/linuxmint.svg", dark: "qrc:/marks/distros/linuxmint.svg", aspect: 1 },
            wordmark: null
        },
        "popos": {
            name: "Pop!_OS",
            symbol: null,
            wordmark: { light: "qrc:/marks/distros/popos.wordmark.svg", dark: null, aspect: 1.446 }
        },
        "opensuse": {
            name: "openSUSE",
            symbol: { light: "qrc:/marks/distros/opensuse.svg", dark: "qrc:/marks/distros/opensuse.svg", aspect: 1.543 },
            wordmark: null
        },
        "nixos": {
            name: "NixOS",
            symbol: { light: "qrc:/marks/distros/nixos.svg", dark: "qrc:/marks/distros/nixos.svg", aspect: 1.077 },
            wordmark: null
        },
        "endeavouros": {
            name: "EndeavourOS",
            symbol: { light: "qrc:/marks/distros/endeavouros.svg", dark: "qrc:/marks/distros/endeavouros.svg", aspect: 1.156 },
            wordmark: null
        },
        "elementary": {
            name: "elementary OS",
            symbol: { light: "qrc:/marks/distros/elementary.svg", dark: null, aspect: 1 },
            wordmark: null
        },
        "zorin": {
            name: "Zorin OS",
            symbol: { light: "qrc:/marks/distros/zorin.svg", dark: "qrc:/marks/distros/zorin.svg", aspect: 1.154 },
            wordmark: null
        },
        "kali": {
            name: "Kali Linux",
            symbol: { light: "qrc:/marks/distros/kali.svg", dark: "qrc:/marks/distros/kali.dark.svg", aspect: 1 },
            wordmark: null
        },
        "gentoo": {
            name: "Gentoo",
            symbol: null,
            wordmark: { light: "qrc:/marks/distros/gentoo.wordmark.svg", dark: null, aspect: 3.47 }
        },
        "void": {
            name: "Void",
            symbol: null,
            wordmark: { light: "qrc:/marks/distros/void.wordmark.svg", dark: null, aspect: 1.213 }
        },
        "alpine": {
            name: "Alpine Linux",
            symbol: null,
            wordmark: { light: "qrc:/marks/distros/alpine.wordmark.svg", dark: null, aspect: 4.111 }
        },
        "rhel": {
            name: "Red Hat Enterprise Linux",
            symbol: null,
            wordmark: { light: "qrc:/marks/distros/rhel.wordmark.svg", dark: null, aspect: 4.146 }
        },
        "centos": {
            name: "CentOS",
            symbol: { light: "qrc:/marks/distros/centos.svg", dark: "qrc:/marks/distros/centos.svg", aspect: 1 },
            wordmark: null
        },
        "rocky": {
            name: "Rocky Linux",
            symbol: { light: "qrc:/marks/distros/rocky.svg", dark: "qrc:/marks/distros/rocky.svg", aspect: 1 },
            wordmark: null
        },
        "almalinux": {
            name: "AlmaLinux",
            symbol: { light: "qrc:/marks/distros/almalinux.svg", dark: "qrc:/marks/distros/almalinux.svg", aspect: 1.022 },
            wordmark: null
        },
        "garuda": {
            name: "Garuda Linux",
            symbol: null,
            wordmark: { light: "qrc:/marks/distros/garuda.wordmark.svg", dark: "qrc:/marks/distros/garuda.wordmark.svg", aspect: 1 }
        },
        "cachyos": {
            name: "CachyOS",
            symbol: { light: "qrc:/marks/distros/cachyos.svg", dark: "qrc:/marks/distros/cachyos.svg", aspect: 1 },
            wordmark: null
        },
        "nobara": {
            name: "Nobara",
            symbol: { light: "qrc:/marks/distros/nobara.png", dark: "qrc:/marks/distros/nobara.png", aspect: 1.062 },
            wordmark: null
        },
        "bazzite": {
            name: "Bazzite",
            symbol: { light: "qrc:/marks/distros/bazzite.svg", dark: "qrc:/marks/distros/bazzite.svg", aspect: 1 },
            wordmark: null
        },
        "kdeneon": {
            name: "KDE neon",
            symbol: { light: "qrc:/marks/distros/kdeneon.svg", dark: "qrc:/marks/distros/kdeneon.svg", aspect: 1 },
            wordmark: null
        },
        "mxlinux": {
            name: "MX Linux",
            symbol: { light: "qrc:/marks/distros/mxlinux.svg", dark: "qrc:/marks/distros/mxlinux.svg", aspect: 1.104 },
            wordmark: null
        },
        "solus": {
            name: "Solus",
            symbol: { light: "qrc:/marks/distros/solus.svg", dark: "qrc:/marks/distros/solus.svg", aspect: 1 },
            wordmark: null
        },
        "deepin": {
            name: "deepin",
            symbol: null,
            wordmark: { light: "qrc:/marks/distros/deepin.wordmark.svg", dark: "qrc:/marks/distros/deepin.wordmark.svg", aspect: 3.905 }
        },
        "steamos": {
            name: "SteamOS",
            symbol: null,
            wordmark: { light: "qrc:/marks/distros/steamos.wordmark.svg", dark: null, aspect: 3.75 }
        },
        "slackware": {
            name: "Slackware",
            symbol: null,
            wordmark: { light: "qrc:/marks/distros/slackware.wordmark.svg", dark: null, aspect: 4.662 }
        }
    })
    // Linux's own mark, for a Linux PC whose distribution has none here.
    readonly property var tux: ({
        name: "Tux",
        symbol: { light: "qrc:/marks/distros/tux.png", dark: "qrc:/marks/distros/tux.png", aspect: 0.844 },
        wordmark: null
    })

    // A maker's entry, or null for "" or an unlisted token.
    function maker(token) {
        return Object.prototype.hasOwnProperty.call(makers, token) ? makers[token] : null
    }

    // A distribution's entry, or null for "" or an unlisted token.
    function distro(token) {
        return Object.prototype.hasOwnProperty.call(distros, token) ? distros[token] : null
    }
}
