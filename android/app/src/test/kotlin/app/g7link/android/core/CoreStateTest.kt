// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.core

import android.view.Surface
import app.g7link.core.Battery
import app.g7link.core.BleUseState
import app.g7link.core.DeviceInfo
import app.g7link.core.DeviceKind
import app.g7link.core.DiscoveredDevice
import app.g7link.core.Event
import app.g7link.core.Link
import app.g7link.core.Notification
import app.g7link.core.OfflineCause
import app.g7link.core.PairedDevice
import app.g7link.core.PairingFailure
import app.g7link.core.PcClipKind
import app.g7link.core.RemotePath
import app.g7link.core.RemoteRoute
import app.g7link.core.RouteState
import app.g7link.core.WhyOffline
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CoreStateTest {
    private fun pc(id: String, name: String, pairedAt: Long, canWake: Boolean = false) = PairedDevice(
        id = id,
        info = DeviceInfo(name, DeviceKind.DESKTOP, "linux", "6.12", null, null),
        pairedAt = pairedAt,
        link = Link.Offline(null),
        canWake = canWake,
        reconnect = true,
    )

    @Test
    fun phoneAsSpeakerCountsWhileAConnectedPcHasItOn() {
        val speaker = app.g7link.core.AudioOutputDevice(PHONE_SPEAKER_OUTPUT, "Phone speaker (G7 Link)", false)
        val headphones = app.g7link.core.AudioOutputDevice("hp", "Headphones", true)
        fun deck(vararg outputs: app.g7link.core.AudioOutputDevice) =
            app.g7link.core.DeckState(playing = false, volume = 50u, muted = false, micMuted = null, outputDevices = outputs.toList())
        val online = CoreState()
            .reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
            .reduce(Event.LinkChanged("a", Link.Online(relayed = false, usb = false, rttMs = 5u)))
        fun withDeck(state: CoreState, deck: app.g7link.core.DeckState) =
            state.copy(devices = state.devices.map { it.copy(deckState = deck) })

        assertTrue("relay on, nothing playing", withDeck(online, deck(headphones, speaker)).pcSpeakerRelayOn)
        assertFalse("relay off", withDeck(online, deck(headphones)).pcSpeakerRelayOn)
        assertFalse("no deck state yet", online.pcSpeakerRelayOn)
        val offline = online.reduce(Event.LinkChanged("a", Link.Offline(null)))
        assertFalse("a PC that is offline doesn't keep the phone busy", withDeck(offline, deck(speaker)).pcSpeakerRelayOn)
    }

    @Test
    fun stopReconnectingIsShownPerPcAndCleared() {
        var state = CoreState().reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
        assertTrue("on unless turned off", state.device("a")!!.reconnect)
        state = state.reduce(Event.ReconnectChanged("a", false))
        assertFalse(state.device("a")!!.reconnect)
        state = state.reduce(Event.ReconnectChanged("a", true))
        assertTrue(state.device("a")!!.reconnect)
    }

    @Test
    fun agentHistoryEventsAreKeptByTheAgentsStateNotHere() {
        val turn = app.g7link.core.AgentTurn(
            turn = 1u,
            promptSeq = 1uL,
            lastSeq = null,
            startedMs = 0L,
            endedMs = null,
            ended = null,
            checkpoint = app.g7link.core.AgentCheckpoint.PENDING,
            why = null,
            files = 0u,
            adds = 0u,
            dels = 0u,
            moreFiles = false,
            skipped = 0u,
            canFork = false,
            canRewind = false,
        )
        val events = listOf(
            Event.AgentTurn("a", "t1", turn),
            Event.AgentCut("a", "t1", 1uL, 2uL, false),
            Event.AgentImport("a", app.g7link.core.AgentImportProgress("j", 0u, 0u, 1u, null)),
            Event.AgentOutbox("a", emptyList()),
            // The phone beside the PC (§V9.1): the thread screen follows it.
            Event.AgentBeside("a", "t1", app.g7link.core.AgentPane.PLAN),
        )
        val state = CoreState().reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
        for (event in events) {
            assertFalse(event.affectsCoreState())
            assertEquals(state, state.reduce(event))
        }
    }

    @Test
    fun sourceControlEventsAreKeptByTheAgentsStateNotHere() {
        val job = app.g7link.core.AgentJob(
            id = "0123456789abcdef",
            thread = "t1",
            kind = app.g7link.core.AgentJobKind.COMMIT,
            phase = app.g7link.core.AgentJobPhase.RUNNING,
            startedMs = 0L,
            endedMs = null,
            mine = true,
            lines = listOf("Running hooks"),
            from = 0uL,
            dropped = 0u,
            result = null,
            error = null,
        )
        val events = listOf(
            Event.AgentGit("a", "t1", "feat/sync-retry", false, 4u, 2u, 0u, null),
            Event.AgentGitJob("a", job),
        )
        val state = CoreState().reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
        for (event in events) {
            assertFalse(event.affectsCoreState())
            assertEquals(state, state.reduce(event))
        }
    }

    @Test
    fun aPcWithAnOlderAppIsShownAsNeedingAnUpdateUntilItConnects() {
        var state = CoreState().reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
        assertFalse(state.device("a")!!.needsUpdate)
        assertTrue(Event.PeerNeedsUpdate("a").affectsCoreState())
        state = state.reduce(Event.PeerNeedsUpdate("a"))
        assertTrue(state.device("a")!!.needsUpdate)
        state = state.reduce(Event.LinkChanged("a", Link.Connecting))
        assertTrue("still can't talk", state.device("a")!!.needsUpdate)
        state = state.reduce(Event.LinkChanged("a", Link.Online(relayed = false, usb = false, rttMs = 5u)))
        assertFalse("it was updated", state.device("a")!!.needsUpdate)
        state = state.reduce(Event.PeerNeedsUpdate("a"))
        assertFalse("a connected PC already speaks this version", state.device("a")!!.needsUpdate)
        assertEquals(state, state.reduce(Event.PeerNeedsUpdate("unknown")))
    }

    @Test
    fun theReasonAPcIsOfflineShowsUntilItConnects() {
        val asleep = WhyOffline(OfflineCause.PEER_ASLEEP, ownNetOk = false, onWifi = false)
        val silent = WhyOffline(OfflineCause.SILENCE, ownNetOk = true, onWifi = false)
        val online = Link.Online(relayed = false, usb = false, rttMs = 5u)
        assertTrue(Event.WhyOffline("a", asleep).affectsCoreState())
        var state = CoreState().reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
        assertNull("nothing known yet", state.device("a")!!.why)
        state = state.reduce(Event.WhyOffline("a", silent))
        assertEquals(silent, state.device("a")!!.why)
        state = state.reduce(Event.WhyOffline("a", asleep))
        assertEquals("the latest one", asleep, state.device("a")!!.why)
        state = state.reduce(Event.LinkChanged("a", Link.Offline(5L)))
        assertEquals("still offline", asleep, state.device("a")!!.why)
        state = state.reduce(Event.LinkChanged("a", online))
        assertNull("it connected", state.device("a")!!.why)
        state = state.reduce(Event.WhyOffline("a", asleep))
        assertNull("a late one says nothing of a connected PC", state.device("a")!!.why)

        state = state.reduce(Event.LinkChanged("a", Link.Offline(9L)))
        assertNull("the next drop starts with no reason", state.device("a")!!.why)
        state = state.reduce(Event.WhyOffline("a", silent)).reduce(Event.WhyOffline("a", null))
        assertNull("no reason is known anymore", state.device("a")!!.why)
        state = state.reduce(Event.WhyOffline("a", silent))
        assertNull("with the core stopped nothing judges it", state.withDevicesOffline().device("a")!!.why)
        assertEquals(state, state.reduce(Event.WhyOffline("unknown", asleep)))
    }

    @Test
    fun bluetoothMediaFollowsThePc() {
        var state = CoreState().reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
        assertFalse("off by default", state.device("a")!!.btMedia)
        state = state.reduce(Event.DeviceToggleChanged("a", BT_MEDIA_TOGGLE, true))
        assertTrue(state.device("a")!!.btMedia)
        state = state.reduce(Event.DeviceToggleChanged("a", "other", false))
        assertTrue("other toggles leave it alone", state.device("a")!!.btMedia)
        state = state.reduce(Event.DeviceToggleChanged("a", BT_MEDIA_TOGGLE, false))
        assertFalse(state.device("a")!!.btMedia)
    }

    @Test
    fun theTouchpadsRouteIsThePhonesAndItsPathsAreTheCores() {
        var state = CoreState()
            .reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
            .withRoute("a", RemoteRoute.BLUETOOTH)
        assertFalse("off until the PC says it takes the touchpad over Bluetooth", state.device("a")!!.bleRemote)
        val fromCore = RouteState(
            route = RemoteRoute.AUTO,
            active = RemotePath.SESSION,
            fallback = true,
            sessionRttMs = 9u,
            bleRttMs = null,
            bleRemote = true,
            bleLinked = false,
        )
        state = state.reduce(Event.RemoteRouteChanged(id = "a", state = fromCore))
        val device = state.device("a")!!
        assertEquals("the phone keeps the route it picked", RemoteRoute.BLUETOOTH, device.route)
        assertEquals(RemotePath.SESSION, device.activePath)
        assertTrue(device.fallback)
        assertEquals(9u, device.sessionRttMs)
        assertNull(device.bleRttMs)
        assertTrue(device.bleRemote)
        assertFalse(device.bleLinked)

        val stopped = state.withBleSetup("a", BleSetup.Connecting).withDevicesOffline().device("a")!!
        assertEquals("kept across a stop", RemoteRoute.BLUETOOTH, stopped.route)
        assertNull(stopped.activePath)
        assertFalse(stopped.fallback)
        assertNull(stopped.sessionRttMs)
        assertNull(stopped.bleSetup)
    }

    @Test
    fun routesKeptOnThePhoneJoinTheCoresStateAtStart() {
        val state = CoreState()
            .withDevices(listOf(pc("a", "Desk", 10), pc("b", "Laptop", 20)))
            .withRoutes(
                routes = mapOf("a" to RemoteRoute.NETWORK, "b" to RemoteRoute.BLUETOOTH),
                states = mapOf(
                    "b" to RouteState(
                        route = RemoteRoute.BLUETOOTH,
                        active = RemotePath.BLE,
                        fallback = false,
                        sessionRttMs = null,
                        bleRttMs = 30u,
                        bleRemote = true,
                        bleLinked = true,
                    ),
                ),
            )
        assertEquals(RemoteRoute.NETWORK, state.device("a")!!.route)
        assertNull(state.device("a")!!.activePath)
        assertEquals(RemoteRoute.BLUETOOTH, state.device("b")!!.route)
        assertEquals(RemotePath.BLE, state.device("b")!!.activePath)
        assertTrue(state.device("b")!!.bleLinked)
        val paired = CoreState().reduce(Event.DeviceAdded(pc("c", "New", 30)))
        assertEquals("a new pairing starts on Auto", RemoteRoute.AUTO, paired.device("c")!!.route)
    }

    @Test
    fun aBluetoothSetupThatCantGoOnClearsWhenThatChanges() {
        var state = CoreState()
            .reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
            .withBleSetup("a", BleSetup.NoPath)
        state = state.reduce(Event.LinkChanged("a", Link.Online(relayed = false, usb = false, rttMs = 5u)))
        assertNull("a network to ask over", state.device("a")!!.bleSetup)

        state = state.withBleSetup("a", BleSetup.Unavailable)
        state = state.reduce(Event.Capabilities(id = "a", features = emptyList()))
        assertNull("the PC's Bluetooth may be back", state.device("a")!!.bleSetup)

        state = state.withBleSetup("a", BleSetup.Declined)
        state = state.reduce(Event.Capabilities(id = "a", features = emptyList()))
        assertEquals("an answer stays", BleSetup.Declined, state.device("a")!!.bleSetup)
    }

    @Test
    fun bleUseAnswersBecomeSetupSteps() {
        assertEquals(BleSetup.Linked, bleSetupAfter(BleUseState.LINKED, asked = false))
        assertEquals(BleSetup.Connecting, bleSetupAfter(BleUseState.OPEN, asked = true))
        assertEquals("Not now", BleSetup.Declined, bleSetupAfter(BleUseState.OFF, asked = true))
        assertEquals("not asked", BleSetup.NotAllowed, bleSetupAfter(BleUseState.OFF, asked = false))
        assertEquals("a prompt left a minute", BleSetup.NotAllowed, bleSetupAfter(BleUseState.ASKING, asked = true))
        assertEquals(BleSetup.Unavailable, bleSetupAfter(BleUseState.UNAVAILABLE, asked = true))
        assertEquals(BleSetup.Busy, bleSetupAfter(BleUseState.BUSY, asked = false))
    }

    @Test
    fun devicesFollowEventsInPairingOrder() {
        var state = CoreState()
            .reduce(Event.DeviceAdded(pc("b", "Laptop", 20)))
            .reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
        assertEquals(listOf("Desk", "Laptop"), state.devices.map { it.name })

        state = state.reduce(Event.WakeInfoChanged("a", true))
            .withWakeState("a", WakeState.Waking)
        assertTrue(state.device("a")!!.canWake)
        assertEquals(WakeState.Waking, state.device("a")!!.wakeState)

        state = state.reduce(Event.LinkChanged("a", Link.Online(relayed = false, usb = false, rttMs = 5u)))
            .reduce(Event.Battery("a", Battery(42u, true, "ac", 28u)))
        assertTrue(state.device("a")!!.online)
        assertEquals(WakeState.Idle, state.device("a")!!.wakeState)
        assertEquals(42.toUByte(), state.device("a")!!.battery!!.level)
        assertEquals(28.toUShort(), state.device("a")!!.battery!!.fullIn)

        // Unknown devices are ignored; removal drops the device.
        state = state.reduce(Event.LinkChanged("zz", Link.Connecting)).reduce(Event.DeviceRemoved("b"))
        assertEquals(listOf("a"), state.devices.map { it.id })
    }

    @Test
    fun aPcsLatestClipIsKeptWhileItIsOnline() {
        var state = CoreState()
            .reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
            .reduce(Event.LinkChanged("a", Link.Online(relayed = false, usb = false, rttMs = 5u)))
            .reduce(Event.PcClip("a", PcClipKind.TEXT, "Meeting at 3"))
        assertEquals(PcClipKind.TEXT, state.pcClip["a"]!!.kind)
        assertEquals("Meeting at 3", state.pcClip["a"]!!.preview)

        state = state.reduce(Event.PcClip("a", PcClipKind.PRIVATE, null))
        assertEquals("the next replaces it", PcClipKind.PRIVATE, state.pcClip["a"]!!.kind)
        assertNull(state.pcClip["a"]!!.preview)

        state = state.reduce(Event.LinkChanged("a", Link.Offline(null)))
        assertNull("a PC that went away can't paste", state.pcClip["a"])
    }

    @Test
    fun withDevicesOfflineClearsOnlineStatusAndWakeState() {
        var state = CoreState()
            .reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
            .reduce(Event.LinkChanged("a", Link.Online(relayed = false, usb = false, rttMs = 5u)))
            .withWakeState("a", WakeState.Waking)
        assertTrue(state.device("a")!!.online)
        assertEquals(WakeState.Waking, state.device("a")!!.wakeState)

        state = state.withDevicesOffline()
        assertFalse(state.device("a")!!.online)
        assertEquals(WakeState.Idle, state.device("a")!!.wakeState)
    }

    @Test
    fun pairingFlow() {
        var state = CoreState()
        // A failure the user isn't looking at doesn't open the pairing screen.
        state = state.reduce(Event.PairingFailed(PairingFailure.Rejected))
        assertEquals(PairingState.Idle, state.pairing)

        state = state.copy(pairing = PairingState.Connecting("a"))
            .reduce(Event.PairingCode("a", "123456"))
        assertEquals(PairingState.Comparing("a", "123456"), state.pairing)

        state = state.reduce(Event.Paired(pc("a", "Desk", 1)))
        assertEquals(PairingState.Paired("Desk"), state.pairing)

        state = state.copy(pairing = PairingState.Joining).reduce(Event.PairingFailed(PairingFailure.Expired))
        assertEquals(PairingState.Failed(PairingFailure.Expired), state.pairing)
    }

    @Test
    fun ringingAndDiscovery() {
        var state = CoreState().withDevices(listOf(pc("a", "Desk", 1)))
        state = state.reduce(Event.Ring("a", true))
        assertEquals("Desk", state.ringingFrom)
        assertEquals("a", state.ringingPeer)

        // Renaming the ringing PC updates ringingFrom and removing it still clears ringingFrom.
        val renamedInfo = DeviceInfo("Office Desk", DeviceKind.DESKTOP, "windows", "10.0.26200", null, null)
        state = state.reduce(Event.PeerInfoChanged("a", renamedInfo))
        assertEquals("Office Desk", state.ringingFrom)
        val removed = state.reduce(Event.DeviceRemoved("a"))
        assertNull(removed.ringingFrom)
        assertNull(removed.ringingPeer)

        state = state.reduce(Event.Ring("a", false))
        assertNull(state.ringingFrom)
        assertNull(state.ringingPeer)

        val found = DiscoveredDevice("n", "Nearby PC")
        state = state.reduce(Event.Discovered(found)).reduce(Event.Discovered(found))
        assertEquals(1, state.discovered.size)
        assertEquals("Nearby PC", state.nameOf("n"))
        state = state.reduce(Event.DiscoveryExpired("n"))
        assertTrue(state.discovered.isEmpty())
    }

    @Test
    fun notificationEventsLeaveThePhoneStateAlone() {
        val state = CoreState().reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
        val note = Notification("k", "com.chat", "Chat", "Sam", "Hi", null, 0L, emptyList(), false, null, null)
        assertEquals(state, state.reduce(Event.NotificationPosted("a", note)))
        assertEquals(state, state.reduce(Event.NotificationRemoved("a", "k")))
        assertEquals(state, state.reduce(Event.NotificationsReset("a", listOf(note))))
        assertTrue("access is off until the listener connects", !state.notificationAccess)
    }

    @Test
    fun deckStateCarriesPcVolumeMuteAndOutputDevices() {
        val outputs = listOf(
            app.g7link.core.AudioOutputDevice("out-1", "Speakers (Realtek Audio)", true),
            app.g7link.core.AudioOutputDevice("out-2", "Headphones", false),
        )
        val deckState = app.g7link.core.DeckState(
            playing = true,
            volume = 72u,
            muted = false,
            micMuted = true,
            outputDevices = outputs,
        )
        val state = CoreState()
            .reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
            .reduce(Event.DeckState("a", deckState))
        val dev = state.device("a")!!
        val ds = dev.deckState!!
        assertEquals(72.toUByte(), ds.volume)
        assertEquals(false, ds.muted)
        assertEquals(2, ds.outputDevices.size)
        assertEquals("Speakers (Realtek Audio)", ds.outputDevices.first { it.isDefault }.name)
    }

    @Test
    fun screenShapeUnrotatesCutoutAndCornersToUprightOrientation() {
        // Upright 1080x2400 screen with a top-left corner punch-hole at x=60..140, y=30..110.
        val r0 = normalizeCutoutRect(60, 30, 140, 110, 1080, 2400, Surface.ROTATION_0)!!
        // In ROTATION_90 (2400x1080), physical top-left (60..140, 30..110) sits near bottom-left:
        // x_rot = y_0 = 30..110, y_rot = 1080 - x_0 = 940..1020.
        val r90 = normalizeCutoutRect(30, 940, 110, 1020, 2400, 1080, Surface.ROTATION_90)!!
        // In ROTATION_270 (2400x1080), physical top-left sits near top-right:
        // x_rot = 2400 - y_0 = 2290..2370, y_rot = x_0 = 60..140.
        val r270 = normalizeCutoutRect(2290, 60, 2370, 140, 2400, 1080, Surface.ROTATION_270)!!

        assertEquals(r0.x, r90.x, 1e-4f)
        assertEquals(r0.y, r90.y, 1e-4f)
        assertEquals(r0.w, r90.w, 1e-4f)
        assertEquals(r0.h, r90.h, 1e-4f)
        assertEquals(r0.x, r270.x, 1e-4f)
        assertEquals(r0.y, r270.y, 1e-4f)

        val corners = normalizeCorners(120, 120, 100, 100, 1080, 2400, Surface.ROTATION_0)!!
        assertEquals(120f / 1080f, corners.tl, 1e-4f)
        assertEquals(100f / 1080f, corners.br, 1e-4f)
        assertNull(normalizeCorners(0, 0, 0, 0, 1080, 2400, Surface.ROTATION_0))

        val svg = buildNormalizedSvgPath(
            contours = listOf(listOf(540f to 36f, 576f to 72f, 540f to 108f, 504f to 72f)),
            rawW = 1080,
            rawH = 2400,
            rotation = Surface.ROTATION_0,
        )
        assertNotNull(svg)
        assertEquals("M 0.5 0.015 L 0.5333 0.03 L 0.5 0.045 L 0.4667 0.03 Z", svg)
    }

    @Test
    fun accentAndTimelineEventsReduceCleanly() {
        assertEquals(0xFF4F7A4Eu, normalizeArgbSeed(0x004F7A4E))
        assertEquals(0xFFFF0000u, normalizeArgbSeed(0xFFFF0000.toInt()))

        val initialInfo = DeviceInfo("Pixel", DeviceKind.PHONE, "android", "16", "Pixel 9", 0xFF4F7A4Eu)
        var state = CoreState().reduce(
            Event.DeviceAdded(PairedDevice("p1", initialInfo, 100L, Link.Online(relayed = false, usb = true, rttMs = 4u), false, true)),
        )
        assertEquals(0xFF4F7A4Eu, state.device("p1")!!.accent)

        // Updating peer info with a new accent updates it; None preserves the last known seed.
        state = state.reduce(
            Event.PeerInfoChanged("p1", initialInfo.copy(accent = 0xFF3E6A8Au)),
        )
        assertEquals(0xFF3E6A8Au, state.device("p1")!!.accent)
        state = state.reduce(
            Event.PeerInfoChanged("p1", initialInfo.copy(accent = null)),
        )
        assertEquals(0xFF3E6A8Au, state.device("p1")!!.accent)

        assertEquals(state, state.reduce(Event.TimelineChanged))
    }

    @Test
    fun aPcsSystemAndDistroComeFromItsInfo() {
        var state = CoreState().reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
        val stored = state.device("a")!!
        assertEquals("linux", stored.os)
        assertEquals("6.12", stored.osVersion)
        assertNull("a record from before marks", stored.distro)

        val info = DeviceInfo("Desk", DeviceKind.DESKTOP, "linux", "Ubuntu 26.04.1 LTS (7.0.0-44-gen", null, null, distro = "ubuntu")
        state = state.reduce(Event.PeerInfoChanged("a", info))
        val updated = state.device("a")!!
        assertEquals("ubuntu", updated.distro)
        assertEquals("linux", updated.os)
        assertEquals("Ubuntu 26.04.1 LTS (7.0.0-44-gen", updated.osVersion)

        // A PC that stops sending one loses its mark.
        state = state.reduce(Event.PeerInfoChanged("a", info.copy(distro = null)))
        assertNull(state.device("a")!!.distro)
        val added = CoreState().reduce(Event.DeviceAdded(pc("b", "Laptop", 20).copy(info = info)))
        assertEquals("ubuntu", added.device("b")!!.distro)
    }

    @Test
    fun onlineDevicesSortAheadOfOfflineDevices() {
        var state = CoreState()
            .reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
            .reduce(Event.DeviceAdded(pc("b", "Laptop", 20)))
        assertEquals(listOf("Desk", "Laptop"), state.devices.map { it.name })

        // Bringing the newer-paired Laptop online moves it ahead of the offline Desk.
        state = state.reduce(Event.LinkChanged("b", Link.Online(relayed = false, usb = false, rttMs = 4u)))
        assertEquals(listOf("Laptop", "Desk"), state.devices.map { it.name })

        // Bringing Desk online restores pairing-order tie-breaking among online PCs.
        state = state.reduce(Event.LinkChanged("a", Link.Online(relayed = false, usb = false, rttMs = 6u)))
        assertEquals(listOf("Desk", "Laptop"), state.devices.map { it.name })
    }

    @Test
    fun remoteInputRequestedReducesWhenControlAccessIsOff() {
        val offState = CoreState(inputAccess = false, elevated = false)
            .reduce(Event.RemoteInputRequested("pc-1"))
        assertTrue(offState.remoteInputRequested)

        val accessibilityOn = CoreState(inputAccess = true, elevated = false)
            .reduce(Event.RemoteInputRequested("pc-1"))
        assertTrue(!accessibilityOn.remoteInputRequested)

        val elevatedOn = CoreState(inputAccess = false, elevated = true)
            .reduce(Event.RemoteInputRequested("pc-1"))
        assertTrue(!elevatedOn.remoteInputRequested)
    }

    @Test
    fun inputServiceGestureHelpersClassifyTapsAndFilterDragPoints() {
        val jitterTap = listOf(100f to 200f, 103f to 202f, 98f to 199f)
        assertTrue(app.g7link.android.mirror.isStationaryTapOrHold(jitterTap, 1080f))

        val swipePoints = listOf(
            100f to 200f,
            100.4f to 200.3f, // sub-pixel duplicate filtered out
            120f to 240f,
            120.2f to 240.1f, // sub-pixel duplicate filtered out
            180f to 360f,
        )
        assertTrue(!app.g7link.android.mirror.isStationaryTapOrHold(swipePoints, 1080f))
        val filtered = app.g7link.android.mirror.filterDragPoints(swipePoints)
        assertEquals(listOf(100f to 200f, 120f to 240f, 180f to 360f), filtered)

        assertEquals(80L, app.g7link.android.mirror.swipeDurationMs(20L))
        assertEquals(250L, app.g7link.android.mirror.swipeDurationMs(250L))
        assertEquals(600L, app.g7link.android.mirror.swipeDurationMs(1100L))
    }

    @Test
    fun sendQueueMapsFfiItemsAndDropsOnDeviceRemoval() {
        val rawA = app.g7link.core.FfiQueueItem(
            id = "q-1",
            seq = 1L,
            deviceId = "a",
            deviceName = "Desk",
            kind = app.g7link.core.FfiQueueKind.CLIPBOARD,
            status = app.g7link.core.FfiQueueStatus.Waiting,
            createdAt = 1_700_000_000L,
            expiresAt = 1_700_604_800L,
            attempts = 0u,
            title = "Copied note",
            detail = "11 chars",
            bytesTotal = 11uL,
            bytesDone = 0uL,
            filesTotal = 0u,
            filesDone = 0u,
            files = emptyList(),
        )
        val rawB = app.g7link.core.FfiQueueItem(
            id = "q-2",
            seq = 2L,
            deviceId = "b",
            deviceName = "Laptop",
            kind = app.g7link.core.FfiQueueKind.FILES,
            status = app.g7link.core.FfiQueueStatus.Failed("File was deleted before it could be sent"),
            createdAt = 1_700_000_100L,
            expiresAt = 1_700_604_900L,
            attempts = 2u,
            title = "photo.jpg",
            detail = "1 file",
            bytesTotal = 2048uL,
            bytesDone = 0uL,
            filesTotal = 1u,
            filesDone = 0u,
            files = emptyList(),
        )

        var state = CoreState()
            .reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
            .reduce(Event.DeviceAdded(pc("b", "Laptop", 20)))
            .copy(sendQueue = listOf(rawA.toUi(), rawB.toUi()))

        assertEquals(2, state.sendQueue.size)
        assertEquals("Copied note", state.sendQueue[0].title)
        assertNull(state.sendQueue[0].activeTransferId)
        assertEquals("q-2", state.sendQueue[1].activeTransferId)
        assertEquals(1, state.sendQueue[1].filesTotal)
        assertEquals(0, state.sendQueue[1].filesDone)
        assertEquals(app.g7link.core.FfiQueueStatus.Waiting, state.sendQueue[0].status)
        assertEquals(
            app.g7link.core.FfiQueueStatus.Failed("File was deleted before it could be sent"),
            state.sendQueue[1].status,
        )

        // QueueChanged and QueueDroppedOnUnpair are refreshed by Core via node.sendQueue() and
        // leave the pure reducer state intact until the snapshot is applied.
        assertEquals(state, state.reduce(Event.QueueChanged))
        assertEquals(state, state.reduce(Event.QueueDroppedOnUnpair("a", "Desk", 1u)))

        // Removing a paired device immediately drops its queued items from CoreState.
        state = state.reduce(Event.DeviceRemoved("a"))
        assertEquals(listOf("q-2"), state.sendQueue.map { it.id })
    }

    @Test
    fun formatQueueItemTitleCollapsesMultilineClipboardText() {
        val multiline = "First line\r\nSecond line\nThird\rFourth   with   spaces"
        assertEquals(
            "First line Second line Third Fourth with spaces",
            formatQueueItemTitle(multiline, "Clipboard", maxChars = 64),
        )

        val longClipboard = "Line one\nLine two with extra words that exceed the maximum character budget"
        val formatted = formatQueueItemTitle(
            longClipboard,
            "Clipboard",
            maxChars = 24,
        )
        assertTrue(!formatted.contains('\n'))
        assertTrue(!formatted.contains('\r'))
        assertTrue(formatted.endsWith("..."))
        assertEquals(24, formatted.length)

        assertEquals(
            "Clipboard",
            formatQueueItemTitle(" \r\n\t ", "Clipboard"),
        )
    }

    @Test
    fun transferEventUpdatesMatchingFileBackedQueueItemProgress() {
        val queuedFile = app.g7link.core.FfiQueueItem(
            id = "tx-100",
            seq = 10L,
            deviceId = "a",
            deviceName = "Desk",
            kind = app.g7link.core.FfiQueueKind.FILES,
            status = app.g7link.core.FfiQueueStatus.Sending,
            createdAt = 1_700_000_000L,
            expiresAt = 1_700_604_800L,
            attempts = 1u,
            title = "archive.zip",
            detail = "1 file",
            bytesTotal = 10_000uL,
            bytesDone = 0uL,
            filesTotal = 1u,
            filesDone = 0u,
            files = emptyList(),
        ).toUi()

        var state = CoreState()
            .reduce(Event.DeviceAdded(pc("a", "Desk", 10)))
            .copy(sendQueue = listOf(queuedFile))

        val liveTransfer = app.g7link.core.Transfer(
            id = "tx-100",
            deviceId = "a",
            direction = app.g7link.core.TransferDirection.OUTGOING,
            names = listOf("archive.zip"),
            files = 1u,
            total = 10_000uL,
            done = 4_500uL,
            status = app.g7link.core.TransferStatus.Running,
            recording = false,
            markers = emptyList(),
            openOnArrival = false,
        )

        state = state.reduce(Event.Transfer(liveTransfer))
        assertEquals(4_500L, state.sendQueue.single().bytesDone)
        assertEquals(10_000L, state.sendQueue.single().totalBytes)
        assertEquals(1, state.transfers.size)
    }
}


