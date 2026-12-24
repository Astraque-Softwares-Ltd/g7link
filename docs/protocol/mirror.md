# Screen mirroring (protocol v1)

> Status: **v1.** Builds on [protocol v1](v1.md). License: CC BY 4.0.

A PC shows a phone's screen. The phone's user agrees each time (Android
asks); the phone then streams its screen as H.264 or, when both sides support
it, H.265 on a stream of its own,
and its sound, when the PC asks, on another (§5). The PC can also use the
phone with its mouse and keyboard (§4), and open the phone's apps in
windows of their own (§6).

## 1. Capabilities

| ID | Offered by | Meaning |
|---|---|---|
| `mirror.capture` | phone | Shares its screen when its user agrees |
| `mirror.view` | PC | Shows a phone's screen |
| `mirror.decode.hevc` | PC or phone | Decodes H.265 screen-mirroring streams |
| `mirror.input` | phone | Takes the PC's mouse and keyboard while mirrored (Assist: an accessibility service the user turns on; Elevated: injected input) |
| `mirror.audio.playback` | phone | Shares the sound of apps that allow it while mirrored (Android 10+) |
| `mirror.audio` | phone | Shares all its sound while mirrored (planned, Elevated) |
| `mirror.sound` | phone | Shares its sound on its own, without the screen (`sound_only`, §5) |
| `mirror.virtual_display` | phone | Runs apps on displays of their own, shown in windows on the PC (Elevated, Android 11+) |
| `mirror.listen` | PC | Plays a mirrored phone's sound |
| `mirror.sound.stats` | PC | Takes a phone's figures about the sound it sends (§5.1) |

Both devices must allow it: the `mirroring` device toggle, on by default,
on each side.

## 2. Control messages

`mirror.start`, `mirror.apps` and `mirror.act` are RPCs (`mirror/start`,
`mirror/apps`, `mirror/act`, [protocol v1](v1.md) §4.3); the rest travel on the `mirror` lane, one each
way, so they keep their order (§4.2 there).

```
RPC mirror/start   t = "mirror.start"   b = { max_size: uint, fps: uint, bitrate: uint, ? audio: bool,
                                              ? session: uint, ? app: text,
                                              ? stay_awake: bool, ? screen_off: bool, ? watch: text,
                                              ? sound_only: bool, ? apps_only: bool, ? agent: { name: text, thread: text } }
  answer: ok
RPC mirror/apps    t = "mirror.apps"    b = {}
  answer (paged): { apps: [{ pkg: text, label: text, ? icon: bytes }] }
RPC mirror/act     t = "mirror.act"     b = { session: uint, act: act }
  act = { do: "find", app: text } / { do: "look" } / { do: "tap", x: float, y: float, long: bool }
      / { do: "type", text: text } / { do: "scroll", x: float, y: float, dx: float, dy: float } / { do: "back" }
      / { do: "log", app: text }
  answer: { ? app: { pkg: text, label: text }, ? picture: bytes, ? elements: [element], ? log: text,
            ? error: text, ? apps: [text] }
  element = { role: text, ? text: text, ? state: text, x: float, y: float, w: float, h: float }

t = "mirror.stop"      id = n   b = { ? session: uint }              // mirror lane
t = "ok"               re = n
t = "mirror.power"              b = { ? stay_awake: bool, ? screen_off: bool }
t = "mirror.keyframe"           b = { ? session: uint }
t = "mirror.resize"             b = { session: uint, width: uint, height: uint }
t = "mirror.notice"             b = { ? session: uint, code: text }
t = "mirror.sound"              b = { on: bool }
t = "mirror.clock"     id = n   b = {}                               // mirror lane
t = "mirror.clock"     re = n   b = { now_us: uint }
```

Each mirroring is a **session** the PC numbers: 0 (the default) is the
phone's screen; any other is an app window (§6). A missing `session`
means 0.

- `mirror.start` (PC → phone): show me your screen, its longer side at most
  `max_size` pixels, at most `fps` frames a second, aiming for `bitrate`
  bits a second, and with `audio` (default false), its sound too. For the
  phone's screen (`session` 0), `stay_awake` keeps the phone's screen from
  timing out while mirrored, and `screen_off` (Elevated) turns the phone's
  physical display panel off while the mirror keeps running. The
  phone answers `ok` once it has asked its user; video follows only if the
  user agrees, and sound only if the phone can (it may share the screen
  without it). Errors: `DENIED` (mirroring is off for the PC; with the
  message `locked`, an app window (§6) asked for while the phone is
  locked), `UNSUPPORTED` (no `mirror.capture`). While the phone is locked,
  nothing starts without a tap on it: through Elevated, the phone asks its
  user as it does without it.
- `sound_only` (PC → phone, `session` 0 with `audio`, never with `app`,
  `watch`, `stay_awake` or `screen_off`): only the phone's sound, no video
  stream; the PC plays it without a window. Sent only to a phone that offers
  `mirror.sound`; one that doesn't answers `UNSUPPORTED`, so a phone that
  can't is never asked for its screen instead. `mirror.stop` (session 0)
  ends it.
- `watch` (phone → PC, `session` 0 only, never with `app`): Play on phone.
  Show what this PC player plays instead of the PC's screen, after the PC
  offered it with `media.watch` ([media.md](media.md) §4).
- `mirror.stop` (either way): stop. The PC stops reading the video stream;
  the phone stops sharing, restores normal display power, and finishes it.
- `mirror.sound` (PC → phone, `on`): stop sending the phone's sound to the PC
  so the phone plays it again, or start again. Not answered.
- `mirror.power` (PC → phone): update `stay_awake` and `screen_off` while
  mirroring the phone's screen (`session` 0). Not answered.
- `mirror.keyframe` (PC → phone): the decoder lost its place; send a
  keyframe next. Not answered.
- `mirror.resize` (PC → phone): resize an app window's display (`session != 0`)
  to `width × height` pixels. Not answered; the phone sends a new `config`
  packet on the video stream once its encoder restarts at the new size.
- `mirror.notice` (either way): something the other side should tell its
  user about that mirroring. From a phone, `code` is `input_blocked` when the
  phone refuses the PC's taps and keys (Xiaomi, Redmi and POCO phones do
  until **USB debugging (Security settings)** is on), and `locked` when the
  phone is locked: it drops the PC's taps and keys until it's unlocked, and
  says so once per lock. `stopped` says that the phone's user pressed Stop on
  an app an agent uses (§6.1); it goes out before that window closes. From a
  PC sharing its screen (`session` 0), `prompt`
  when it asks someone at the PC to choose the screen to share (GNOME's
  dialog; the picture comes once they do), and `no_window` when Play on
  phone ends because the player's window is gone. Not answered; either side
  ignores codes it doesn't know.
- `mirror.clock` (phone → PC, while the PC's screen shows on the phone): the
  PC answers at once with its monotonic clock (`CLOCK_MONOTONIC` on Linux),
  in microseconds: the clock its video packets' `time` is on (§3). The
  phone times the exchange on its own monotonic clock and keeps the answer
  with the shortest round trip among the last eight: the PC's clock minus
  its own is about `now_us` less the middle of the exchange, off by at most
  half that round trip. It asks at once, every second for the first five,
  then every five seconds. A phone answers `UNSUPPORTED`.

## 3. The video stream

The phone opens a bidirectional media stream with the header
`{ svc: "mirror", op: "video", v: 1 }` ([protocol v1](v1.md) §4.7), then
writes packets until it stops. The PC finishes its side, or stops reading, to
end the stream. The only thing it writes is one byte (any value) per packet
it has read, config packets included, and the phone keeps its video from
getting more than 250 ms ahead of those reports beyond a round trip. A PC
sharing its screen with a phone does the same, the other way round.

Each packet is:

```
u32 length (big-endian; counts everything after it)
u8  kind      // 0 config, 1 frame, 2 keyframe
u64 time      // capture time in microseconds, big-endian
    data
```

A phone's `time` is its own; only differences mean anything. A PC sharing its
screen stamps each picture with its monotonic clock (`CLOCK_MONOTONIC`, in
microseconds) at the moment the picture reached the app, before it's
converted or encoded, so that the phone, with `mirror.clock` (§2), can tell
how long a picture took from the PC's screen to its own.

- **config**: the stream's format, CBOR `{ codec: "h264" | "h265", width: uint,
  height: uint, ? session: uint, ? app_name: text }`. First, and again whenever
  it changes (the phone turned).
- **frame**: one H.264 or H.265 access unit (Annex B) that depends on earlier ones.
- **keyframe**: an access unit that starts fresh (an IDR/IRAP picture), with
  the codec's parameter sets before it (SPS/PPS for H.264; VPS/SPS/PPS for H.265).

Packets are at most 8 MiB. Video is BT.709, limited range.

The PC can also send its screen to the phone using the same packet format.
It uses H.265 when the phone advertises `mirror.decode.hevc` and the PC's
HEVC encoder starts successfully; otherwise it uses H.264 (High profile from
a hardware encoder). If the codec changes during a stream, the sender sends
a new config packet.

A PC sends its screen at its own size, each side rounded up to even, with
the codec's cropping for whatever its blocks add; only a screen whose longer
side is over the phone's `max_size` (at most 2560) is scaled down. It encodes
a picture when the screen changes, at most `fps` a second, and never the
same picture twice, so a still screen sends nothing. Keyframes come at the
start, when the phone asks (`mirror.keyframe`), and at least every 30 seconds;
none periodically in between. A phone therefore has to notice a lost packet
itself and ask for a keyframe.

## 4. Input

```
t = "mirror.input"   b = { type: "touch", action: "down" | "move" | "up", x: float, y: float }
                   | { type: "scroll", x: float, y: float, dx: float, dy: float }
                   | { type: "key", key: text }
                   | { type: "text", text: text }
                   | { type: "gamepad", buttons: uint, lx: int, ly: int, rx: int, ry: int, lt: uint, rt: uint }
```

Sent by the PC, not answered (input is only worth it right away), and
only to phones that offer `mirror.input`. Positions are fractions of the
screen as the phone shows it now (0 at the left or top, 1 at the right or
bottom), so they hold at any size and rotation.

- `touch`: one finger. At Elevated, the phone injects each down, move and
  up as it comes, so dragging is live. At Assist, Android plays a gesture
  whole, so the phone turns each down and up into a tap (barely moved), a long
  press (held 450 ms or more) or a swipe along the way it went, when it
  comes up.
- `scroll`: the mouse wheel at a point, in notches (positive: down or
  right); the phone swipes the other way.
- `key`: `back`, `home`, `recents`, `notifications`, `lock`, `enter`, `backspace`,
  `delete`, `left`, `right`, `up`, `down`, `tab`, `copy`, `cut`,
  `select_all`, `send`, `keyboard_on` or `keyboard_off`. Others are dropped (so
  phones from before `copy`, `cut` and `select_all` ignore them). `copy`,
  `cut` and `select_all` act on the focused text field. `send` presses the focused field's action through the
  accessibility service, or is a plain `enter` without it. `keyboard_on` and `keyboard_off` mark
  when a PC starts or stops typing on the phone (`session` 0) without
  opening a video stream; the phone shows a banner with a button to stop it
  (which sends `mirror.stop` for `session` 0 back to the PC).
- `text`: typed text (at most 4 KiB), into the focused text field. When the
  accessibility service (`InputService`) is running, non-ASCII / Unicode
  text is inserted directly into the focused editable node; at Elevated
  without the accessibility service, ASCII/Latin text is typed as key events
  and non-ASCII text is pasted via the phone's clipboard (`KEYCODE_PASTE`).
- `gamepad`: controller state forwarded from the PC's connected gamepad
  (`/dev/input/js*` on Linux). `buttons` is a 16-bit XInput-compatible button bitmask
  (D-pad up/down/left/right, Start, Back, L3, R3, LB, RB, Guide, A, B, X, Y);
  `lx`, `ly`, `rx`, `ry` are signed 16-bit thumbstick axes (`-32768..=32767`);
  `lt` and `rt` are unsigned 8-bit trigger axes (`0..=255`). At Elevated,
  the phone injects matching `KeyEvent` (`SOURCE_GAMEPAD`) and `MotionEvent`
  (`SOURCE_JOYSTICK`) inputs on the target display.

The desktop app maps the left button to a finger, right-click to Back,
middle-click to Home, Ctrl+C to syncing the phone's clipboard back to the PC,
and Ctrl+V to syncing the PC's clipboard (`clip.set`) and pasting/typing into
the phone. Dragging and dropping files onto the mirror canvas sends them to
the phone via the `files` service (`files.offer`). The app also offers a
**Type on phone** bar on Home (and in the Command Palette) to type on the
phone with the PC keyboard without mirroring its screen.

## 5. Sound

When the PC asked for it, the phone opens a second stream with the header
`{ svc: "mirror", op: "audio", v: 1 }`, with packets as in §3:

- **config**: the sound's format, CBOR `{ codec: "pcm_s16le", rate: uint,
  channels: uint }`: 16-bit little-endian PCM, channels interleaved, 8 to
  96 kHz, mono or stereo. First, and again if it changes.
- **frame**: a few milliseconds of sound (Android sends 10 ms of 48 kHz
  stereo, 1,920 bytes), whole sample frames only. At most 64 KiB: a larger one
  ends the stream.

A PC that doesn't offer `mirror.listen` resets the stream. The stream ends
with the video: when either side stops mirroring, or the connection drops.
With `sound_only` there's no video: the sound stream is all there is, and
it ends when either side stops or the connection drops.

With `sound_only` and `apps_only`, the sound is only what the apps in the
PC's app windows (§6) play: their media and games. Everything else stays on the
phone, these apps' calls, alarms and notifications included. The PC asks for it
when its first app window opens and stops it with the last; which apps it is
follows the windows, and there's silence while none is open on the phone. The
phone never asks its user about it: it refuses instead when it can't. A phone
that can't tell apps apart (before Android 13), or doesn't know `apps_only`
(before 0.1.37), sends all its sound. The PC asks again without `apps_only`
when its user turns the phone's sound on there.

On Android, the sound is what apps play (media, games, and apps that don't
say otherwise), captured with the screen share's consent and the
permission to record audio, which the phone asks for the first time a PC
wants the sound. Apps that don't allow playback capture, and calls, aren't
heard. Sharing all sound (`mirror.audio`) is planned for Elevated.

While mirroring, the phone's own speaker keeps playing with playback
capture, and the PC can mute its copy. Through Elevated the sound comes
from the remote submix, which takes it off the speaker. With only the sound
(`sound_only`), the phone turns its media volume to 0 for playback capture
and gives it back afterwards: a loopback capture is fixed volume, so the PC
still gets it at full level.

### 5.1 Figures

```
t = "mirror.sound_stats"   b = { last: bool, secs: uint, via: uint, packets: uint, read_gaps: uint,
                                 read_gap_max_ms: uint, peak: uint, full_scale: uint, dropped: uint,
                                 queue_max: uint, write_slow: uint, write_max_ms: uint, lost: uint,
                                 congestion: uint, cwnd_min: uint, rtt_min_ms: uint, rtt_max_ms: uint,
                                 relay: bool }
```

When sound is poor, the PC alone can't tell whether it was lost on the phone,
held up on the way or played late. So a phone tells a PC that offers
`mirror.sound.stats` how sending went: every 5 seconds while its sound stream
is open, and once more with `last` when it ends. Not answered. Everything
counts from the stream's start, and a missing field is 0:

- `via`: 1 for Android's playback capture, 2 for the Elevated helper with all
  sound, 3 for the helper with only the app windows' (§6). Others are unknown.
- `packets`; `read_gaps`, the ones that took more than 30 ms to capture, and
  the longest; `peak`, the highest sample without its sign; `full_scale`, how
  many samples were at the top of the range.
- `dropped`, packets the phone threw away because too many were waiting;
  `queue_max`, the most that waited; `write_slow`, packets that took more than
  20 ms to hand to QUIC, and the longest.
- `lost` and `congestion`, packets lost and congestion events on the path in
  use; `cwnd_min` in bytes; the range of the round trip; `relay`, whether it
  went through a relay at any time.

They are numbers about the sound, never the sound. A PC takes at most one a
second, keeps the newest per phone while it's connected, and writes the last
one in its log, at most every 10 seconds. It changes nothing it does.

## 6. App windows

With `mirror.virtual_display`, a PC can open one of the phone's apps in a
window of its own, beside whatever the phone's screen shows:

- `mirror.apps` (PC → phone) lists the apps that can open: launchable ones,
  by name, each with its package name and a small PNG icon (at most 8 KiB;
  at most 500 apps; the answer is paged, [protocol v1](v1.md) §4.4).
  Errors: `DENIED`, `UNSUPPORTED` (no `mirror.virtual_display`).
- `mirror.start` with `app` (a package name) and a `session` other than 0
  runs that app on a display of its own and streams it like the screen,
  with no prompt (Elevated was the user's consent). Its video stream's
  config packets carry `session` (the config's CBOR gains `? session:
  uint`). Its sound isn't on that stream: see `apps_only` in §5. `BAD_MESSAGE` when `app` and
  `session` don't go together.
- `mirror.input` gains `? session: uint`: input for an app window goes to
  its display. App windows take input whenever the phone offers
  `mirror.virtual_display`; the screen still needs `mirror.input`.
- `mirror.resize` with `session`, `width` and `height` resizes that window's
  virtual display (clamped to even dimensions within encoder limits, keeping
  density sensible) and restarts its H.264 encoder, sending a new `config`
  packet and keyframe so the app re-lays out at the new aspect ratio.
- `mirror.stop` and `mirror.keyframe` with a `session` are about that
  window; stopping one closes the app's display (the app closes with it).
  When the app closes its last activity on the phone, the phone finishes
  that session's video stream.

On Android, the Elevated helper (running as the shell user) makes a
virtual display for each window with its display IME policy set to hide the
soft keyboard, attaches an H.264 encoder drawing from it, and starts the app
there; the phone shows a notification while any app window is open, with a
button to close them all. An app an agent uses has a notification of its own
(§6.1).

### 6.1 An app an agent uses

An agent on the PC (see [agents](agents.md)) can use an app the phone's user
is building, in an app window marked as its own:

- `mirror.act` with `find` and `session` 0 looks for an app by package, by
  name, or by the one app with that text in either. It opens nothing. The
  answer carries `app`, or `error: "no_app"` with the names it could be.
- `mirror.start` with `app` and `agent` opens it. `agent` says who uses it:
  its `name` ("Claude", at most 40 characters) and the `thread` it works in
  (at most 40 bytes of letters, digits, `-` and `_`), which the phone's
  notification names and opens. The phone checks again and answers `DENIED` unless the app is debuggable (Android marks an
  app so when it's built to be debugged) or is Expo Go. Nothing the PC sends
  changes that, and G7 Link itself is never one. `BAD_MESSAGE` without `app`.
- The other acts name that window's `session`. Places are fractions of the
  display, text is at most 4 KiB, scrolls are in wheel notches. The phone
  does the act, lets the app settle, and answers with a `picture` (PNG or
  JPEG, at most 900 KiB, longer side at most 1568 pixels) and `elements`:
  what can be tapped or read on it, at most 120, each with at most 120
  characters of `text`, its `state` ("checked", "focused, empty") and its
  place. The text of a password field is never told. There are none when
  Android doesn't say; the picture is enough by itself.
- `log` with the app's package and `session` 0 answers the newest lines that
  app logged itself, at most 64 KiB, for the same apps `find` finds. It needs
  no window, so it also says why the last one closed.
- Before and after each one the phone checks what is in front on that
  display. When it isn't the app (a permission request, a share sheet,
  another app), it answers `other_app` with no picture and does nothing;
  only `back` still goes through. A window without `agent` is never used
  this way.
- What covers only part of the app and isn't the app's own (a password
  manager's suggestions) is grey in the picture and listed first among the
  elements as `hidden`; a tap or scroll there answers `other_app`. Where
  Android doesn't say what covers the app (before Android 11, or while
  another program reads the screen), the picture is as the display shows it.
- Once the PC's user takes the app over in its window, the PC sends their
  `mirror.input` there as for any app window, and no act until they give it
  back.
- Stop in the phone's notification sends the notice `stopped`, then closes
  the window. The PC takes the agent's permission back, so it must ask again.
- Other errors: `not_elevated`, `locked` (nothing happens while the phone is
  locked), `closed` (the window has gone), `failed`. An unknown one means
  `failed`. `DENIED` when mirroring or the toggle `agent_apps` is off for the
  device. `agent_apps` is on by default and checked on both devices; turning
  it off closes the apps agents have open there.

## 7. Latency over completeness

The stream is reliable, so a slow network would otherwise build up delay.
Instead, the phone keeps only a few packets waiting to go out: when that's
full it drops the picture and every one after it until a keyframe, and asks
its encoder for one. The PC likewise decodes everything it gets but shows
only the newest picture when it's behind, and asks for a keyframe when a
picture doesn't decode.

That queue fills only once QUIC stops taking data, and QUIC takes many
seconds of video on a slow link. So the phone also stops writing when it gets too far ahead of the PC's reports, until all that's
on its way has arrived; that wait also measures what the link carries, which
sets the encoder's bitrate. A frame with a keyframe queued behind it is
skipped.

A sender holds only when both are true: the oldest packet not yet reported is
more than 250 ms later than a round trip, and more than a quarter of a second
of the stream's bitrate (at least 32 KiB) is on its way. A late report of a
quiet stream alone says the other side's radio dozed, not that the link is
full. A PC sharing its screen makes no picture while it holds and sends the
newest one the moment the hold ends; it lowers its bitrate only after two
such measures in a row, each over at least 256 KiB, and never under 2 Mbit/s
for a sharp picture.

Sound has no keyframes and isn't held: a packet that doesn't fit the phone's
queue is dropped on its own. That queue, too, fills only once QUIC takes no
more, so on a link slower than the sound (1.5 Mbit/s) the sound waits in QUIC and
arrives late. It goes ahead of the picture.

The PC plays from a short buffer: 40 ms at first, and up to 160 ms while the
network delivers in bursts, for as long as it does. When the buffer runs dry it
plays silence and starts again at 40 ms. When more than 220 ms piles up it drops
the oldest sound, so sound stays in step with the picture.

## 8. Privacy

The screen and sound are never recorded or logged by either side. Android shows that
the screen is being shared (in the status bar), and the user can stop it
there, from the phone's notification, or from the PC.
