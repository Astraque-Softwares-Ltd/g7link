// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.elevated

/**
 * Kernel `/dev/uhid` bridge for registering a virtual USB HID gamepad in
 * the `shell` user context (which belongs to GID `uhid` / `input` on stock
 * Android). Falls back gracefully to
 * `InputManager.injectInputEvent` if `/dev/uhid` is restricted by SELinux.
 */
internal object UhidBridge {
    private const val UHID_DESTROY = 1
    private const val UHID_CREATE2 = 11
    private const val UHID_INPUT2 = 12
    private const val UHID_EVENT_SIZE = 4380
    private const val BUS_USB = 0x03

    // 12-byte HID gamepad report descriptor:
    // [buttonsLo, buttonsHi, lxLo, lxHi, lyLo, lyHi, rxLo, rxHi, ryLo, ryHi, lt, rt]
    private val GAMEPAD_RD = byteArrayOf(
        0x05, 0x01, // Usage Page (Generic Desktop)
        0x09, 0x05, // Usage (Game Pad)
        0xA1.toByte(), 0x01, // Collection (Application)
        0x05, 0x09, //   Usage Page (Button)
        0x19, 0x01, //   Usage Minimum (Button 1)
        0x29, 0x10, //   Usage Maximum (Button 16)
        0x15, 0x00, //   Logical Minimum (0)
        0x25, 0x01, //   Logical Maximum (1)
        0x75, 0x01, //   Report Size (1)
        0x95.toByte(), 0x10, //   Report Count (16)
        0x81.toByte(), 0x02, //   Input (Data, Variable, Absolute)
        0x05, 0x01, //   Usage Page (Generic Desktop)
        0x09, 0x30, //   Usage (X)
        0x09, 0x31, //   Usage (Y)
        0x09, 0x32, //   Usage (Z)
        0x09, 0x35, //   Usage (Rz)
        0x16, 0x01, 0x80.toByte(), // Logical Minimum (-32767)
        0x26, 0xFF.toByte(), 0x7F, // Logical Maximum (32767)
        0x75, 0x10, //   Report Size (16)
        0x95.toByte(), 0x04, //   Report Count (4)
        0x81.toByte(), 0x02, //   Input (Data, Variable, Absolute)
        0x05, 0x02, //   Usage Page (Simulation Controls)
        0x09, 0xC5.toByte(), // Usage (Brake / LT)
        0x09, 0xC4.toByte(), // Usage (Accelerator / RT)
        0x15, 0x00, //   Logical Minimum (0)
        0x26, 0xFF.toByte(), 0x00, // Logical Maximum (255)
        0x75, 0x08, //   Report Size (8)
        0x95.toByte(), 0x02, //   Report Count (2)
        0x81.toByte(), 0x02, //   Input (Data, Variable, Absolute)
        0xC0.toByte(), // End Collection
    )

    @Volatile private var gamepadFd: java.io.RandomAccessFile? = null
    @Volatile private var gamepadAttempted = false

    private fun openDevice(name: String, product: Int, rd: ByteArray): java.io.RandomAccessFile? = runCatching {
        val raf = java.io.RandomAccessFile("/dev/uhid", "rw")
        val buf = java.nio.ByteBuffer.allocate(UHID_EVENT_SIZE).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        buf.putInt(UHID_CREATE2)
        val nameBytes = name.toByteArray(Charsets.UTF_8)
        buf.position(4)
        buf.put(nameBytes, 0, minOf(nameBytes.size, 127))
        val physBytes = "g7link/uhid".toByteArray(Charsets.UTF_8)
        buf.position(4 + 128)
        buf.put(physBytes, 0, minOf(physBytes.size, 63))
        val uniqBytes = "g7link-$product".toByteArray(Charsets.UTF_8)
        buf.position(4 + 128 + 64)
        buf.put(uniqBytes, 0, minOf(uniqBytes.size, 63))
        buf.position(4 + 128 + 64 + 64)
        buf.putShort(rd.size.toShort())
        buf.putShort(BUS_USB.toShort())
        buf.putInt(0x18D1) // Google vendor ID
        buf.putInt(product)
        buf.putInt(1)
        buf.putInt(0)
        buf.put(rd)
        raf.write(buf.array())
        raf
    }.getOrNull()

    private fun writeInputReport(raf: java.io.RandomAccessFile, report: ByteArray): Boolean = runCatching {
        val buf = java.nio.ByteBuffer.allocate(4 + 2 + report.size).order(java.nio.ByteOrder.LITTLE_ENDIAN)
        buf.putInt(UHID_INPUT2)
        buf.putShort(report.size.toShort())
        buf.put(report)
        raf.write(buf.array())
        true
    }.getOrDefault(false)

    private fun destroy(fd: java.io.RandomAccessFile) {
        runCatching {
            val buf = java.nio.ByteBuffer.allocate(4).order(java.nio.ByteOrder.LITTLE_ENDIAN)
            buf.putInt(UHID_DESTROY)
            fd.write(buf.array())
            fd.close()
        }
    }

    @Synchronized
    fun sendGamepadReport(buttons: Int, lx: Int, ly: Int, rx: Int, ry: Int, lt: Int, rt: Int): Boolean {
        if (!gamepadAttempted) {
            gamepadAttempted = true
            gamepadFd = openDevice("G7 Link Virtual Gamepad", 0x4EE8, GAMEPAD_RD)
        }
        val fd = gamepadFd ?: return false
        val report = java.nio.ByteBuffer.allocate(12).order(java.nio.ByteOrder.LITTLE_ENDIAN).apply {
            putShort(buttons.toShort())
            putShort(lx.coerceIn(-32767, 32767).toShort())
            putShort(ly.coerceIn(-32767, 32767).toShort())
            putShort(rx.coerceIn(-32767, 32767).toShort())
            putShort(ry.coerceIn(-32767, 32767).toShort())
            put(lt.coerceIn(0, 255).toByte())
            put(rt.coerceIn(0, 255).toByte())
        }.array()
        return writeInputReport(fd, report)
    }

    @Synchronized
    fun closeAll() {
        gamepadFd?.let(::destroy)
        gamepadFd = null
    }
}
