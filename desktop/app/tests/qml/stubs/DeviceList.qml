// SPDX-License-Identifier: GPL-3.0-or-later
pragma Singleton
import QtQuick

// Stands in for the Rust DeviceList in QML tests: no phones,
// unless a test appends rows (`deviceId` and the roles it needs).
ListModel {
    function deviceNameAt(index) { return "" }
    function deviceMakerAt(index) { return "" }
    function rowOf(device) {
        for (let i = 0; i < count; ++i) {
            if (get(i).deviceId === device)
                return i
        }
        return -1
    }
}
