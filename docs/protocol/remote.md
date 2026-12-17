# Input service (`input`, protocol v1)

> Status: **v1.** Builds on [protocol v1](v1.md). License: CC BY 4.0.

A phone acts as a touchpad, keyboard, and presentation remote for a paired PC.
The service is `input`: its messages are `input.*`, its streams `input/*` and
its capabilities `input.*`. (Its per-device toggle keeps the stored key
`remote_input`.)

| Message | Lane ([protocol v1](v1.md) §4) | Dir |
|---|---|---|
| pointer motion, scroll, laser | datagram `0x01` (§2.1), else the `input/motion` stream | phone → PC |
| `input.event` → `ok` | `input` lane, with `id` | phone → PC |
| `input.text_watch` | `input` lane, one way | phone → PC |
| `input.text_state`, `input.text_focus` | `input` lane, one way | PC → phone |
| `input.check` | RPC `input/check` | phone → PC |
| `input.app_icon` | RPC `input/app_icon` | phone → PC |

The Bluetooth channel carries most of these too ([Bluetooth](bluetooth.md)
§4.4), each with `id`/`re` as on control.

## 1. Capability and permission

| ID | Offered by | Meaning |
|---|---|---|
| `input.inject` | desktop | Accepts pointer, keyboard, and presentation input from a paired phone |
| `input.text_mirror` | desktop | Takes `edit` and `caret` input and tells watching phones about its focused field (§2.4) |
| `input.app_icon` | desktop | Names the focused app's icon in its text states and serves it (§2.4) |

Input is governed by the `remote_input` per-device toggle on the PC, which is
**off by default**. While `remote_input` is off for a phone:

- The PC refuses every input from that phone (`DENIED` on requests;
  datagrams are dropped without injecting anything).
- The first time a phone asks while the toggle is off, the PC prompts the user
  once to allow or decline remote input for that phone. The user can also
  change the toggle at any time in the phone's device settings on the PC.

## 2. Transport

### 2.1 QUIC datagrams (channel tag `0x01`)

Continuous, loss-tolerant motion travels in QUIC datagrams (`RFC 9221`,
[protocol v1](v1.md) §5) prefixed with the one-byte tag `0x01`, followed by
at most 256 bytes of CBOR-encoded `Input`:

```
+--------+-----------------------+
|  0x01  |  CBOR Input (≤ 256 B) |
+--------+-----------------------+
```

If QUIC datagrams are unavailable on a connection, the sender opens a
stream with header `{ svc: "input", op: "motion", v: 1 }` and sends
`input.event` frames there. Pointer motion (`type = "move"`) **MUST NOT** be
sent in an `input.event` request.

The PC adds up motion it can't inject at once: consecutive moves, and
consecutive scrolls, waiting to be injected are summed, never dropped.

Datagram-eligible `Input` variants:

```
{ type: "move",   dx: float32, dy: float32 }
{ type: "scroll", dx: float32, dy: float32 }
{ type: "laser",  on: bool, x?: float32, y?: float32 }
```

### 2.2 Requests

Discrete actions that must arrive in order go on the `input` lane; the
permission check when the remote screen opens is an RPC:

```
RPC input/check   t = "input.check"   b = {}
  answer: ok

t = "input.event"  id = n  b = Input             // input lane
t = "ok"           re = n
```

**`input.check`** verifies whether the PC currently accepts remote input from
the sender. If `remote_input` is off, the PC answers `DENIED` and shows
its one-time prompt if it hasn't already asked for this phone.

**`input.event`** executes a discrete input action (`button`, `scroll`,
`text`, `key`, `slide`, `laser`, `edit` or `caret`). Sending `type = "move"`
in `input.event` is rejected with `BAD_MESSAGE`. Errors: `UNSUPPORTED` when the receiver does
not offer `input.inject`, `DENIED` when `remote_input` is off for the sender
or rate-limited, `BAD_MESSAGE` when values are out of bounds or name an
unknown key.

### 2.3 Text focus (PC → phone)

```
t = "input.text_focus"  b = { editable: bool }
```

A PC that offers `input.inject` tells each connected phone with `remote_input`
on whether what has the keyboard focus takes text, each time that changes. It
has no reply. The phone may open its keyboard while its remote is showing,
and close it again if it opened it by itself. A Linux PC reads the focus from
the accessibility bus (AT-SPI), so apps that don't publish accessibility
aren't seen.

### 2.4 The focused field (`input.text_mirror`)

```
t = "input.text_watch"  b = { on: bool }                        (phone → PC)
t = "input.text_state"  b = TextState                           (PC → phone)

TextState = { focus: u32, field?: u64, epoch?: u32, rev: u32, applied: u32,
              kind: "mirror" | "opaque" | "secret" | "none",
              app?: text, label?: text, window?: bool, multiline?: bool,
              start?: u32, before?: text, after?: text, anchor?: u32,
              more_before?: bool, more_after?: bool, icon?: text }

RPC input/app_icon   t = "input.app_icon"   b = { key: text }  (phone → PC)
  answer: ok { png: bytes }
```

A PC that offers `input.text_mirror` keeps a phone's typing box and its
focused field the same. The phone sends `text_watch` `on` while its box is
open (and `false` when it closes); while it watches, and has `remote_input`,
the PC sends a `text_state` each time the focused field, its text or its
caret changes, and one at once for each `text_watch` with `on`, on the path
it came on (the session, or the Bluetooth link: bluetooth.md §4.4). Neither
has a reply. A phone drops a state whose `rev` isn't newer than the last one
it took for the same `focus` (one sent on the path used before can land
after a newer one).

- `focus` changes on every focus move; `field` is the same each time the
  focus comes back to one field (0 when the PC can't tell), and means nothing
  off the PC. `epoch` changes when someone used the PC's own keyboard or mouse
  in a field whose text isn't shared, so what a phone typed there may not be
  there any more. A phone keeps what it typed and marks it as possibly out of
  date; it never empties its box for that alone. Input the PC is typing for a
  phone, and for 400 ms after, never changes the epoch.
- `mirror`: the PC reads the field (AT-SPI). `before` and `after` are the text
  around the caret (at most 4096 and 1024 UTF-8 bytes), `start` is where
  `before` starts and `anchor` where a selection starts; offsets count Unicode
  scalar values. Over the Bluetooth link `before` and `after` are shorter
  (bluetooth.md §4.4), and `more_before`/`more_after` say so. `opaque`: the field takes text but its app doesn't share it,
  or it's a terminal, or (`window`) the PC only knows the window that has the
  focus. `secret`: a password field; nothing is read. `none`: nothing takes
  text. `label` is the field's name, or the window's title; it and the text
  are never logged.
- `applied` is the last `edit` or `caret` `seq` from that phone that ran
  before the state was read.
- A rich field (a browser's contenteditable, whose text holds U+FFFC for
  each paragraph) is `mirror` with its paragraphs as lines joined by `\n`;
  offsets count in that text. A range across paragraphs may not be
  selectable: the PC then moves there with the arrow keys.
- When a field is found in a window that stood for it until then (`window`),
  an `edit` carrying the window's `focus` still runs for 2 s.
- `icon` (PCs that also offer `input.app_icon`): the focused app's icon, 16
  lowercase hex characters. The phone fetches it with `input.app_icon` and
  caches it by that key; a changed icon has another key. The reply is a PNG of
  at most 16 KiB (`NOT_FOUND` for a key the PC no longer has), only for a
  phone that has `remote_input`. Without an icon, the phone shows `app`.

## 3. Input payloads

```
Input =
  | { type: "move",   dx: float32, dy: float32 }
  | { type: "button", button: Button, action: ButtonAction }
  | { type: "scroll", dx: float32, dy: float32 }
  | { type: "text",   text: text }
  | { type: "key",    key: text, mods?: [KeyMod] }
  | { type: "slide",  action: SlideAction }
  | { type: "laser",  on: bool, x?: float32, y?: float32 }
  | { type: "edit",   focus: u32, seq: u32, range?: [u32, u32],
      moves?: i32, backspaces?: u16, text?: text }
  | { type: "caret",  focus: u32, seq: u32, caret: u32, anchor: u32 }

Button       = "left" | "right" | "middle"
ButtonAction = "down" | "up" | "click"
KeyMod       = "ctrl" | "alt" | "shift" | "win"
SlideAction  = "next" | "previous" | "start" | "stop" | "black"
```

- **Pointer motion (`move`):** relative displacement in logical pixels (`dx`
  right, `dy` down), each finite and within `[-4000, 4000]`. Dragging holds a
  button with `button` `down`, sends `move` datagrams, and finishes with
  `button` `up`.
- **Buttons (`button`):** `left`, `right`, or `middle` mouse button `down`,
  `up`, or `click` (press and release). If a session ends or `remote_input` is
  turned off while a button is held down, the PC releases the held button.
- **Scroll (`scroll`):** horizontal (`dx`, positive right) and vertical (`dy`,
  positive down/towards the user) in wheel notches
  (fractions allowed for smooth scrolling), each finite and within
  `[-200, 200]`.
- **Text (`text`):** 1 to 256 UTF-8 bytes of printable Unicode text (no control
  characters). Typed with the keys of the user's keyboard layout where it
  has them, otherwise through the RemoteDesktop portal, XTest, `wtype` or
  `xdotool`.
- **Keys (`key`):**
  - Named keys: `enter`, `backspace`, `tab`, `escape`, `space`, `left`,
    `right`, `up`, `down`, `home`, `end`, `page_up`, `page_down`, `delete`,
    `f1` to `f12`, `win`.
  - Modified keys: a single ASCII lowercase letter (`a` to `z`) or digit
    (`0` to `9`) when `mods` is non-empty (up to 4 modifiers from `ctrl`, `alt`,
    `shift`, `win`).
  - Named shortcuts (with empty `mods`): `copy` (`Ctrl+C`), `paste`
    (`Ctrl+V`), `cut` (`Ctrl+X`), `undo` (`Ctrl+Z`), `select_all` (`Ctrl+A`),
    `task_view` (`Win+Tab`), `lock` (`Win+L`). A PC that knows a terminal
    has the focus pastes there with `Ctrl+Shift+V`.
- **Edits (`edit`, `input.text_mirror`):** one change of the focused field,
  run as one paced burst of keys so nothing overtakes anything. With `range`,
  those characters of a mirrored field are selected and `text` typed over
  them; without, the caret moves `moves` characters (negative: left, at most
  512), `backspaces` characters before it are deleted (at most 512) and `text`
  (at most 1024 bytes, `\n` and `\t` allowed) is typed. A new line is
  Shift+Enter, except in terminals, password and one-line fields. Characters
  the PC's keyboard layout lacks are typed by their code (Ctrl+Shift+U). The PC
  answers `"stale focus"` when `focus` (other than 0) isn't its focus any
  more, and an error when nothing was typed (the PC is locked, say).
- **Caret (`caret`, `input.text_mirror`):** puts a mirrored field's caret at
  `caret`, selecting from `anchor`.
- **Presentation (`slide`):** `next` (next slide), `previous` (previous
  slide), `start` (`F5`), `stop` (`Escape`), `black` (`B`).
- **Laser pointer (`laser`):** when `on` is `true`, `x` and `y` are finite
  fractions of the PC's primary screen (`0.0..=1.0`, left-to-right and
  top-to-bottom). The PC draws a bright dot in a frameless, always-on-top,
  click-through overlay window and fades it out when `on` is `false` or updates
  stop arriving.

## 4. Validation and rate limiting

- The PC validates all bounds and key names before touching the OS input APIs.
- Per-peer token buckets bound incoming rates (480 motion events/s with
  burst 120; 500 `input.event` requests/s with burst 500, which voice
  typing's runs of backspaces need).
- Implementations **MUST NOT** log typed `text` ([protocol v1](v1.md) §11).
- While the PC session is locked (as its login service said last), the PC
  drops `text`, `key` and `slide` input, so a phone can't type into the unlock
  prompt. Pointer moves, button
  presses and scrolling still work, and so do the media and volume keys
  (`volume_up`, `volume_down`, `volume_mute`, `play_pause`, `next_track`,
  `prev_track`) without modifiers. The same holds for typing from a mirrored
  PC screen and from deck tiles. The phone isn't told; the input is just
  dropped.
