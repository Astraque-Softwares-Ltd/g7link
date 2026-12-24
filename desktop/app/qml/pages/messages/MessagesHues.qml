// SPDX-License-Identifier: GPL-3.0-or-later
import QtQml

// The colors contacts without a picture get, the same in the list, in the
// header and under "To".
QtObject {
    // A stable color for a contact.
    function hueOf(name) {
        let h = 0
        for (let i = 0; i < name.length; i++)
            h = (h * 31 + name.charCodeAt(i)) % 360
        return h / 360
    }
}
