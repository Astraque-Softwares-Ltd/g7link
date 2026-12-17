# G7 Link Security Review

**First reviewed:** 2026-10-10. **Checked against the code and corrected:** 2026-11-05, for 0.1.5.
**Scope:** every network, local IPC, elevated privilege, shared-memory and filesystem surface in `g7link-protocol`, `g7link-core`, `g7link-adb`, `g7link-desktop`, `g7link-vcam` and the Android app.

This is a review by the project, not an independent audit. It says what the code does and names what isn't protected. For the design, see [`docs/technical/security-model.md`](technical/security-model.md). To report a problem, see [`SECURITY.md`](../SECURITY.md).

---

## Summary

1. **Mutually authenticated sessions.** Each install has a persistent Ed25519 identity. Sessions (`ALPN = "g7link/0"`) run over QUIC with TLS 1.3 through `iroh`, which proves each side holds the key for its `DeviceId`. A connection whose `DeviceId` isn't in the local `peers` table is closed with `CLOSE_UNPAIRED` before anything else runs.
2. **Pairing needs a secret or a person.** Pairing (`ALPN = "g7link-pair/0"`) needs either a one-time 128-bit secret from a QR code or link, or a 6-digit code confirmed on both devices.
3. **Bounded input.** Frames are capped before allocation (`MAX_FRAME_LEN`, 1 MiB). Messages are validated, and every feature is gated by a per-device toggle.

### What isn't protected

- **After turning off Connect over mobile data, one idle relay connection stays until the next restart.** Nothing is published, looked up or relayed by then, and non-LAN sessions are closed. iroh 1.3 only lets go of its home relay when the endpoint closes.
- **Without a desktop keyring, the device key and clipboard history aren't sealed.** When no Secret Service answers, or it's locked and holds no G7 Link key yet, `identity.key` is stored with `0600` permissions and no other protection, and the core logs that it is. Anything running as your user can read it, and so can anyone who reads the disk without full-disk encryption.
- **The keyring protects against other accounts and offline disks, not against programs running as you.** While it's unlocked, any program in your session can ask the Secret Service for the same key. The same goes for anything else a program running as you can read.
- **Desktop packages aren't signed.** The `.deb`, `.rpm`, AppImage and tarball carry no GPG signature, so trust in downloads rests on HTTPS to GitHub and the published checksums. Android APKs are signed, and updates must carry the same signature.
- **LocalSend is an open LAN protocol.** Any device on the network can offer a file. It's off by default, and nothing is written until you accept.
- **Elevated gives G7 Link shell-level control of the phone.** That's what it's for. Its limits are in Surface 5.

---

## Surface 1: QUIC sessions, pairing and USB transport

**Code:** `core/g7link-core/src/{pairing,session,usb,node,store}.rs`, `core/g7link-adb/src/lib.rs`, `core/g7link-protocol/src/{pairing,frame}.rs`

**Threats:** a man in the middle on a shared network, silent pairing over USB, oversized or malformed frames, a paired device using a feature you turned off.

**Controls:**

1. **Short authentication string.** Both sides commit to 128-bit nonces first (`pair.commit` with `SHA-256(nA)`, then `pair.nonce`, then `pair.reveal`). The code is `uint32(HMAC-SHA256(nA || nB, "g7link-sas-v0" || idA || idB)[0..4]) mod 1,000,000` (`sas_code`). A man in the middle has a different key from the real device, so it changes `idA` or `idB`, and the commitment stops it choosing a nonce after seeing the other side's. It has a one-in-a-million chance of matching codes.
2. **One-time secret.** The QR secret is 128 random bits. It expires after 5 minutes (`PAIRING_TTL`) and is dropped after 5 failed attempts (`MAX_FAILED_ATTEMPTS`). The proof is `HMAC-SHA256(S, "g7link-pair-v0" || joining_id || host_id)`, checked in constant time.
3. **A link from outside the app never pairs by itself.** The phone asks first and names the PC.
4. **Consent on USB.** An unpaired phone on a USB cable starts the same 6-digit ceremony, confirmed on both devices. Android emulators don't start it on their own (`auto_pairs`). The tunnel only carries QUIC packets, so encryption and authentication don't depend on the cable. A tunnel that stops answering is closed and reopened (`TUNNEL_SILENCE_LIMIT`).
5. **ADB serials.** `is_serial_allowed` rejects malformed serials in everything that talks to `adb`, and `G7LINK_ADB_ONLY_SERIAL` limits a build to one device for testing.
6. **Frame cap.** `read_frame` rejects a length over 1 MiB before allocating.
7. **Per-device toggles.** See Surface 8 and the security model.
8. **Sealed data at rest.** `identity.key`, the clipboard vault (`clipboard_history.enc`, `clipboard_images/*.enc`) and queued clips, images, links and task alerts in `send_queue` (`QueueSeal`, including their titles) go through the platform `KeyProtector`. On the PC that's AES-256-GCM under a random key held by the desktop's Secret Service (GNOME Keyring, KWallet and others, over D-Bus), and none when there's no keyring (see above). On Android it's Android Keystore AES-256-GCM. A sealed device key is never read as a plain one: if the keyring can't be reached, the app stops and asks you to unlock it.

**Reported and fixed:** a private report pointed out that queued clips were plain text in SQLite and survived clearing, and that turning off Connect over mobile data left internet services running until restart. Both were real. Queued content is now sealed, older rows are sealed at startup, `secure_delete` is on, clearing removes it, and it's removed at its deadline. The switch now applies while running, with the one limit above.

---

## Surface 2: LocalSend server

**Code:** `core/g7link-core/src/localsend.rs`, `core/g7link-core/src/transfer.rs`

**Threats:** any host on the LAN can reach TCP 53317 when LocalSend is on. It can send huge headers or bodies, hostile file names, or try to upload into someone else's session.

**Controls:**

1. **Off by default.**
2. **Size caps.** `MAX_HEADER_BYTES` is 64 KiB, `MAX_JSON_BODY_BYTES` is 4 MiB, and an offer holds at most `files::MAX_FILES` (5,000) files.
3. **Consent first.** An offer waits for you to accept, for up to `APPROVAL_TIMEOUT` (60 seconds). No file bytes are written before that.
4. **Random session and per-file tokens** (`random_token`), checked before an upload is read.
5. **File names.** `safe_file_name` keeps only the last path component and replaces control characters. `storable_name` then replaces `<>:"|?*`, trims trailing dots and spaces, and prefixes reserved device names such as `CON` and `COM1`, so names stay portable. Folder paths go through the same steps, segment by segment. Both apply to transfers from paired devices too.
6. **Staged writes.** Bytes go to a `.part` file under `<data_dir>/incoming/localsend/<session_id>/` and move to Downloads when complete. `unique_path` never overwrites an existing file.

---

## Surface 3: Local automation API

**Code:** `desktop/app/src/local_api.rs`, `docs/api.md`

**Threats:** a web page in a local browser calling `127.0.0.1`, or a local process without access to your profile.

**Controls:**

1. **Off by default** (`local_api_enabled: false`).
2. **Loopback only.** Bound to `127.0.0.1`, default port 53320.
3. **Bearer token.** Every request needs `Authorization: Bearer <token>`, a 256-bit random secret in `<data_dir>/api-token.json`, compared in constant time. A missing or wrong token gets `401`. The token is only accepted in that header. If no secure random source answers, the API stays off.
4. **Browsers are refused.** A request with an `Origin` header gets `403`, whatever its token, and no `Access-Control-Allow-Origin` header is ever sent.
5. **Bounded requests.** `MAX_REQUEST_BYTES` is 256 KiB, with a 5-second I/O timeout (`IO_TIMEOUT`).

Anything running as your user can read `api-token.json`, so this API doesn't separate programs running as you.

---

## Surface 4: Single instance and launch requests

**Code:** `desktop/app/src/launch.rs`, `desktop/app/src/send_to.rs`, `desktop/app/src/linux/single_instance.rs`

**Threats:** another user signalling the app or writing requests, and malformed request files.

**Controls:**

1. **One instance per data folder.** `flock` on `<data_dir>/instance.lock`, and a Unix socket at `<data_dir>/instance.sock`, inside your private data folder. When that path is too long for a socket, it's in a folder of its own under `$XDG_RUNTIME_DIR` that only you can open (`core/g7link-core/src/instance.rs`).
2. **Requests are files in the data folder,** which only you can write to. A malformed one is removed and ignored.

---

## Surface 5: Elevated helper

**Code:** `android/app/src/main/kotlin/app/g7link/android/elevated/{InputServer,Elevated,HelperProof,ShizukuShell}.kt`, `core/g7link-core/src/elevated_usb.rs`, `docs/protocol/elevated-usb.md`

**What it is:** `InputServer`, from G7 Link's own APK, run through `app_process` as Android's `shell` user (UID 2000), started over Wireless Debugging, USB `adb` or Shizuku.

**Threats:** another app on the phone connecting to the helper, another app posing as the helper (or as `adbd`) to get what G7 Link sends it, or commands doing more than they should.

**Controls:**

1. **Loopback and a token.** Android's SELinux blocks regular apps from `shell`'s Unix sockets, so the helper listens on `127.0.0.1:<ephemeral port>`. Every connection must send a 24-byte (48 hex characters) `SecureRandom` token as its first line, compared with `MessageDigest.isEqual`, or it's closed before any command is read. The helper ends when the shell that started it goes.
2. **The helper proves it's the shell.** G7 Link is only told a port, and any app can listen on one. So before it connects, the helper must call `HelperProofProvider` with that port and the first 16 characters of the token. Android says which user the call comes from, and only `shell` and root are accepted. Until then nothing is sent to the port: not the token, the clipboard or what's typed.
3. **Fixed commands.** Lines are parsed as fixed verbs dispatched to Android APIs: finger and wheel events, keys, text, clipboard, gamepad, display power, app windows and device audio.
4. **A short list of shell commands.** The `C` verb runs only what's in `allowed`: expanding the notification shade, Wi-Fi, Bluetooth, hotspot, brightness `0..255`, and the grants G7 Link needs for itself, each named exactly. Anything else is rejected.
5. **Shizuku.** `ShizukuShell` answers only G7 Link's UID and Shizuku's, and runs only its checked grants and `InputServer`. It isn't used when Shizuku runs as root.
6. **Sensitive clips stay.** A clip marked `EXTRA_IS_SENSITIVE`, as password managers do, isn't read or sent.

**Limit:** the token is what separates other apps from shell-level input. It isn't written where other apps can read it, but anyone who already has `shell` or root on the phone can do these things anyway.

---

## Surface 6: Virtual camera shared memory

**Code:** `desktop/vcam/src/shm.rs`, `desktop/app/src/webcam.rs`, `desktop/app/src/linux/vcam.rs`

**Threats:** another local user writing frames into the camera, a planted file or symlink in place of the mapping, bad frame headers, and torn reads that show half a frame.

**Controls:**

1. **Who can open it.** The mapping is a file named `g7link_shm_<uid>_vcam_frame_v2`, in `$XDG_RUNTIME_DIR` when that folder is yours and private, otherwise in `/dev/shm`. It's created with `0600` permissions and `O_NOFOLLOW`, and refused unless it's a regular file you own.
2. **Bounds.** Frames are limited to `MAX_WIDTH` × `MAX_HEIGHT` (3840 × 2160) and `MAX_FRAME_BYTES`.
3. **No torn reads.** Readers check a sequence counter around each copy and discard the read if it changed.

**Limit:** the camera itself is a `v4l2loopback` device. Any local program allowed to open that device can read or write it, as with any V4L2 camera.

---

## Surface 7: Phone storage and PC folders

**Code:** `core/g7link-core/src/storage.rs`, `core/g7link-protocol/src/messages.rs`, `android/.../storage/PhoneStorage.kt`, `desktop/app/src/storage.rs`, `desktop/app/src/linux/storage.rs`, `desktop/app/src/pc_storage.rs`

**Threats:** paths escaping the shared root, or files reaching the PC under names that misbehave.

**Controls:**

1. **Path validation.** `is_valid_storage_path` accepts relative paths only: at most 1,024 bytes and 32 segments, each at most 255 bytes, with no leading `/`, `.` or `..` segments, `\`, or control characters.
2. **Canonical paths on the phone.** `PhoneStorage` resolves paths canonically, so symlinks can't leave the storage root. It never exposes `/data`, `Android/data`, `Android/obb` or G7 Link's own folders.
3. **Names on the PC.** The mount doesn't list a phone entry whose name is empty, `.`, `..`, or contains `/`.
4. **Linux mount.** The FUSE mount at `~/G7Link/<Phone name>` uses `nosuid,nodev,default_permissions` and only your user can reach it.
5. **Toggles.** Storage needs the `storage` toggle (off by default). Over a relay it also needs `remote_files` (off by default).
6. **Photos.** A paired PC with the `photos` toggle on can move photos to the phone's trash (`photos.delete`), without a prompt on the phone, when the phone has All files access. It can't delete anything for good.
7. **PC folders on the phone.** `pc_storage.rs` exposes only `Downloads`, `Documents`, `Desktop` and `Pictures`, only when **share_pc_storage** is turned on, and rejects `.` and `..` segments.

---

## Surface 8: PC capabilities a phone can reach

**Code:** `core/g7link-core/src/{features,mirror,remote,storage}.rs`, `desktop/app/src/{core_host,pc_mirror,pc_audio_stream,pc_notifications,pc_storage,input_share}.rs`, `desktop/app/qml/MainWindow.qml`

**Threats:** a paired phone, possibly in someone else's hands, silently watching or controlling the PC.

**Controls:**

1. **Sharing the PC's screen.** `pc_mirror` is off by default and separate from `mirroring`. When it's off, a request is denied and the PC asks (`NodeEvent::PcMirrorRequested`): **Not now**, **Allow** (this session only) or **Allow for this device**. While sharing, the PC shows a banner with **Stop sharing**.
2. **Controlling the PC.** Input into a PC needs `remote_input`, off by default, on the PC itself: `pc_mirror.rs` and `mirror.rs` check it before injecting, and `remote.rs` asks the first time. The check sits on the PC because the PC is what's being controlled. A phone doesn't apply it to itself.
3. **What the PC advertises.** `compute_capabilities` advertises `mirror.capture` only when `pc_mirror` is on for a device or sharing is active, and `mirror.input` and `input.inject` only when `remote_input` is on for a device.
4. **No silent toggles.** Starting a session doesn't change a device's toggles.
5. **Off by default:** streaming PC audio (`stream_pc_audio_to_phone`, set on the PC or by a phone with `media` on). **Off by default and set only on the PC:** forwarding PC notifications (`forward_pc_notifications_to_phone`) and sharing PC folders (`share_pc_storage`).
6. **Phone's camera and microphone.** Starting them from a PC needs a tap on the phone, except for a PC you chose under **Start the camera and microphone without asking** (Elevated, off by default).
7. **Moving control between devices.** `input_share.rs` tracks which device the PC is controlling. Moving the cursor across a screen edge onto the phone is not built.

---

## Surface 9: Updates

**Code:** `desktop/app/src/{updater,feed,update_relay}.rs`, `android/.../update/AppUpdater.kt`. Details are in the [security model](technical/security-model.md#automatic-updates-and-release-verification).

**Threats:** a tampered download, a local program swapping the file before a root install, or a paired device pushing a build.

**Controls:**

1. **HTTPS, size caps and SHA-256.** A feed can only point at this repository's own release files, each with a hash that the download must match.
2. **Android** installs only over the same signature.
3. **Root installs check their own copy.** A `.deb`, `.rpm` or `/opt` tarball update runs through `pkexec`, which asks for the administrator password. The root step copies the file into `/var/cache/g7link-update` (owned by root, `0700`) and checks its SHA-256 again there before installing it.
4. **Hints between devices never name a file or hash.** They only start a check of the receiver's own feed.
5. **Same kind of install.** An AppImage, `.deb`, `.rpm` or tarball install updates only with its own kind of file.

**Limit:** see "What isn't protected": desktop packages aren't signed.
