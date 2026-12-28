# Settings Reference

This page explains every setting in the PC app and the Android app one by one, including its exact in-app label, default value, and what changing it does.

<p align="center">
  <img src="images/settings-appearance.png" alt="Categorized two-pane Settings screen in G7 Link on the PC" width="760">
</p>

## PC App Settings

On the PC, **Settings** uses a two-pane layout with 9 categories in the left navigation rail (or a scrollable top pill bar when the window is narrower than 680 pixels). Preferences are stored atomically in `~/.local/share/G7Link/desktop-settings.json`, while per-device permissions live in your local SQLite database (`g7link.db`).

---

### 1. Appearance

Controls the colors, light or dark, and the app's size. Themes are colors only: every theme keeps the same layout.

| Setting | Options / Default | What It Does |
| :--- | :--- | :--- |
| **Theme** | **G7** (default), **Match G7 Linux**, **Catppuccin**, **Gruvbox**, **Rosé Pine**, **Solarized**, **Nord**, **Tokyo Night**, **Kanagawa**, **Dracula**, **Ayu** | Picks the colors. **G7** is G7's own charcoal and paper with lavender. **Match G7 Linux** follows the theme the G7 Linux launcher uses now (its light or dark one, as **Mode** picks) and changes with it; the row shows which theme that is. The others are G7 Linux's own palettes. Tokyo Night, Kanagawa, Dracula and Ayu are dark only. |
| **Mode** | `System` (default), `Light`, `Dark` | Follows your desktop's light/dark preference or locks G7 Link to Light or Dark. A dark-only theme stays dark. |
| **App size** | `100%` (default), `110%`, `125%`, `150%` | Scales the whole window, after a restart. |

--- | :--- | :--- |
| **Theme** | `Hive`, `Bloom` (default), `Glass`, `Graphite` | Selects the visual style. **Hive** is honey on charcoal (dark) or warm wax (light), with a living honeycomb behind the whole window that grows from the logo, breathes, and sends soft pulses of light; its colors are fixed, so the color options below are hidden. **Bloom** uses soft, tinted Material You surfaces. **Glass** renders translucent cards, each with a lit glass rim: a specular edge from the top left, a softer reflection at the bottom right, and a faint inner glow. **Graphite** uses high-contrast monochrome ink-on-paper surfaces. |
| **Mode** | `System` (default), `Light`, `Dark` | Follows your desktop's light/dark preference or locks G7 Link to Light or Dark. |
| **Color** *(shown in Bloom and Glass)* | **Wallpaper** (default), **Honey**, **Lavender**, **Ocean**, **Sage**, **Black**, **Media artwork**, or **Phone color pills** | Picks the accent seed color. **Wallpaper** extracts colors from your desktop wallpaper. **Media artwork** dynamically adapts the app's palette to the album art of whatever song is currently playing. **Phone color pills** sync live with each paired phone's Material You wallpaper palette. |
| **Pure black (AMOLED)** | **Off** (default) | Shown inline as an **AMOLED** pill when the **Black** color swatch is selected in Bloom/Glass, or as a dedicated row in **Graphite Dark**. Replaces dark gray backgrounds with pure `#000000` black for OLED monitors. |
| **Animated comb** *(Hive)* | **On** (default) | Lets Hive's honeycomb breathe and pulse. It also holds still while animations are off in system settings, while energy saver is on, and while the window isn't in front. |

---

### 2. General

Controls startup behavior, the system tray, `G7 Island`, battery notifications, and clipboard automation.

| Setting | Default | What It Does |
| :--- | :--- | :--- |
| **Start at login** | **On** for installed copies | Launches G7 Link quietly in the system tray when you sign in to your PC (an XDG autostart entry, `~/.config/autostart/g7link.desktop`). |
| **Stay in system tray** | **On** | Keeps G7 Link running in the system tray (unloading the UI window) when you close the main window, so your phone stays connected. When turned off, closing the window quits the app completely. |
| **G7 Island** | **Off** | Shows a compact pill at the top center of your primary monitor during active phone events, and stays hidden when nothing is happening. On Wayland, the desktop decides where it opens. |
| **Island triggers** *(shown when G7 Island is On)* | **Calls**: On, **Transfers**: On, **Media**: On, **Alerts**: Off | Toggles which phone events expand `G7 Island`: incoming/active **Calls**, active file **Transfers**, now-playing **Media**, and phone notification **Alerts** (including OTPs, timers, and recordings). |
| **Battery alerts** | **On** | Shows a desktop notification when a connected phone's battery drops low or reaches a full charge. |
| **Sync clipboard to phone** | **On** | Automatically sends text and images copied on this PC (`Ctrl+C`) to connected phones. |
| **Clipboard follows control** | **On** | Sends the PC clipboard to the phone when you start controlling it: the mouse moves into its mirror window, or a remote control session starts. |
| **Copy one-time codes** | **Off** | Automatically copies 4-to-8-digit verification codes detected in incoming phone notifications and SMS messages onto your PC clipboard. |
| **Copy received files** | **On** | Automatically places small incoming files received from your phone onto the clipboard as copied files so you can press `Ctrl+V` to paste them anywhere. |
| **Suggest clipboard actions** | **On** | Offers one-click context chips (**Open**, **Open in Maps**, **Call**, **Track**, **Email**) when a web link, street address, phone number, parcel tracking number, or email address arrives from your phone's clipboard. |

---

### 3. Devices

Lists your paired phones (with a device selector pill bar at the top when more than one phone is paired), a **Pair a new device** button, an **Unpair** button, and 19 per-device feature permission toggles grouped into three sections.

<p align="center">
  <img src="images/settings-devices.png" alt="Per-device feature permission toggles in Settings › Devices on the PC" width="760">
</p>

#### Group A: Calls, messages & notifications

| Per-Device Toggle | Default | What It Controls for the Selected Phone |
| :--- | :--- | :--- |
| **Notifications** (`notifications`) | **On** | Receiving phone notifications on the PC, inline replies, action buttons, and optional PC-to-phone notification forwarding. |
| **Messages** (`messages`) | **On** | Syncing SMS/MMS conversations and Unified Conversations, and sending text or MMS replies from the PC. |
| **Calls** (`calls`) | **On** | Incoming call banners, caller ID, recent call history, dialing from the PC, and in-call controls. |
| **Contacts** (`contacts`) | **On** | Syncing phone contacts and avatars for Calls and Messages. |

#### Group B: Files, photos & clipboard

| Per-Device Toggle | Default | What It Controls for the Selected Phone |
| :--- | :--- | :--- |
| **Clipboard** (`clipboard`) | **On** | Sharing copied text, HTML, images, and files between this PC and the selected phone. |
| **Files** (`files`) | **On** | Sending and receiving files, folders, and `Handoff` links/documents. |
| **Photos** (`photos`) | **On** | Browsing the phone's camera roll, screenshots, and albums in the **Photos** page and receiving new photo alerts. |
| **Voice recordings** (`recordings`) | **On** | Receiving voice notes recorded on the phone. |
| **File manager integration** (`storage`) | **Off** | Mounting the phone's storage at `~/G7Link/<Phone name>` with FUSE (includes an **Open** button when enabled), and allowing the phone to browse shared PC folders when **Your PC in your pocket** is also turned on. |
| **Remote PC file access** (`remote_files`) | **Off** | Allowing storage browsing when the phone and PC are connected over mobile data / relay (**Connect over mobile data**) rather than your local Wi-Fi network. |

#### Group C: Screen, camera & control

| Per-Device Toggle | Default | What It Controls for the Selected Phone |
| :--- | :--- | :--- |
| **Media controls** (`media`) | **On** | Showing now-playing media and transport controls in both directions, and streaming PC audio via **Phone as speaker**. |
| **Phone media on this PC** (`bt_media`) | **Off** | Letting the phone play its media on this PC over Bluetooth. Off, a phone connected over Bluetooth (for calls, say) keeps playing on its own speaker or headphones. Also on PC Home and on the phone; changing it on either side changes it on both, also when they're apart: when they connect again, the later change wins. |
| **Phone controls** (`toggles`) | **On** | Viewing and changing the phone's volume, ringer mode, Do Not Disturb, flashlight, brightness, Wi-Fi, and Bluetooth from PC Home. |
| **Screen mirroring** (`mirroring`) | **On** | Mirroring the phone's screen and opening phone apps in windows (`app window`) on this PC. |
| **Share PC screen to phone** (`pc_mirror`) | **Off** | Allowing this phone to view this PC's screen (reverse mirroring) without showing a one-time consent dialog on every session. |
| **Webcam** (`webcam`) | **On** | Using this phone's camera as a webcam and triggering Continuity Camera photo/document captures. |
| **Phone as microphone** (`mic`) | **On** | Using this phone's microphone on this PC. Starting it from the PC still needs a tap on the phone. |
| **Lock, sleep & wake PC** (`pc_actions`) | **On** | Allowing this phone to lock or sleep this PC and receive its MAC addresses for Wake-on-LAN. |
| **Remote mouse, keyboard & Deck** (`remote_input`) | **Off** | Allowing this phone to move the PC cursor, type keystrokes, use presentation controls, and press standard `Deck` tiles. |
| **Run Deck shell commands** (`commands`) | **Off** | Allowing this phone to trigger `Deck` tiles that execute custom shell commands on this PC. Only enable for a phone you trust. |

---

### 4. Camera & Audio

Configures **Phone as speaker**, call media pausing, the **G7 Link Webcam** virtual camera add-on, and live camera stream settings.

| Setting | Options / Default | What It Does |
| :--- | :--- | :--- |
| **Stream PC audio to phone** | **Off** (default) | Streams your PC's system audio (uncompressed 16-bit stereo, from the default output's monitor in PipeWire or PulseAudio) to your connected phone so you can listen through your phone's speakers or headphones. |
| **Pause media during calls** | **On** (default) | Automatically pauses media playing on this PC when your phone rings or is in an active call, and resumes when the call ends. |
| **Virtual camera add-on** | **Set up** / **Remove** | Loads or removes the `v4l2loopback` driver as **G7 Link Webcam** (asks once for your administrator password) so it appears in Zoom, Meet, Discord, OBS, and browsers. The driver must be installed; the one-command install does that. |
| **Phone** *(shown when more than one phone is paired)* | First paired phone | Picks which paired phone provides the webcam video feed. |
| **Camera** | `Back` (default), `Front` | Selects the phone's rear or front camera lens. |
| **Mirror image** | **Off** (default) | Flips the webcam video horizontally. |
| **Resolution** | `720p` (default), `1080p`, `4K` | Sets the vertical resolution (`720`, `1080`, or `2160`) of the webcam video stream at 30 fps. |
| **Start webcam / Stop webcam & Preview** | Live 16:9 preview | Starts or stops the webcam stream and displays a live preview directly inside Settings. |

---

### 5. Notifications

Configures Do Not Disturb synchronization, PC-to-phone notification forwarding, and per-app notification rules.

| Setting | Options / Default | What It Does |
| :--- | :--- | :--- |
| **Follow phone Do not disturb** | **Off** (default) | Mutes desktop notification popups on this PC whenever your phone is in Do Not Disturb mode (notifications still wait quietly in the G7 Link feed). |
| **Forward PC notifications** | **Off** (default) | Forwards this PC's desktop notifications to your connected phone while you are away from your desk. |
| **Per-app notification rules** | `Show` (default), `No pop-ups`, `Hide` | For every phone app that has posted a notification: **Show** displays both desktop popups and feed cards; **No pop-ups** keeps alerts in the G7 Link feed without desktop popups; **Hide** blocks that app's notifications completely. |

---

### 6. Files & Sync

Configures file manager integration, PC folder sharing, LocalSend, voice recording output, and automatic folder synchronization.

| Setting | Options / Default | What It Does |
| :--- | :--- | :--- |
| **File manager Send to** | **On** (default) | Adds your paired phones to the right-click menu of GNOME Files (under **Scripts**), Dolphin, Nemo, Thunar and Caja. |
| **Your PC in your pocket** | **Off** (default) | Shares your PC's `Downloads`, `Documents`, `Desktop`, `Pictures`, and `G7 Link Shared` folders with paired phones that have **File manager integration** enabled. |
| **LocalSend on local network** | **Off** (default) | Enables the built-in LocalSend v2.1 client and server (UDP/TCP port `53317`) to send and receive files with nearby LocalSend devices on your Wi-Fi network without pairing. |
| **Open files shared from the phone** | **Off** (default) | When you share a single photo or document from the phone, opens it in its default app as soon as it arrives. When off, the file is saved to `~/Downloads/G7Link` without opening anything. |
| **Voice recordings** | Format: `M4A` (default), `MP3`, `WAV`, `FLAC`; Folder: **Choose folder** / **Reset** | Sets where incoming voice notes from your phone are saved (`~/Documents/G7Link Recordings` by default) and automatically converts them to MP3, WAV, or FLAC if selected. |
| **Synced folders** | **Sync now**, **Add DCIM to Pictures**, per-rule toggle & **Remove** | Configures one-way (**One-way (phone to PC)**) or two-way (**Two-way sync**, keeping conflict copies) automatic folder synchronization rules with BLAKE3 integrity verification. |

---

### 7. Shortcuts

Configures global keyboard shortcuts and trigger-action automation rules.

| Setting | Default | What It Does |
| :--- | :--- | :--- |
| **Command palette** | `Ctrl+Alt+Space` | Global shortcut to open the `Command Palette` from any app. Click the box and press a new key combination to change it, click **Reset** for the default, or **Turn off**. |
| **File shelf** | `Ctrl+Alt+S` | Global shortcut to slide out the `Shelf` edge panel. |
| **Take photo** | `Ctrl+Alt+C` | Global shortcut to trigger Continuity Camera in Photo mode on your phone. |
| **Scan document** | `Ctrl+Alt+D` | Global shortcut to trigger Continuity Camera in Document Scan mode on your phone. |
| **Record the screen, or stop** | `Ctrl+Alt+R` | Global shortcut that opens and closes the screen recorder, and stops a recording. |
| **Pause or resume the recording**, **Microphone of the recording off or on**, **Camera in a corner, alone or hidden**, **Draw on the screen while recording** | Off | Global shortcuts that work while you record the screen. |
| **Ask again** | Only there when needed | Your desktop hasn't let G7 Link use some of its shortcuts; this has it ask you once more. |
| **Trigger-action rules** | Empty by default (includes quick buttons for **Lock PC on disconnect** and **Pause media on ring**) | Runs automated actions on your PC (`Lock this PC`, `Sleep this PC`, `Pause PC media`, `Resume PC media`, `Mute PC audio`, `Unmute PC audio`, `Show notification`, `Run command`) when a phone event occurs (`When phone connects`, `When phone disconnects`, `When phone rings`, `When call ends`, `When phone battery is low`, `When phone is charged`). |
| **OBS Studio** | Port `4455`, no password | Where Deck tiles with `obs:` commands (`obs:record`, `obs:stream`, `obs:scene:<name>`) reach OBS's WebSocket server on this PC. Enter the password from OBS's **Tools › WebSocket Server Settings** and click **Save**; it is stored sealed with the desktop keyring's key (file permissions only without a keyring). **Test connection** checks the port and password. |

<p align="center">
  <img src="images/settings-obs.png" alt="Shortcuts and Rules settings with the OBS Studio card" width="760">
</p>

---

### 8. Storage & Privacy

Displays live item counts and disk usage for every local history store and cache, with individual **Clear** buttons and a master **Clear everything** action.

<p align="center">
  <img src="images/settings-storage.png" alt="Storage and Privacy settings on the PC showing retention periods and Clear buttons" width="760">
</p>

| Setting | Retention / Default | What It Does |
| :--- | :--- | :--- |
| **Clipboard history** | **On** (default) / up to 50 clips / 128 MB / kept 7 days | Toggles the encrypted local clipboard history (`clipboard_history.enc` and `clipboard_images/<id>.enc`) and provides a **Clear** button. |
| **Notification history** | **On** (default) / up to 300 alerts / kept 24 hours | Toggles 24-hour retention of dismissed phone notifications (`notification-history.json`) and cached notification images on this PC, with a **Clear** button. |
| **Cross-device timeline** | `30d`, `90d` (default), `1y`, `All` (max 5,000 items) | Sets how long `Timeline` activity entries are kept before auto-purging, with **Open** and **Clear** buttons. |
| **Cached messages** | Kept 90 days | Shows the count and disk size of cached SMS and Unified Conversation threads and MMS attachments, with a **Clear** button. |
| **Photo thumbnails** | Kept 30 days | Shows the count and disk size of cached gallery thumbnails in `~/.local/share/G7Link/cache/photos/`, with a **Clear** button. |
| **Transfer history** | Kept with `Timeline` | Shows the number of logged file transfer records and lets you **Clear** the log (never deletes saved files in `Downloads`). |
| **Clear all local history & caches** | **Clear everything...** button | Wipes clipboard history, `Timeline`, notification history, cached messages, photo thumbnails, and transfer history on this PC in one step while keeping your paired devices, settings, and downloaded files intact. |

---

### 9. Connection & About

Provides network diagnostics, **Connect over mobile data**, Wake-on-LAN readiness, the local HTTP automation API, version info, logs, and updates.

<p align="center">
  <img src="images/settings-connection.png" alt="Connection and About settings on the PC" width="760">
</p>

| Setting | Default | What It Does |
| :--- | :--- | :--- |
| **Connection Doctor** | **Check** button | Runs a live check of the firewall (ufw or firewalld, including NetworkManager's zone for your network), active VPN interfaces, whether the firewall may block your phone on Tailscale, suspected Wi-Fi AP isolation, and what some features need on this desktop (FUSE, `v4l2loopback`, the ScreenCast portal, input access, audio, the tray). It opens the firewall rule with one click where it can, after an administrator password prompt. |
| **Connect over mobile data** | **Off** | Allows this PC and paired phones to stay connected over LTE/5G or across separate networks via end-to-end encrypted relay packets when direct LAN/USB is unavailable. |
| **Wake from your phone** | Read-only status indicator (`Ready`, `Off in the adapter's settings`, `Check settings`, `No adapter`) | Inspects your active network adapter and tells you whether Wake on Magic Packet is on, so your phone can wake this PC from sleep. Turn it on with NetworkManager or `ethtool`. |
| **Local automation API** | **Off** (default port `53320`) | Starts the loopback-only HTTP/JSON server (`127.0.0.1:<port>`) for launchers and scripts, and writes the 256-bit Bearer token to `~/.local/share/G7Link/api-token.json`. |
| **G7 Link `<version>`** | **Check for updates** and **Open logs** buttons | Shows the app version and this PC's device name, checks GitHub Releases for SHA-256 verified updates, or opens the local diagnostic logs folder. When there's an update, it's also a row at the bottom of the sidebar and an entry in the G7 menu: click either for what's new, the size of the download, and **Update** or **Later**. |
| **Check for updates** | **On** (shown on installed copies) | Checks the update channel's feed over HTTPS (`https://raw.githubusercontent.com/Astraque-Softwares-Ltd/g7link/channels/<channel>.json`) 30 seconds after startup, then every 12 hours on **Stable** and every 2 hours on **Nightly** (twice as long on battery), and tells your phone when there's a new build. A check of an unchanged feed is a few hundred bytes. |
| **Update channel** | **Stable** (**Nightly** on a nightly build) | **Stable** gets releases. **Nightly** gets a build from the latest code every couple of hours when it changes, with the newest fixes and features and sometimes new bugs, and releases too. Switching back to **Stable** keeps the nightly installed until the next release is newer. An install stays on its channel when it takes a release, until you change it. |
| **Setup walkthrough & Features guide** | Action buttons / Command Palette entries | Reopens the first-run setup walkthrough or the interactive in-app Features Guide at any time. |

---

## Android App Settings

On Android, tap **Settings** in the floating bottom dock. You can view all settings at once (**All**) or filter by category chip at the top (**Appearance**, **Devices**, **Permissions**, **Features & Data**).

<p align="center">
  <img src="images/android-settings.png" alt="Settings screen in G7 Link for Android" width="760">
</p>

### 1. Appearance

| Setting | Options / Default | What It Does |
| :--- | :--- | :--- |
| **Theme** | **G7** (default), **Catppuccin**, **Gruvbox**, **Rosé Pine**, **Solarized**, **Nord**, **Tokyo Night**, **Kanagawa**, **Dracula**, **Ayu** | Picks the colors, the same palettes as on the PC. Every theme keeps the same layout. Tokyo Night, Kanagawa, Dracula and Ayu are dark only. |
| **Mode** | `System` (default), `Light`, `Dark` | Follows Android's system dark theme or locks the app to Light or Dark. A dark-only theme stays dark. |

### 2. PCs (`Devices`)

| Setting | Default | What It Does |
| :--- | :--- | :--- |
| **Paired PC list & Unpair** | Per paired PC | Shows each paired PC's name and live connection status (`Connected` or `Not connected`) with an **Unpair** button. |
| **Address** | **Automatic** (per PC) | Where to reach that PC away from home: its Tailscale address (`100.x.y.z`) or name, with an optional port. At home G7 Link finds the PC by itself, and a PC with Tailscale tells the phone its address when they connect, so this is only needed before that has happened. If the short name isn't found, use the full MagicDNS name or the address. The line under it says how the phone can reach the PC away from home: **Away from home: through Tailscale**, **Away from home: over mobile data**, **Away from home: turn on Tailscale on this phone**, or **Only on your home network**. It's what the phone knows, not a live test. See [Connecting over Tailscale](../technical/tailscale.md). |
| **Browse this phone’s storage in the file manager** | **Off** (per PC) | Allows that specific PC to mount this phone's shared storage (or selected folders) as a folder in its file manager. |
| **Pair another PC** | Button | Opens the pairing screen to scan a QR code or pair nearby with another PC. |
| **Connect over mobile data** | **Off** | Allows this phone to stay connected to paired PCs over LTE/5G or across different networks when away from Wi-Fi. |

### 3. Access

Each permission row shows its live state (**On** / **Allowed** vs **Off**) and a direct button (**Allow** or **Manage**) that opens the exact Android system prompt or settings screen:

| Section & Setting | Power Level / Purpose |
| :--- | :--- |
| **Show notifications on your PC** | Grants Android Notification Listener access so phone notifications, inline replies, and actions work on your PC. Includes an **App info** helper on Android 13+ if **Allow restricted settings** is needed. |
| **Power level › Assist** | Enables G7 Link's Android Accessibility Service (`Assist` power level) so you can tap, swipe, and type on your phone from your PC during screen mirroring or via **Type on phone**. |
| **Power level › Elevated** | Sets up or manages the `Elevated` power level via Android's built-in Wireless Debugging (real-time touch dragging, gamepad, `app window` streaming, background clipboard sync, Android 15+ sensitive OTPs, in-call mute/hold/speaker, and Wi-Fi/Bluetooth toggles). |
| **Power level › Keep this phone connected** | On by default. Turns off Android's 7-day limit on the computers (and G7 Link itself) you allow to debug this phone, once `Elevated` runs through Wireless Debugging or your PC. They stay allowed until you remove them under **Wireless debugging › Paired devices** or with **Revoke USB debugging authorizations**. Turning it off puts the earlier limit back. Not shown with root or Shizuku. |
| **Do Not Disturb and silent mode** | Grants Notification Policy Access so your PC can toggle Do Not Disturb and set the ringer to silent. |
| **Screen brightness** | Grants Modify system settings (`WRITE_SETTINGS`) so your PC can adjust your phone's screen brightness slider. |
| **Background & battery › Stay reachable in the background** | Requests Android's unrestricted battery usage exemption (`REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`) and displays step-by-step instructions tailored to your phone's manufacturer (Samsung, Xiaomi, OnePlus, Oppo/Realme, Vivo, Huawei, Pixel) with a **Battery settings** button. |
| **Background & battery › Wake when PC is nearby (Companion Device)** | Associates your paired PC with Android's `CompanionDeviceManager` so Android wakes G7 Link automatically when your PC's Bluetooth LE beacon is in range. |
| **Calls on your PC** | Grants phone state, call log, and call control permissions. |
| **Contacts on your PC** | Grants contact read access so names and avatars appear in Calls and Messages on your PC. |
| **Text from your PC** | Grants SMS permissions to read and send texts on your PC. |
| **Photos and videos on your PC** | Grants media access (`Allow all` or `Select photos`) so you can browse your camera roll and get new screenshot alerts on your PC. |
| **All files access / Selected folders only** | Configures whether file manager storage mounting and folder sync can access your whole shared storage (`MANAGE_EXTERNAL_STORAGE`) or only specific folders you pick with Android's folder picker (`Add folder` / `Remove`). |

### 4. Features & Data (and About)

| Section & Setting | Options / Default | What It Does |
| :--- | :--- | :--- |
| **Clipboard › Background clipboard access** | **Allow** / **Manage** | Opens the `Elevated` Wireless Debugging setup so clipboard changes on your phone sync to your PC automatically in the background. |
| **Clipboard › Suggest actions for copied text** | **On** (default) | Shows context chips (**Open**, **Open in Maps**, **Call**, **Track**, **Email**) when text arrives from your PC. |
| **Control your PC › Touchpad speed** | `0.5x` to `2.5x` (`1.0x` default) | Adjusts the pointer sensitivity of the remote touchpad when controlling your PC from your phone. |
| **LocalSend › LocalSend** | **Off** (default) | Enables sending and receiving files with nearby LocalSend devices on your Wi-Fi network (always prompts before saving incoming files). |
| **Data & storage › Notification history** | Informational summary | Explains that notifications are mirrored live to paired PCs and not stored a second time on the phone. |
| **Data & storage › Clipboard history** | **On** (default) + **Clear** button | Toggles the Android Keystore AES-256-GCM encrypted 50-item (7-day / 128 MB) clipboard history on this phone and lets you clear it. |
| **Data & storage › Timeline** | `30d`, `90d` (default), `1y`, `All` + **Clear** button | Sets how long cross-device `Timeline` entries are kept on this phone (up to 5,000 items) and lets you clear them. |
| **Data & storage › Message cache** | **Clear** button | Clears temporary MMS staging files (automatically cleaned up after 5 minutes). |
| **Data & storage › Photo thumbnails & camera cache** | **Clear** button | Clears temporary Continuity Camera captures (automatically cleaned up after 24 hours). |
| **Data & storage › Received-file history** | **Clear** button | Clears the transfer log without deleting any saved files in `Download/G7Link`. |
| **Data & storage › Clear everything...** | Confirmation dialog | Deletes all clipboard history, `Timeline`, transfer records, and temporary caches on this phone while keeping your paired PCs and settings. |
| **About › G7 Link `<version>` & Check for updates** | **Check for updates** button | Shows the installed version and checks GitHub Releases (`https://api.github.com/repos/Astraque-Softwares-Ltd/g7link/releases/latest`) for SHA-256 verified APK updates. When there's an update, it's also an icon beside the PC's name on Home: tap it for what's new and **Update**. |
| **About › Update channel** | **Stable** (**Nightly** on a nightly build) | As on the PC. A paired PC tells the phone about new builds, so the phone rarely checks on its own: once a day on **Stable**, every six hours on **Nightly**, and when the app opens. |
| **About › Install updates automatically** | **On** | Installs a newer build by itself. Android 12 and later install it without asking once G7 Link has installed an update before; otherwise a notification asks for one tap. Needs **Install unknown apps** allowed for G7 Link. |

<p align="center">
  <img src="images/android-update.png" alt="About in the Android app with Install updates automatically" width="360">
</p>
