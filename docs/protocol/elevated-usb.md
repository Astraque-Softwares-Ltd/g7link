# Elevated over USB (and the PC's wireless adb)

> Status: **v1.** Builds on [protocol v1](v1.md). License: CC BY 4.0.

Elevated runs a small helper on the phone as Android's shell user
(`app_process`, from the app's own APK). The phone normally starts it through
its own wireless debugging. A phone plugged into a PC with USB debugging
allowed can instead ask that PC to start it, the way scrcpy starts its server.
So can a phone with no cable, when its Wireless debugging has paired that PC
(the PC is listed under **Paired devices** there) and both are on one network.

## 1. Capability

| Capability | Offered by | Meaning |
|---|---|---|
| `elevated.usb` | PC | Can start a phone's helper over adb |

A PC offers it while it watches adb for USB phones. The name is from when a
cable was the only way; the messages are the same over wireless adb.

## 2. Messages

One RPC, `elevated/usb.start` (phone → PC, [protocol v1](v1.md) §4.3), and
one message the other way:

```
RPC elevated/usb.start   t = "elevated.usb.start"   b = { apk: text, token: text, grants: [text], adb_port?: uint }
  answer: ok { port: uint }

t = "elevated.usb.retry"                 // PC → phone, on the elevated lane
```

The phone waits up to 95 seconds for the answer. The PC:

1. Refuses unless the request is valid (§3) and it finds the phone in adb:
   connected over USB, through that phone's own adb serial, or else, when
   the request has `adb_port`, over the phone's Wireless debugging (§4).
2. Runs each grant in the phone's shell, waiting up to 10 seconds for each.
3. Runs `CLASSPATH=<apk> app_process /system/bin
   app.g7link.android.elevated.InputServer <token>` and waits up to 15
   seconds for its first line, `ready <port>`.
4. Answers `ok` with that port, or an error.

The phone connects to the helper on `127.0.0.1:<port>` with the token, as when
it starts the helper itself, and only once the helper has proved to the app
that it runs as the shell user and holds that port. A port in an answer is
never enough by itself. The helper runs while the PC holds its adb shell:
until the phone asks again, the USB tunnel ends (or, without a cable, the
network or Wireless debugging goes), or the PC's node stops.

A phone asks when a PC connects, when its Wireless debugging turns on, and now
and then while Elevated is set up but not running. `elevated.usb.retry` has it
ask at once: the PC's user fixed what was wrong and pressed Try again.

## 3. What the PC accepts

The PC runs nothing but the app's own helper and grants, and only words the
shell reads as single words (letters, digits and `._/=~+-:`):

- `apk`: a path under `/data/app/` ending in `/base.apk`, containing
  `app.g7link`, without `..`, at most 512 bytes.
- `token`: 32 to 64 hexadecimal characters.
- `adb_port`: absent, or a port other than 0.
- `grants`: at most 8, each one of:
  - `pm grant app.g7link android.permission.<NAME>`
  - `appops set app.g7link <OP> allow` (`OP` in capitals and `_`)
  - `cmd notification allow_dnd app.g7link`
  - `cmd notification allow_listener app.g7link/<component>`

## 4. Without a cable

A phone that isn't plugged in can be reached through its Wireless debugging,
when its user has paired the PC there. Its port changes each time Wireless
debugging turns on, so the phone names it: `adb_port` in `elevated.usb.start`.
(adb finds it over mDNS only when built to, which the adb in Debian and Ubuntu
isn't, and a sleeping phone doesn't answer mDNS.)

A phone whose Wireless debugging is on finds the port (among its own listening
ports, or over mDNS before Android 17) and asks with it; a PC it is plugged
into uses the cable all the same. A PC that gets `adb_port` from a phone with
no cable:

1. Starts its adb server (`adb start-server`) if none answers.
2. Tells adb to connect to that port at each address the phone's connection
   comes from, IPv4 first, 3 at most (so not over the relay). adb signs in
   with the PC's own adb key: a phone that hasn't paired the PC refuses it.
   Android forgets a paired key after 7 days unless that limit is off (§6);
   only a cable or pairing again starts the 7 days over, connecting over Wi-Fi
   doesn't.
3. Before anything else runs there, checks the device is the phone that
   asked: `test -f <apk>` must succeed on it. Android makes up the directories
   in an installed APK's path at random for each install, so no other phone
   has that file.

The PC then goes on from step 2 of §2 on that adb connection. The connection
stays in adb afterwards, as after `adb connect`; the USB tunnel never uses it
(a link through adb over Wi-Fi stutters where a direct one doesn't). A PC from
before `adb_port` ignores it and refuses, as it has no cable to the phone.

Without `adb_port`, and no cable, the PC looks for the phone itself: a
connection its adb already has to one of the phone's addresses, or else the
ports Android gives out there (32768 to 60999). Other apps listen among those,
so the PC looks at each before it tells adb about one. It starts TLS first: a
port that shows a certificate isn't adbd's, and may be an open code box (§5),
which gets nothing more. Any other port gets adb's hello, and is adbd's when it
answers as adbd does (`STLS`, `AUTH` or `CNXN`, with the magic that goes with
it). An adb server told to connect to anything else lists it as a phone
that went offline and tries it again every few seconds; the PC disconnects
such a connection when it finds one at the phone's address.

Android turns Wireless debugging off when the phone leaves the network, and G7
Link turns it on again on the Wi-Fi networks its user trusts. It does so for a
phone paired with itself, and for one that a PC started without a cable: the
first time that happens, the phone takes it as set up, trusts the network it is
on, and from then on turns Wireless debugging on there when a PC connects.

Android 17 tells every app that Wireless debugging, USB debugging and
Developer options are off, whatever they are. So the phone doesn't go by the
setting there: Wireless debugging is on when adbd listens for it on the phone,
and the helper, which runs as the shell, reads the other two.

The PC remembers why it couldn't reach a phone, and gives the same answer
without trying again for 2, 4, 8, 15 and then 30 minutes when it searched, or
1, 5, 15 and then 30 minutes when Wireless debugging refused its key (adb
34.0.5, the one in Debian and Ubuntu, crashes after enough refusals). It tries
at once when the phone comes from another address or names another port, when
its user presses Try again, and after pairing (§5).

## 5. Pairing with a code

When Wireless debugging refuses the PC's key, the PC asks its user for the code
the phone shows under **Wireless debugging › Pair device with pairing code**.
That code box listens on a port of its own for as long as it is on the screen,
speaks TLS 1.3 from the first byte, shows a certificate for `C=US, O=Android,
CN=Adb`, and checks the code with SPAKE2 inside. It counts every connection
that isn't a pairing as a wrong code and closes after 20, so nothing connects
to it without need, and adb's hello never goes to it.

The PC finds the box at the addresses the phone's connection comes from:

1. The phone announces it over mDNS (`_adb-tls-pairing._tcp`), from those
   addresses only. An announced port is used as it is, without a look at it.
2. If nothing is announced within 1.5 seconds, the PC also looks at the open
   ports as in §4 and takes the one with that certificate.
3. If neither finds one, the user can type the port from the box.

The PC hands the code to its adb server as `host:pair:<code>:<address>` on the
server's socket. It never goes on a command line (which every program on the PC
can read) or into a log. The code must be 6 digits, and the answer has 20
seconds. When adb's server crashes on it, as adb 34.0.5 does, the PC starts the
server again and tries once more. A refusal is a **wrong code** only when the
box is still open after it; otherwise the box had closed.

Once paired, the PC forgets what it remembered about that phone and sends
`elevated.usb.retry`, so Elevated starts at once.

The phone can pair with itself the same way, with the code typed into G7 Link's
notification: it finds the box by its certificate on `127.0.0.1` (or over mDNS
before Android 17), keeps looking for up to 10 seconds, and gives each attempt a
limit. From Android 17 its setup steps send the user to the PC first, where the
box stays on the screen while the code is typed.

## 6. Android's 7-day limit

Android forgets an allowed adb key when it hasn't connected by cable for the
time in the global setting `adb_allowed_connection_time` (604800000 ms, 7 days).
0 means never, which is also what **Disable adb authorization timeout** in
Developer options sets.

The phone sets it to 0 through its shell helper once Elevated runs over adb,
whether the phone or a PC started it, and reads it back. A phone that refuses
keeps its limit, and nothing else changes. **Keep this phone connected**, under
Elevated, says what the user wants and is on at first; turning it off, or
turning Elevated off, puts the earlier value back. When the setting changes in
Developer options, the switch follows and the phone doesn't change it again by
itself. Root and Shizuku need none of this.
