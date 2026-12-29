# Changelog

All notable changes to G7 Link. Versions follow
[semantic versioning](https://semver.org); before 1.0, a minor version may
change things that need a step from you, and its notes say so.

## 0.1.48 (2026-12-29)

### Added

- **"Relaunch to update" on the PC.** Install a new version while G7 Link is open,
  with apt or the install command, and this button takes the place of "Update
  available" in the sidebar. A click closes the old version and
  opens the new one, and asks first when that would end a recording, a call or a
  transfer.
- **New versions come with `sudo apt upgrade`** on Debian, Ubuntu and what's based
  on them. The package adds G7 Link's own apt source, signed. Delete
  `/etc/apt/sources.list.d/g7link.sources` if you'd rather not; it stays deleted.

### Changed

- **The phone looks for updates each time you open the app**, so the icon on Home
  is there when an update is. It used to look once a day, unless a PC told it.
- **The PC looks for updates each time you open the window** too, and "Check for
  updates" is now also in the G7 menu.

### Fixed

- **An update that was found stays on screen** while the phone looks for a newer
  one, and when it can't be reached.
- **G7 Link opens again after it updates itself** on Debian, Ubuntu, Fedora and
  openSUSE. It could close and stay closed.

## 0.1.47 (2026-12-29)

### Changed

- **A chat with an agent opens with its last ten exchanges**, on the phone and on
  the PC: what you wrote and what was answered, not the end of one long answer.
- **Older messages load as you scroll up**, before you reach the top. What you're
  reading stays where it is, and "Earlier" is still there to tap.

### Fixed

- **Your own messages show in chats from the Claude desktop app.** The app puts a
  note of its own in front of each one, and G7 Link left out the whole message
  because of it, so such a chat was one endless answer. What you send while Claude
  is working now shows too, and so do text you pasted and a message that's only a
  picture. The summary Claude makes of a long chat no longer passes for a message
  of yours.
- **"Earlier" brings in messages.** It used to load 50 of an agent's steps, and a
  long answer has more than that, all of them folded behind "Worked for …": the
  time changed and nothing else did. The steps are now left out until you open
  that line, and very long ones come in parts, with "Show earlier steps".
- **Earlier messages stay once they're loaded.** In a chat with many steps, the
  phone and the PC let go of them again right away.

## 0.1.46 (2026-12-29)

### Changed

- **On the phone, screens and tabs switch at once.** Nothing slides or fades, the
  last screen's text no longer lies over the next one for a moment, and a tap
  draws no background behind a tab.
- **The phone's tab that's open has a solid icon** in the accent colour and a
  stronger name; the others are outlines.
- **Auto-zoom goes back to the whole screen before it zooms in somewhere else.**
  Each zoom shows one place and stands still, instead of moving across to the
  next. Where there's no time to go out and in again, all of the screen stays in
  view.

### Fixed

- **Loading earlier messages of an agent moves nothing.** On the phone and on the
  PC, older ones go in above what you're reading, which stays exactly where it
  is, as in any chat. A thread whose newest page doesn't fill the screen loads
  the one before it by itself. On the phone, what you loaded also stays when the
  connection comes back, instead of being let go.
- **Scrolling with a touchpad in the PC app.** Pages moved less than half as far
  as in other apps for the same swipe, and stood still for the first moment of
  each one. They now start with your fingers, go as far as in GNOME's own apps,
  and glide on everywhere after you lift them.
- **Long call and contact lists scroll smoothly.** Rows are used again instead of
  being made anew for every one that comes into view.

## 0.1.45 (2026-12-28)

### Added

- **Controls at the edge of the screen while you record**: Stop, the time,
  Pause, Start over, Delete, Draw, the microphone and the camera. They stay in
  front of everything, and drag to any edge of the screen. **They're never in
  the video.** Where a desktop shows windows in a way that they can't be taken
  out of the picture, they're only there beside what you record, or not at all.
  Pause a recording to find the switch that turns them off.
- **The video in Videos is zoomed in by itself.** After "Stop and save" the
  zooms are made at once, and a notification says when they're done. You can
  still open the recording in Screen Recordings to change them, or take them
  all out again: the picture without them is kept for 30 days. Auto-zoom in the
  recorder's window turns this off.

### Changed

- **Updates are a quiet row at the bottom of the sidebar.** Click it to see
  what's new, how large the download is, and Update or Later. It shows how far
  the download is, and afterwards what came with the new version. The
  notification comes once per version, and opens the same thing instead of
  installing at once.
- **On the phone, an update is a small icon beside the PC's name** instead of a
  large row on Home. Tap it for what's new and Update.
- The Auto-zoom switch beside a recording that's open is only for that recording.

## 0.1.44 (2026-12-28)

### Added

- **Auto-zoom for screen recordings.** Open a recording, and it zooms in where
  you clicked and worked, and back out in between. The zooms are blocks under
  the timeline: move, stretch or remove them, choose how near they go, drag the
  picture to show another part, or press Z to add one. One switch turns them all
  off. Your file stays as it is until you save, and only the zoomed parts are
  made again.
- Recordings made before this one can be zoomed by hand. Auto-zoom needs to know
  where the pointer went, which is noted from now on, in the file itself.
- **Rings around clicks on more Wayland desktops,** where G7 Linux runs with
  its input helper and the desktop tells where the pointer is.

### Changed

- **Home starts with the phone**: its maker's mark, its name, and its battery as
  a ring. How it's linked, and to which PC, is one line below. That line still
  checks the connection when clicked, and has Disconnect at its end.

### Fixed

- **The recorder's window stays still** when you change between Screen, Window,
  Area and Camera. It changed its height each time, and for a moment showed
  everything in the wrong place.
- **"Use hotspot" says what happens.** With G7 Link's window closed, a click on
  the offer showed nothing at all. Now a notification says that the phone is
  being asked, then that this PC is connected, or what to do and "Try again".
- **The phone notices when its hotspot didn't turn on,** and asks you on its
  screen. Update G7 Link on the phone for this and the next one.
- **The PC reaches the phone over Bluetooth when the network is gone,** for its
  hotspot or to ring it. The phone waited for the PC in a way that saves power
  and nearly always missed it. Now it looks for the PC itself.
- **A PC without Wi-Fi isn't offered a hotspot** it couldn't join.
- **This PC joins a hotspot you turn on yourself** after the offer couldn't
  reach the phone or turn it on.
- **Trimming works without a graphics card that encodes video.** Where much
  changed on the screen, it could end with "The video couldn't be made".
- **G7 Link stays connected to the desktop** when another program sends it a
  message with parts it doesn't know, thanks to zbus 5.19.1.
- **No loading pointer left behind** on GNOME after the recorder is opened with
  its keys. It stayed for 15 seconds if no other G7 Link window was open.

## 0.1.43 (2026-12-27)

### Added

- **Ctrl+Alt+R opens the screen recorder,** closes it again, and stops a
  recording. Choose other keys for it in Settings › Shortcuts, or turn it off.
- **Shortcuts changed in the desktop's own settings are taken over,** on GNOME
  and KDE, so both places show the same keys.

### Fixed

- **Shortcuts work after signing in on Wayland.** When G7 Link started together
  with the desktop, Ctrl+Alt+Space and the others did nothing until it was
  started again.
- **Changed shortcuts work right away on GNOME and KDE,** which went on with the
  first keys.
- **Saying no to a new shortcut keeps the others,** and the desktop doesn't ask
  again at every start. "Ask again" in the settings brings the question back.
- **A shortcut brings its window to the front on GNOME** when that one was open
  behind another, and no longer leaves a busy pointer.

## 0.1.42 (2026-12-27)

### Added

- **Record this PC's screen.** "Record Screen" in the G7 menu, the command
  palette, the tray and the G7 Linux launcher records the screen, one window
  or an area you draw, with the PC's sound and a microphone, to one MP4 in
  Videos. Your camera can be in it, in a bubble you drag to its place, for a
  while as all of the picture, or alone. Choose the microphone, the picture
  size, 30 or 60 frames a second and how large the file gets, with a
  countdown, and pause, resume, start over or stop from the window, the
  notification or your own shortcuts. Left alone, it picks what the PC keeps
  up with, and records fewer frames rather than stutter when the PC is busy.
  It pauses when the PC locks, stops in time when the disk fills up, and gets
  a recording back after a crash. Nothing leaves the PC.
- **Control a recording without opening anything.** The tray icon shows that
  the PC records, and its menu pauses, stops, mutes and switches the camera.
  A small bar does the same where it can't get into the video, and there are
  shortcuts and commands for all of it. Notifications stay hidden while a
  screen is recorded, unless you want them in it.
- **Less background noise in screen recordings.** A fan or hiss is taken out
  of the microphone, on the PC itself. It can be turned off.
- **Draw on the screen while you record it.** What you draw is in the video
  and fades away by itself. Start it from the tray, a shortcut or the paused
  recorder, choose a colour with 1 to 5, and end it with Escape.
- **Speaker notes for recordings.** Write down what you want to say and read
  it while you record a window, the camera or another screen. The text can
  roll by itself, and never gets into the video.
- **Clicks can be shown in a recording,** as a ring around the pointer: on X11,
  and on GNOME with the G7 Linux Companion extension 1.6 or newer.
- **Watch, trim and join your screen recordings.** They're listed with a
  picture of each. Pull the ends in, cut parts out, or join several into one,
  without losing quality. The old recording goes to the trash, and what you
  cut can be put back until you save.

### Fixed

- **G7 Link starts on Wayland desktops without X11 programs.** It stopped
  working right after it started there.
- **The phone's laser pointer shows on the PC,** on X11. The dot never appeared.
- **Covers of what the PC plays are clear on the phone.** Those that had to be
  made smaller first came out with garbled edges.

## 0.1.41 (2026-12-25)

### Added

- **The Doctor spots a cable and Wi-Fi that get in each other's way.** With
  both on one network, a PC can take its own other card for another device and
  lose its connection. The Doctor names the two cards and fixes it, for good,
  with one click.

## 0.1.40 (2026-12-24)

**Update both together** for the sound and the offline reasons.

### Added

- **G7 Link says why a device is offline.** Home on both sides gives the
  reason it can tell: asleep, on another network, no network, G7 Link closed,
  or something in between that blocks the way, and what helps. The Doctor
  lists the last drops with their reasons.

### Changed

- **The phone's sound on the PC is steadier.** The PC keeps a little more
  sound ahead when the connection is uneven and less when it isn't, fades
  instead of clicking where sound stops or skips, and picks up again by itself
  when its player ends.
- **Less work in the background.** The PC no longer asks for its lock state,
  camera, media and network on a timer, folder sync looks at quiet folders
  every five minutes, and long conversations and agent chats update only
  what's new.

### Fixed

- **The hotspot is offered only when the PC really has no internet.** It came
  up when the cable was unplugged while Wi-Fi worked, or the other way round.
- **Folder sync never takes a file it couldn't read for a deleted one.** When
  both sides changed a file, every version keeps its own copy, and a new file
  shows up on the phone only once it is complete.
- **Closing G7 Link shows on the other device at once** as closed, rather than
  as a lost connection.

## 0.1.39 (2026-12-23)

### Changed

- **The phone finds the PC as soon as its screen lights up.** On a network where
  they hadn't met yet, a phone that was only glanced at could stay disconnected
  until it was unlocked. Both also look for each other the moment they join a
  network, rather than up to half a minute later.

## 0.1.38 (2026-12-20)

### Fixed

- **The phone and PC find each other on Wi-Fi again after a restart.** When the
  phone started before its Wi-Fi was connected, G7 Link never searched the
  network afterwards, and only Tailscale or Bluetooth could bring it back. The
  same happened after Wi-Fi was turned off and on. It also searches the Wi-Fi
  now while Tailscale is on, instead of Tailscale's own network.

## 0.1.37 (2026-12-18)

**Update both together** for this one.

### Fixed

- **Opening an app from the phone no longer takes the phone's music along.**
  Only what the opened app plays is heard on the PC. Everything else stays on
  the phone: music from another app, calls, alarms and notifications. The
  phone's sound switch on Home still brings all of it. Before Android 13, all
  the phone's sound still comes.

## 0.1.36 (2026-12-17)

**Update both together** for agents using your apps and the quieter
Bluetooth.

### Added

- **Claude and Codex can try out the app you're building, on your phone.**
  The agent opens it, looks at it, taps, types, scrolls and reads the app's
  own log, so it can check its own work. The first time a thread wants an
  app, it asks you. You watch it live beside the chat on the PC, where a
  click takes the app over, and Stop is there, on every other page of G7
  Link and in the phone's notification. The app runs on a screen of its
  own, so your phone stays free.
  - It works only with apps you can debug and Expo Go, and the phone checks
    that itself. The pictures the agent gets show nothing else on the phone.
  - It needs Elevated. "Let agents use apps you're building" turns it off
    for one PC or phone; it's on by default.

### Changed

- **With the cable in, the cable is used.** A PC on both the cable and the
  same network's Wi-Fi could be reached over the slower Wi-Fi. It switches
  back to Wi-Fi as soon as the cable is out.
- **Bluetooth stays quiet while the network works.** The touchpad on Auto
  made the PC look for the phone over Bluetooth every few seconds, which
  takes airtime from Wi-Fi. It now does that only when the network is slow
  or gone.
- **A request shows the whole command on the PC**, and for Codex the one
  that really runs instead of its summary. Allow also waits a moment when
  the next request has just taken its place, so a double click doesn't
  approve something you haven't read.
- **Lock, Ring and Wake on the home screen widget** say how it went, once
  the PC has answered.

### Fixed

- A file isn't saved twice when the PC's or phone's "received" got lost on
  the way.
- The phone you picked on the PC stays picked when it goes offline or
  another one reconnects.
- The touchpad and the Screen tab let go of the mouse button when they
  close in the middle of a drag.
- Opening the phone's folder while the phone is slow no longer holds up
  calls, notifications and the clipboard.
- Settings: two changes at once no longer lose one, a switch that couldn't
  be saved goes back and says why, and a file that can't be read is kept
  aside instead of replaced. The file manager's bookmarks are safe the same
  way.
- When a phone sends more than 20 links within 10 seconds, the PC asks
  before it opens the rest.
- While a PC doesn't allow Remote or Deck, the phone keeps asking only as
  long as that tab is open.
- Very large pictures from the phone take much less memory on the PC.
- Spanish has the 142 texts it was missing.
- Elevated, pairing, LocalSend and the agents check more carefully who
  they're talking to.

## 0.1.35 (2026-12-16)

**Update both together** for the new pairing pop-up and Try again.

### Added

- **A pop-up on the PC when the phone forgets it.** Android forgets a
  computer it let in over Wi-Fi after 7 days, which stopped app windows and
  the phone's clipboard. The PC now asks for the 6-digit code from
  Developer options › Wireless debugging by itself, finds the phone and
  starts Elevated again. Apps › Pair with a code opens it any time, and the
  USB cable does the same without a code.
- **Keep this phone connected**, under Elevated on the phone. Once Elevated
  runs, G7 Link turns Android's 7-day limit off, so the computers you allow
  to debug the phone stay allowed until you remove them. It's on by default,
  also if you already use Elevated: a notification says so once. Turning it
  off puts the limit back.
- **Pictures you copy on the phone reach the PC by themselves** while
  Elevated runs, as text does. Settings › Clipboard on the phone says
  whether that's on right now.
- **The phone maker's logo on the PC, and the PC's distribution on the
  phone**: 28 makers and 30 distributions, with their credits in Settings ›
  About.

### Changed

- **The phone's mirror opens at the right edge of the screen**, and its
  title bar has the phone's name at the left and the controls at the right.
- **When app windows can't open, the PC says why**: the phone forgot this
  PC, Wireless debugging is off, the phone is on another network, or this PC
  has no adb. Try again asks the phone at once.

### Fixed

- **Elevated comes back by itself after the phone was away from home** when
  a PC starts it. Android turns Wireless debugging off when you leave, and
  G7 Link only turned it on again for a phone paired with itself.
- **Android 17 hides the debugging settings from apps**, and G7 Link took
  them for off. Pause for banking apps didn't turn Developer options and
  debugging back on, and Wireless debugging could stay on in a Wi-Fi network
  you don't trust. G7 Link now finds out what they really are. If a pause
  already left them off, turn them on once yourself.
- **A correct pairing code was called wrong on Android 17.** The phone tried
  it on other apps' ports when Wireless debugging's code box had already
  closed. It now tries only that box, keeps looking for it, and says when it
  had closed. The setup steps send you to the PC, where the box stays open
  while you type.
- **The PC's adb no longer collects "offline" phones**: it only connects to
  a port that is Wireless debugging, and drops dead connections it finds.
- **Menu paths in the apps and the guide match the app**: Settings › Access
  › Power level, not the old Permissions page.

## 0.1.32 (2026-11-26)

### Fixed

- **"A newer draft from Pixel 8 Pro" no longer stays on the PC** after you
  send that message from the phone. An emptied draft is never offered, on
  the PC or the phone, and a newer draft always replaces an older offer.

### Changed

- **A finished thread's notification is one short line**: "Codex is done"
  and the first sentence of its answer (or its error). Your question and
  the whole answer are no longer repeated there; the thread has them.

## 0.1.31 (2026-11-26)

**Update both together** for the new permission modes.

### Added

- **Every permission mode each agent has.** Claude: Auto, Manual, Accept
  edits, Plan and Bypass permissions; Codex: Ask for approval, Approve for
  me and Full access, in each CLI's own words and order. The PC's menu works
  like Claude Code's, with a line on what each mode does and keys 1–5; the
  phone has the same list in a sheet. Auto is greyed out with a model that
  doesn't support it. Bypass permissions and Full access are drawn in amber.
- **The mode is always in the reply box**: its full name on the PC and a
  short word on the phone. It also appears in the new-thread form. A folder
  remembers the mode you last used there for each agent (never Plan), and a
  new thread there starts in it.
- **Codex's own reviewer.** With Approve for me, a step the reviewer passed
  says "Approved by Codex's reviewer". For Codex, Deny stops the turn, as it
  does in Codex, and the card says so.
- **Hide the PC's sidebar on the Agents page** (Ctrl+Shift+[, or the button
  beside the page's own sidebar). It stays hidden until you show it again.

### Changed

- **Allow works at once.** You no longer have to scroll to the end of a
  long command first; you can still scroll it.
- **The agent's reason comes first**, above the command or edit it wants to
  run.
- **Implement runs in one tap** in the mode the folder remembers, on the PC
  and the phone. The arrow beside it offers the other modes.
- **Send is the Return icon and Stop is an icon**, as in Claude's apps.
- **Bigger text on the PC**: 14 px body text, and 15 px in an agent's
  replies. The phone's body text is 16 sp. Labels are one size up on both.
- **The phone's search button** at the bottom right is a circle.
- "Always allow" is hidden in Auto and Full access too, as it already was
  in Accept edits.

## 0.1.30 (2026-11-25)

**Update both together** to browse and add the PC's folders from the phone.

### Added

- **Start a thread in any folder on the PC.** New thread opens on "Where
  should it work?": your recent folders first, each with its branch, its
  last thread and what that ran with, then every folder in your home and
  on your mounted disks. Picking one adds it as an agent folder. From the
  phone, the PC asks you the first time ("Let Pixel start agents in
  barber?", with "Don't ask again for this phone"), and Settings has "Add
  agent folders without asking" for each phone. The phone sees folder
  names only, never a path or a hidden folder.
- **Run with.** One tap picks the agent, model and thinking a folder's
  newest thread used, or what you used in your other folders. "Other…"
  still offers every agent, model and level, and a typed model.
- **The Claude and OpenAI logos** on every agent choice on the PC too, and
  on each pick on both.

### Changed

- **Exact model names.** "Opus 5" instead of "Opus" or "Default" wherever
  a model is chosen or shown, as Claude's and Codex's own lists say. When
  an older Claude doesn't say which model an alias stands for, it reads
  "Opus" or "Claude's default", with no version guessed.
- **"Thinking"** is what Claude's effort level is called now, everywhere
  (Codex keeps "Reasoning"); "Auto" leaves it to Claude.
- **The folder you used last comes first**, and a folder opens on what its
  newest thread ran with, the same on the PC and the phone. The first
  folder you ever added is no longer the default.
- **The phone's New thread is a full screen** instead of a sheet, and a
  plain new thread can take pictures too.
- **Opening or closing a fold in the PC's Agents chat glides**, as on the
  phone: only when you click it; rows that stream in while an agent works
  don't move, and nothing moves with reduced motion.

## 0.1.29 (2026-11-24)

**Update both together** for Move to G7.

### Added

- **Move to G7.** A Claude or Codex session still open in a terminal on the
  PC has "Move to G7" on the phone: one tap ends the agent in that terminal
  and continues the session as a G7 thread, so from then on the phone talks
  to it directly, with no window, tab or focus involved. It works while the
  PC is locked. The terminal and its tab stay open; anything half-typed in
  the agent's box is lost, so the phone asks first.
- **The focus comes back.** After G7 types a reply into a terminal, it hands
  the focus back to the window you were in, when nobody touched the PC
  meanwhile.

### Changed

- **"Copied from" on the phone says what was copied.** "Email address
  copied from guchu", with the address and a "Write email" button (also for
  links, phone numbers, street addresses and tracking numbers). The lock
  screen shows only "Copied from guchu".
- **Opening or closing a fold in the Agents chat glides** instead of
  jumping, when you tap it; rows that stream in while an agent works don't
  move.

- **Projects on the PC's Agents list remember how you left them.** A
  project you opened or closed stays that way after a restart, as on the
  phone. An open project shows its branch, how many files changed, its pull
  request and a script running in it.

### Fixed

- A Claude session you stopped, or one the Claude app moved on from, no
  longer shows "Working" forever: Claude's "[Request interrupted by user]"
  ends the turn, and a guessed "Working" that nothing runs any more turns
  idle after 10 minutes.
- While the PC is locked, a session's reply box stays on the phone and says
  the PC is locked, instead of disappearing.

## 0.1.28 (2026-11-24)

### Added

- **Agent logos.** In the phone's Agents list and drawer, each thread and
  session shows the Claude or OpenAI mark before the agent's name, so you
  can tell Claude and Codex apart at a glance.

### Changed

- **Home's labels stay on one line.** The Bluetooth switch in the phone's
  sound card is now "PC as speaker", beside "Phone as speaker". A tile keeps
  its name while something is under way: Record shows the recording's time,
  Ring lights up while the PC rings, and "Approve on your PC" appears under
  the tiles. Where a language or a larger text size needs more room, tiles go
  three or two to a row and the sound switches and Activity tiles stack,
  instead of a name breaking onto a second line.
- **The PC's Agents list follows the phone's.** What needs you comes first,
  then a card per project holding its threads and the sessions started in
  it, the busiest first. A project shows what needs you or runs and three
  more, then "n more", and opens or closes with a click. Archived and
  Snoozed sit under the projects. After you send, the transcript goes to its
  end, and "Jump to latest" reads "New below" when rows came in while you
  read further up.

## 0.1.27 (2026-11-24)

**Update both together** for replies on the PC to wait and switch tabs.

### Changed

- The phone's Home is a grid of tiles instead of a long list: what you
  send to the PC, control on it and use this phone for each fit in a row
  or two, with the PC's volume, output and speaker switches in one card.
- **Agents on the phone** are listed by project, with the sessions started
  on the PC beside their threads by time, instead of a separate section
  that old threads pushed down.
- **Replying to a session on the PC switches to its tab.** In Ptyxis and
  GNOME Terminal, G7 now brings the session's tab forward itself instead
  of asking you to.
- **A reply waits while you use the PC.** If the PC's keyboard or trackpad
  was just used, the phone shows "Waiting until it's free…" and sends by
  itself once nobody has touched the PC for 5 seconds, for up to a minute,
  with Cancel.

### Added

- After you send in an Agents conversation it scrolls to your message, and
  when you've scrolled up a button takes you back to the latest.

### Fixed

- The touchpad's connection sheet says Auto "uses the fastest connection"
  instead of "the faster of the two", now that it lists more than two.
- Typing in an Agents reply box keeps it above the keyboard.
- **Replies to a new session are no longer refused** as "in a background
  tab" when the session had said too little to be recognised. G7 now
  proves the terminal by briefly setting its tab's title to a one-time
  code. When it can't prove it, the phone says so, and nothing is typed.
- A reply could be typed into a shell whose scrollback still showed an
  ended session's text; the title proof closes that.

## 0.1.26 (2026-11-22)

### Fixed

- A pull request's page leaves out the comments GitHub hides (marked
  off-topic, spam or outdated), as GitHub does.

## 0.1.25 (2026-11-22)

Run your own commands from a thread, read a pull request with its
changes and comments, and see when the phone reaches the PC over
Tailscale.

**Update both together.** The phone and the PC exchange new messages for
scripts and pull requests; a side that lags only lacks the new parts. The
launcher needs no update.

### Added

- **Project scripts.** In G7 Link › Agents › Setup, each folder's card has
  Scripts: give a command a name (`dev` / `npm run dev`). A thread's
  header then has a Run button, and the output streams in a side panel
  (Ctrl+Shift+R); Stop ends it. A script runs as you would run it in a
  terminal: your shell, in the folder (or the thread's worktree), as you.
  G7 never reads a command from the folder itself, and nothing starts or
  restarts a run by itself.
- **Scripts on the phone.** A thread's menu has Scripts once its folder
  has any, with every run and its last lines. Starting or stopping one
  from the phone needs "Phones can run these" turned on for that folder on
  the PC (off by default); the phone asks each time, showing the command,
  and the PC tells you which phone ran what.
- **Dev servers join up.** A server a script starts gets the usual "A
  server is listening on port …" line, with Open in browser and Open on
  the phone.
- **Pull requests, in full.** The PR card and each row of the Pull
  Requests list open a page with the description, changed files and their
  diff, checks and comments, on the PC and on the phone. G7 posts nothing
  to GitHub. Comments made on lines of code aren't listed; the page links
  to GitHub for those.
- **Ask Claude to review it.** From a pull request's page, one button sends
  a fixed message in the thread asking the agent to review it. It names
  the pull request by number and link only, and uses a little of your
  plan. The thread's mode still applies.
- **More keys on the Agents page.** Ctrl+. stops, Ctrl+Shift+X denies,
  Alt+Up / Alt+Down move between threads, Ctrl+M and Ctrl+Shift+M open
  model and mode, Ctrl+Shift+D shows the changes. All of them are listed
  in the new guide page, Agents.

### Changed

- **Tailscale, named.** Over Tailscale, the touchpad's connection note,
  the PC's status bar and the home-screen widget say "Tailscale" instead
  of "Wi-Fi", and they switch as soon as the connection moves. The
  touchpad's connection sheet has a Tailscale row saying whether the PC
  is reachable from away, which opens its Address. Which connection is
  used doesn't change.
- "Sync on Wi-Fi only" also holds back syncing over Tailscale, and screen
  sharing over Tailscale starts at the quality used away from home.

## 0.1.24 (2026-11-21)

Reach your PC away from home over Tailscale, and know before you leave
whether you will.

**Update both together.** The PC now tells the phone its Tailscale
address, and moves to UDP port 7718 on its first start after the update.

### Added

- **A PC's address.** Settings › PCs › your PC › Address on the phone:
  type the PC's Tailscale name (`laptop`, or `laptop.tail1234.ts.net` if
  the short name isn't found) or its 100.x address. The phone reaches the
  PC there away from home, across restarts. At home it's still found by
  itself.
- **The PC tells the phone how to reach it.** While they're connected, the
  PC sends its Tailscale address and the phone keeps it, so connecting
  once at home with Tailscale on is enough.
- **Will it reach from away?** Under Address, one line: "Away from home:
  through Tailscale", "over mobile data", "turn on Tailscale on this
  phone", or "Only on your home network". It's what the phone knows, not
  a live test.
- **Tailscale in the PC's doctor.** A line says whether your phone reaches
  this PC through Tailscale. With ufw, Allow adds the firewall rule for
  G7 Link's port on Tailscale's interface (it asks for your password). The
  installer adds that rule too when Tailscale is installed.

### Changed

- **The PC listens on UDP 7718**, the port the installer opens, instead of
  a port it picked on its first start. If 7718 is busy it uses the last
  one. At home the phone finds the new port by itself.
- Leaving Wi-Fi with Tailscale on reconnects at once instead of after up to
  two minutes.
- The Agents page's thread list shows whenever G7 Link starts. Hiding it
  lasts until you quit; the details panel is still remembered.

### Fixed

- The doctor said the firewall let your phone in when the rule was for a
  different port.
- The doctor no longer calls Tailscale "a VPN" or warns about it.

## 0.1.23 (2026-11-21)

Use the phone as a second screen for the thread open on the PC, and open
a server an agent started straight on the phone.

**Update both together.** The phone and the PC exchange new messages for
both; each needs the other on 0.1.23.

### Added

- **The phone beside the PC.** When the PC shows a thread that's also open
  on the phone, the phone offers "Show beside": it then keeps that thread's
  changes, plan or requests in view while you work on the PC. Switch what
  it shows from the PC's thread menu ("Pixel shows Plan"), or on the
  phone.
- **Dev servers.** When an agent starts a server, the thread says "A server
  is listening on port 5173". "Open on phone" opens it in the phone's
  browser over your network, and the PC has "Open in browser" and
  "Open on Pixel". A server that only answers on the PC itself says so,
  with how to start it for the network. G7 only looks at which ports the
  agent's processes listen on; it never connects to them.
- **Phone screenshots, ready to paste.** A screenshot taken on the phone
  goes straight onto the PC's clipboard, as one taken on the PC reaches
  the phone. The "New screenshot" notification still offers Save. Turn it
  off with "Copy phone screenshots" in the PC's Settings, next to "Sync
  clipboard to phone". Only the PC needs 0.1.23 for this.

### Fixed

- The working ring on the phone spins; it stood still.
- Clicking a button on a mirrored notification (Mark as read, Archive,
  Answer, Decline) no longer leaves a busy pointer for up to 15 seconds on
  GNOME.
- Copying a photo from the phone takes about a third of the time, and
  pasting it into another app no longer freezes G7 Link's window. A copied
  photo is offered to other apps as PNG.

## 0.1.22 (2026-11-21)

Talk to your agents and hear back, hand a thread between the PC and the
phone, and take a photo for an agent with the phone's camera.

**Update both together.** The phone and the PC exchange new messages for
hand-off; each needs the other on 0.1.22.

### Added

- **Voice replies.** Hold the mic in the reply box to speak a reply or a
  new task. Your words land in the box, selected and unsent. The phone's
  own on-device recogniser is used, never an online one; the mic shows only
  when one is installed.
- **Read it to me.** When a thread finishes, one sentence of the answer is
  spoken: through headphones only unless you allow the speaker, never
  while Do Not Disturb is on, and off until you turn it on per PC.
- **Agents in Quick Settings and on the home screen.** The tile shows how
  many threads need you and opens the oldest one. The widget lists your
  running threads by title and state, on the home screen only: never a
  request's command, never on the lock screen.
- **Hand a thread over.** "Continue on Pixel" on the PC or the launcher,
  "Continue on <PC>" on the phone: the thread opens on the other device at
  the same place, with the draft you were typing. Lock the PC with a
  thread open and the phone offers it.
- **A photo for an agent.** "Take a photo with Pixel" in the PC's reply
  box, or "Take a Photo with Phone" in the launcher, uses the phone's
  camera and attaches the picture. It's never put on the clipboard, and
  no copy is kept in Downloads or the timeline.
- **Do Not Disturb.** A finished turn doesn't sound while the PC or the
  phone is in Do Not Disturb. "Needs you" can break through only if you
  turn that on.

## 0.1.21 (2026-11-21)

Reply from the phone to a Claude or Codex session running in a terminal on
the PC: G7 pastes your reply into that window and sends it, after checking
it's the right window and that nothing else is in the way.

**Update both together**, and update the G7 Linux GNOME extension to 1.5.0:
replies need its quiet primary-selection paste, which leaves your clipboard
alone.

### Added

- **Reply on the PC.** A followed session's screen on the phone has a reply
  box when the PC can reach it: Claude in Ptyxis or GNOME Terminal, and
  Codex when its window was started with `codex resume <id>`. G7 brings the
  window forward, pastes the reply and presses Enter, and only after
  proving the window shows that session. Before Enter it checks again that
  the focus didn't move, the PC isn't locked and the session is still the
  one in front. It's off until you allow it per phone on the PC, and the
  first reply to a window asks you to confirm where it goes. The text is
  never logged or stored.
- **What it won't do, and says so:** sessions in the Claude app ("Reply in
  the Claude app"), Codex sessions not started with `codex resume`, inside
  tmux, SSH or an editor, a locked PC, someone typing at the PC, and
  replies that start with `!` or `/`.

## 0.1.20 (2026-11-21)

Source control comes to the agents: see what a thread changed, commit,
push and open a pull request from the PC, the launcher or the phone,
through your own git and gh. Answer an agent from its notification, and
the phone stays quiet while you read on the PC.

**Update both together.** The phone and the PC exchange new messages for
source control and presence; each needs the other on 0.1.20.

### Added

- **Source control.** A thread's header shows its branch, what changed,
  commits to push and its pull request's checks. Review the changed
  files, tick what to commit, write the message, or "Ask Claude to write
  it" (a visible turn), then commit and push. Hooks, signing and
  credentials are your own git's. Switch or create branches, start a
  thread in its own worktree, and see the Pull Requests list. A pull
  request can be opened, marked ready and merged from the PC, pinned to
  the commit you saw; never auto-merged.
- **From the phone:** review and commit. The phone may commit only files
  whose whole diff it read; untracked folders and very large files stay on
  the PC. **Push and open pull requests** need "Push and open pull
  requests", a per-phone switch on the PC that is off by default. Merging,
  removing a worktree and switching a branch with changes stay on the PC.
- **Quote a diff line** into the reply box, on the PC and the phone.
- **Answer from the notification.** Requests offer Deny, Say why and
  Allow; short questions offer their answers as buttons. Only Deny works
  while the phone is locked. "1 of 3" counts a run of requests, and a
  short guard stops a tap landing on the next one as it slides in.
- **Presence.** While you read a thread on the PC, the phone holds its
  notifications and shows them when you step away or lock the PC. A thread
  you read on the phone counts as read on the PC, and the PC shows
  "· open on Pixel".
- **Limit alarm.** When a usage limit resets, the PC and the phone tell
  you and open the paused thread. Nothing is sent for you.
- **Share to an agent** from any Android app: text and pictures land in a
  thread's reply box, unsent.
- **The launcher:** "Ask about this" attaches your selected text (a copied
  picture, copied files and the browser tab are one key away); "Ask an
  Agent About a Screenshot"; agent threads in the main search; "Answer
  Agent Request", a command you can give a key; and source control.

### Fixed

- **A session stopped by its usage limit said "Working".** It now reads
  "Limit reached · resets 18:00".
- **"Earlier" kept the view on the Earlier button.** The message you were
  reading now stays where it was, with the older ones above it.
- **The plan name** is the CLI's own: "Ultra", not "Max".

## 0.1.19 (2026-11-21)

Agent threads keep their whole history: search them, rewind to any turn
with your files put back, fork from any point, and bring in sessions you
started outside G7. Code and commands are in colour. Messages shows each
conversation once, and the PC's screen on the phone is sharp.

**Update both together.** The phone and the PC exchange new messages for
history, undo and the screen; each needs the other on 0.1.19.

### Added

- **Agent history.** Threads are kept in one database on the PC. The list
  has Needs you, Working, Pinned and Recent, with Archived and Snoozed
  shelves. Pin, mark unread, snooze (until a time, or until the limit
  resets), unsnooze, archive and rename, from the PC, the launcher or the
  phone.
- **Search** across every thread's messages, from 3 letters, opening the
  thread at the match.
- **Rewind and undo.** Before each turn you start, G7 saves a restore point
  of the folder's files in its own store (never your repository's history).
  Rewind puts the files back and cuts the conversation to that turn, after
  showing what will change. Undo lasts 24 hours or until the next turn.
  "Edit from here" puts your message back in the box. From the phone,
  rewind changes the conversation only.
- **Fork** a thread from any turn, with Claude or Codex.
- **What changed.** Every recorded turn has a Changes view: per file, for
  that turn or the whole thread.
- **Bring in sessions** started in a terminal or another app. G7 finds
  them once an hour while a G7 app is connected; you pick what to bring
  in (up to 50 at once) after a read-only preview. Compressed Codex
  history is read too.
- **The phone works offline.** Threads you've opened stay readable, and
  messages you write while the PC is away wait and go out once, in order.
- **Drafts follow you** between the PC, the launcher and the phone.
- **Colour.** Code is highlighted in both themes, and an untagged block's
  language is guessed. Commands are coloured like a shell, paths show the
  folder dimmed and the file bright, and output marks errors, warnings and
  `file:line`. Each status has its own colour and shape: needs you is a
  solid amber chip, done is green everywhere. Every colour is checked for
  contrast in both themes.
- **Pinch zoom on the PC's screen**, with Fit, 100% and 200% and a map
  while zoomed.

### Changed

- **Messages shows each conversation once.** A chat is recognised by the
  phone's own conversation ID, not its title, so a group no longer appears
  once per "(N messages)". Two sections: On your phone now, and
  Conversations (texts and chats you kept). A chat you clear on the phone
  stays open on the PC until you close it, and goes after 24 hours unless
  you keep it; kept chats stay 30 days. Removing a chat on the PC clears it
  on the phone. Existing duplicates are merged on update without losing a
  message.
- **The PC's screen on the phone is sharp.** It's sent at the screen's own
  size, no longer scaled to a multiple of 16, at a rate that holds up on a
  quiet link. A lost frame is noticed and recovered at once, the phone
  shows each picture the moment it's decoded, and Wi-Fi stays in
  low-latency mode while you watch.
- **Touch on the PC's screen works like the touchpad**: tap, double tap,
  hold for right-click, tap-and-drag, two-finger scroll with glide; a
  second finger never clicks. "Task View" is now Overview.
- **Clear states** for sharing turned off, can't reach the PC, and stopped,
  instead of an endless "Connecting".
- **A still screen costs nothing.** The PC encodes a picture only when the
  screen changed, so an idle desktop sends nothing and the laptop stays
  cooler.
- **Agent headers are shorter.** A followed session's header is two rows,
  and "Keep in status bar" is a toggle in it.

### Fixed

- **The PC's hardware encoder is tried in the mode the driver has.** On
  Intel laptops where the driver offers only fixed-quality encoding, G7
  asked for a bitrate, was refused, and always fell back to software. It
  now uses the fixed-quality mode there, picking the quality from the
  target rate.
- **The Linux installer no longer hangs** when GitHub's API is slow: it
  retries, times out, and falls back to the release page.

## 0.1.18 (2026-11-20)

The phone and the PC stay connected, and talk to each other on G7 Link's own
protocol: a slow answer no longer holds up a key press, a call or anything
else.

**Update both together.** This version speaks a new protocol and can't
connect to 0.1.17 or earlier. The one that's behind says "Update G7 Link on
…" instead of staying offline. Pairing, your settings and what's stored
carry over; nothing needs pairing again.

### Changed

- **G7 Link protocol v1.** Every request now travels on its own line instead
  of waiting behind the others. Each feature (typing, the touchpad, calls,
  media, the clipboard) keeps its own order, lists and other slow answers go
  on their own, and a request you no longer need is cancelled on the other
  device. Long lists arrive in parts, so nothing is cut short to fit.
- **Sound from the PC is numbered and timed.** The phone drops late pieces
  and keeps a small cushion sized to the network, so it stutters less on a
  busy Wi-Fi network.
- **The PC does more at once.** Its core runs on four threads instead of two.

### Fixed

- **Far fewer disconnects.** Most drops were G7 Link closing a healthy
  connection itself:
  - a network change on the laptop (a cable, a VPN, a container's network)
    closed the link after one missed 2-second check; now it only makes the
    next check come sooner;
  - one look at the path that seemed "not local" closed it, which happened
    on the phone's own hotspot; now it takes 10 seconds without a local
    path, and the phone's hotspot counts as local;
  - two missed checks (about 11 seconds), not one, now mean the other device
    is gone, and the answer to a check never waits behind other traffic;
  - reconnecting backs off only after a failed attempt, and a working
    connection is never replaced when both devices dial at once.
- **A busy device says so.** "The device is busy. Try again in a moment."
  where it used to say Messages were off, or show nothing.
- **Sending many files at once** retries the ones over the limit instead of
  saying there isn't enough space.

## 0.1.17 (2026-11-20)

You steer the agents now: pick the model, plan before anything changes, send
a message while one works, answer its questions, and show it a picture, from
the PC, the launcher or the phone.

### Added

- **Pick the model and how hard it thinks.** The model and effort lists are
  the ones Claude and Codex themselves report on your PC, short names first
  and the rest under "More models"; G7 ships no list of its own and fetches
  none. Until an agent has said, the choice is "Default", or type a model
  name with "Other…". A choice applies to the thread's next message, never
  to a turn that's running, and is kept per agent and folder. When another
  model answered, the thread says so ("Answered by …").
- **Plan first.** In Plan mode the agent changes nothing: it reads, then
  writes a plan you see as a card. Implement it (on the PC and in the
  launcher you choose how much it asks first; from the phone it asks before
  edits and commands) or say what to change and get a new plan; the old
  one is marked "Replaced by a newer plan". Codex needs a version that offers
  it; otherwise Plan is hidden for Codex with a line saying so. There are
  still only three modes: asks before edits and commands, asks before
  commands (PC and launcher), and Plan.
- **Send while it works.** A message sent while a turn runs either steers it
  or waits its turn, as your setting says ("While it works, a new message:
  steers it / waits its turn"); Alt+Enter does the other one, and on the
  phone a long press. Codex reads a steer at once; Claude at its next step,
  after the tool it's running, never mid-sentence. Up to five messages wait
  above the box, each with Send now, edit and remove. When a turn fails or
  you stop it, they wait for you ("Waiting: the last turn didn't finish.");
  after a usage limit nothing is sent by itself.
- **The agent can ask you.** When Claude or Codex asks a question, it waits
  in the dock like a request: pick an option, several where it allows, or
  "Something else" in your own words, then Send answers; or dismiss it, and
  the agent hears you didn't answer. Answer it on the PC, in the launcher or
  on the phone; the first answer wins. A question Codex marks secret is
  answered on the PC only, and the answer is never kept, logged or sent to a
  phone.
- **Show it a picture.** Add up to four PNG, JPEG, WebP or GIF images to a
  message: pick, paste or drop them on the PC, take one from the gallery or
  the camera on the phone, or attach the clipboard's image in the launcher.
  G7 decodes each one itself and sends the agent a fresh copy, which drops a
  photo's location and camera details. Other files you name with `@`.
- **`@` for files, `/` for commands.** Type `@` for files of the thread's
  folder, best match first, honouring `.gitignore`; G7 inserts the path and
  the agent opens the file itself, under its own rules. Type `/` at the start
  for the agent's own commands and skills, and G7's `/model`, `/effort` and
  `/plan`. Commands that need a terminal or change your account or settings
  aren't offered.
- **Your MCP servers work in G7 threads.** The MCP servers you set up for
  Claude and Codex load in G7's threads too. For Claude there's a switch per
  folder ("Use my MCP servers here"), on by default; Codex loads its servers
  as it always does, since it has no way to leave them out. Each of their tools still asks
  first, and "Always allow" isn't offered for them. G7 never opens the files
  they're set up in: the PC names a folder's servers once a thread has run
  there, the phone only counts them. A server that asks for a sign-in or a
  value mid-turn is turned down with a note; do that in a terminal.
- **Context and limits.** A thread's details show how full its context is
  ("Context 12% of 1M") after each turn, and Agents setup shows each agent's
  usage windows with when they reset, as the agents report them. A thread
  shows one amber line when a limit is nearly used. G7 never asks a vendor
  for these and never shows a cost.
- **Drafts are kept.** What you've typed but not sent in a thread on the PC
  stays there when you leave the page or restart G7 Link, and Up in an empty
  box goes back through what you sent from this PC.
- **The PC stays awake while an agent works.** On by default ("Keep this PC
  awake while an agent works"); it lets the PC sleep again a minute after
  the last turn ends, and never while a thread only waits for you. Closing
  the lid does what your system says, as before.
- **Kotlin, TypeScript and TSX code is coloured** in answers and edits.

### Changed

- **Claude is asked one more question when it starts.** To list its models
  and commands, G7 asks Claude's own CLI on the channel Stop already uses,
  before anything is sent, at no usage cost. Its answer also holds your
  account's email and organisation: G7 drops that part unread. A change of
  model, effort or mode restarts the idle CLI with its documented flags.
- **Codex's experimental switch, for Plan only.** Plan mode in Codex needs
  OpenAI's documented "experimental API" opt-in; G7 turns it on and uses it
  for that one field.
- **Adding a folder says the MCP servers come too,** and that you can turn
  that off for Claude in that folder.
- **Older phones and PCs keep working.** A phone with 0.1.16 or earlier still
  follows threads from an updated PC: a thread in Plan mode shows as asking
  before edits and commands, a plan as an answer and a question as a step to
  answer on the PC. An updated phone works with a PC that isn't updated yet,
  and offers what that PC can do; models, Plan, the queue, questions,
  pictures, `@` and `/` wait for the PC's update.

### Fixed

- **Browsing the PC's agent sessions from the phone no longer holds up the
  link.** Listing, reading and continuing a session used to wait in line with
  everything else the phone sent, so a slow read could delay a key press, a
  call action or the connection check by up to 15 seconds. They now run on
  their own.

## 0.1.16 (2026-11-20)

Agent threads read like a conversation: what each turn did folds away behind
its answer, answers show as formatted text, and you can deny a request and
tell the agent what to do instead.

### Added

- **Each turn folds behind its answer.** Once a turn ends with an answer, you
  see your message, "Worked for 2m 14s", the answer, and the files it changed
  with lines added and removed; open a file to see that turn's edits to it.
  Open the fold to see every step it took. A turn that was stopped or failed
  stays open, so you can see where it got to. On the PC's Agents page, on the
  phone and in the launcher.
- **Steps say what they did.** "Ran cargo test", "Edited src/lib.rs" with
  the lines it added and removed, "Read README.md"; a command that took a
  while says how long. A run of steps shows as one line, "Ran 3 commands and
  changed 2 files", that opens to the steps, and is marked when one of them
  failed. Open a step to see its command, its output, or its edit as a diff
  with the changed words marked.
- **The agent's task list stays in one line.** "Tasks 3/5" and the current
  task sit just above where you type and open to the whole list, instead of
  scrolling away with the thread. On a wide PC window it's in the details
  panel.
- **Answers are formatted.** Headings, lists, checklists, tables, quotes and
  code blocks with colours, a wrap switch and Copy. A link whose text isn't
  its address shows where it goes before it opens. Nothing an agent writes
  can load anything: images and HTML show as text, and math and diagrams show
  as code.
- **Thinking shows as it happens.** While the agent thinks, the last line of
  the thread says "Thinking". Neither Claude nor Codex sends the text of its
  thinking today, so that's all it says for now; when one does, its thoughts
  show there and in the turn.
- **Deny and say why.** When an agent asks to run a command or change a file,
  type what it should do instead and send it: the request is denied and your
  words go to the agent. Claude carries on in the same turn; Codex stops and
  reads your words next. While there's text in the box, Ctrl+Enter doesn't
  allow; click Allow if that's what you want. It needs the PC to be updated
  too; until then the phone offers plain Deny only.
- **A request waits while you type.** One that arrives while you're typing a
  reply shows "Arrived while you were typing" and doesn't take the buttons
  until you pause, so a keystroke never answers it.
- **A drawer for agents on the phone.** Swipe in from the left edge, or tap
  the sidebar button, to switch threads, open a session started on the PC,
  start a new thread or change PC, without going back to the list.
- **The PC's Agents page folds its side panels away.** Hide the thread list
  with Ctrl+[ and the details panel with Ctrl+], or with their buttons; the
  page remembers which you hid.

### Changed

- **A request shows where it belongs.** The step it's about says "Wants to
  run cargo test" and "Waiting for you"; once it's answered on another
  device, "Allowed on Pixel" or "Denied on Pixel", and "Allowed by your rule
  for this thread" when an Always allow rule answered it. Requests come one
  at a time, the oldest first, "1 of 3", and Stop stays in reach while one
  waits.
- **Home keeps Agents to one line.** The phone's Home shows a single Agents
  row saying what needs you or what's running; the start box and the threads
  are on the Agents screen it opens.
- **Thin scroll bars on the Agents page.** They show while you scroll or point
  at a list, and only where something scrolls, instead of the default bars.
- **Older phones and PCs keep working.** A phone with 0.1.15 or earlier still
  follows threads from an updated PC; thinking shows there as a step. An
  updated phone works with a PC that isn't updated yet; "deny and say why"
  waits for the PC's update.
- **If you go back to an older G7 Link on the PC,** threads with thinking in
  them may not open there.

## 0.1.15 (2026-11-20)

Fixes from the first day with Agents and the player.

### Fixed

- **The full player stays open when the track changes.** Next and previous
  closed it and dropped you on Home, because the PC's player can vanish from
  its list for a moment while it changes tracks.
- **Updating G7 Link now updates the agent host too.** The host from before
  an update kept running, so sessions from your terminal, Continue here and
  export didn't work until it stopped. G7 Link now replaces an older host by
  itself when nothing is running in it, and otherwise offers Restart agents.
- **No "needs you" pop-up for the thread you're looking at** on the PC.
- **Agent requests come one at a time,** the oldest first, with how many more
  are waiting, on the PC, the phone and in the launcher.
- **Commands keep their spaces.** The code font drew `--` over the space
  before it, so `tsc --noEmit` read `tsc--noEmit`; code is now shown without
  ligatures.

## 0.1.14 (2026-11-19)

Agents get a page of their own on the PC, the phone follows the sessions
you start in a terminal or the Claude app, and music on the PC gets a real
player on the phone.

### Added

- **An Agents page in G7 Link on the PC.** Agents is now in the sidebar,
  second after Home, with a badge for what needs you. Start a thread, read it,
  reply, stop it and answer what it asks, all on one page, with your folders
  and each phone's switches in its setup area. It works with no phone paired.
  G7 Link connects to an agent host that is already running when it starts,
  so the badge is right from the first moment; it starts one only when you
  open the page, start a thread, or a phone asks.
- **Follow the sessions you start yourself.** Claude and Codex sessions you
  started on the PC in a terminal or in the Claude app show under "On this
  PC", and on the phone under "Started on" and the PC's name: what they're
  doing now, and the whole conversation as it goes, a finished message or
  step at a time. G7 Link reads them from the agents' own session files,
  read-only, and lists those that changed in the last 7 days (the newest 50).
  "Needs you" shows only when Claude itself says it waits for you; when it
  only looks that way (always the case for Codex) it says "May need you",
  which never counts in a badge. You can't type into these sessions or answer
  them from G7 Link: answer them where they run. A switch on the PC, "Follow
  sessions started outside G7", turns this off altogether.
- **Continue a session as a thread.** Once nothing has a session open, Continue
  here makes it an ordinary thread with its last 200 messages and steps,
  waiting for what you send next. Its folder has to be one of your agent
  folders: the PC offers to add it; a phone says to add it on the PC. Started
  from a phone, it always asks before it changes a file or runs a command that
  could change something.
- **A phone sees your sessions only if you say so.** It's a second switch per
  phone, off until you turn it on, and only while that phone can use agents.
  The PC asks once, the first time the phone looks. The phone sees each
  folder's name, never its path.
- **What a thread is doing now.** Threads show their current step ("Now: Run
  command") and how long they've been at it, and the agent's own plan as a
  checklist when it made one. On the phone a thread you started or opened
  shows as a Live Update while it works; a session you follow can too, if you
  ask for it with "Keep in status bar".
- **Agents on the phone's Home.** A card for each PC with agents: what needs
  you (with Review), what's working and its step, or a line to ask an agent
  something.
- **Keep a thread as Markdown.** On the PC, Copy as Markdown and Export… in
  the Agents page's actions copy or save a thread or a followed session, with
  its messages, commands, edits and approvals; the phone's Share sends it to
  any app. The folder shows by its name, never its path, and a long thread
  stops at 2 MiB.
- **A music player on the phone for what plays on the PC.** A mini player sits
  above the tabs while something plays; swipe it up for the full player with
  large artwork, colours taken from the cover, a seek bar that follows the
  PC's real position (at the player's speed, too), shuffle and repeat where
  the player has them, and the PC's volume. Large artwork is fetched only when
  the full player shows it and kept in memory only.
- **Artwork from Spotify and other streaming players** now shows: the PC loads
  the cover the player names by an `https://` address, limited to 4 MiB and
  5 seconds. Before, only covers stored on the PC showed.

### Changed

- **Settings › Agents is one row** that opens the Agents page. Each phone's
  switches are still in that phone's own settings too.
- **A thread isn't resumed while it's open elsewhere.** If you opened a thread
  in a terminal with Open in Terminal and it's still running there, replying
  in G7 Link says so instead of starting a second copy.
- **Music on the phone uses the PC's own volume,** not the player app's.

### Fixed

- **The notification icon is the G7 mark,** centred in the status bar and the
  Live Update chip, instead of the old two-loop mark that read as ∞.
- **Bluetooth to the touchpad says what really happened.** "Out of range" now
  means the phone never saw the PC; any other failure says Couldn't connect,
  and when the PC isn't offering Bluetooth for a few minutes the phone says
  so instead of retrying every 20 seconds. Retries in the background back off,
  and Try again starts over. The PC tells the phone whether it really opened a
  connection window, and a renewal joins the open window instead of using up
  another. Ending G7 Link's Bluetooth link no longer disconnects the phone's
  other Bluetooth connections, such as audio. Both sides now log each step of
  the link, so a failure can be traced.
- **A cover cut short while downloading isn't shown** half grey; the player
  keeps the small picture.

## 0.1.13 (2026-11-19)

Agents: start, follow and answer the Claude and Codex on your PC from your
phone, with the PC's consent and supervision on every thread the phone starts.

### Added

- **Agents: follow and answer coding agents on your PC from your phone.**
  G7 Link now comes with the agent host, which runs the Claude Code and
  Codex you installed on the PC, signed in with your own accounts, in folders
  you list in Settings › Agents. From the phone you can see every thread,
  read what the agent writes as it writes it, start a thread, reply when it
  stops, stop it, and allow or deny what it asks to run or change. A thread
  started from the phone always asks before it changes a file or runs a
  command that could change something, and the PC shows a notification with
  Stop. Each phone needs your OK on the PC first: it asks once, and the
  switch is under that phone in Settings. Your phone sees folder names only,
  never their paths. G7 is not affiliated with Anthropic or OpenAI.

### Fixed

- **An empty chat prompt doesn't show as an empty line** in the typing box
  (Claude, Slack, Gmail): the line break such a prompt keeps for its
  placeholder isn't counted as text.

## 0.1.12 (2026-11-13)

A touchpad you can feel, motion in both apps, a look before the clipboard
goes, and a long pass over security and memory, especially on shared Wi-Fi.

### Added

- **The touchpad vibrates** as you click, drag and scroll, following the
  phone's touch-vibration setting. Settings has a switch to turn it off.
- **Raised keys on the Touchpad tab,** with a help button that shows the
  gestures and fades away, instead of a line of tips.
- **See the clipboard before sending it.** Home's Clipboard shows what is on
  the phone's clipboard first. The tile, notification and widget still send
  at once.
- **Codes from texts are copied for you.** When a text brings a one-time
  code, it is on the PC's clipboard at once and a notification says Ctrl+V
  pastes it, in a browser or anywhere else. The clipboard is wiped after 2
  minutes. This comes on with the update, even where it was off before;
  Settings › General can turn it off again.
- **The phone's typing box follows the laptop.** It shows the text of the
  field you're typing into on the PC, where the app shares it (GTK, Qt,
  Firefox, LibreOffice...), so deleting on the laptop deletes on the phone
  too. A bubble over it names the app and field, and moving to another field
  switches the box; what you typed into a field that doesn't share its text
  comes back when you return to it.
- **Pick how the touchpad reaches the PC.** Tap "Connected · 9 ms" at the top
  of the Touchpad, Air mouse or Presentation tab: Auto (whichever answers
  faster, measured as you go), Wi-Fi or USB, or Bluetooth. Bluetooth carries
  the touchpad, keys and the typing box, so it keeps working with no network,
  and asks for what's missing on the way: the phone's Nearby devices
  permission, and an Allow on the PC. Auto never switches in the middle of a
  drag or a word, and never asks for anything by itself; it offers Set up.
  Each PC keeps its own choice. Bluetooth links one phone to a PC at a time.
- **Pictures and files wait over the typing box** with a small preview each,
  to take out with a tap or send with the message.
- **Bluetooth when there's no network.** Turn it on for a phone and a PC on
  both (the phone's Settings, and the device's settings on the PC). When they
  share no network, the PC can ring the phone and ask for its hotspot, short
  copied text goes both ways, codes from the phone's notifications are copied
  on the PC, and the Touchpad tab and its keyboard keep working. The link is
  encrypted with keys only that pair has, and the PC can be connected to only
  for a few seconds when it needs to be. Android 12 and later.
- **Instant Hotspot offers itself.** When the PC's internet goes, a
  notification offers a linked phone's hotspot (with Elevated): one click
  turns it on and joins it, finding its network the first time. Back in
  range of a known Wi-Fi network, the PC moves back and turns off the hotspot
  it turned on, with how much data it used. Home's Hotspot button shows
  whether the hotspot is really on.
  With Elevated, the phone turns its hotspot on through Android's tethering
  service, which Android 17 needs; without it, the phone asks you with a
  notification.

### Changed

- **Typing from the phone lands as typed.** Each change goes as one edit
  where it happened, instead of deleting and retyping everything after it;
  characters the laptop's layout lacks (’, é, emoji) are typed in place; keys
  go at a pace the desktop keeps up with; Caps Lock and layout switches are
  followed; and the first key after starting isn't lost.
- **Tap then drag drags,** from where you tapped, instead of selecting by
  word or maximising the window.
- **Pictures paste where you're typing on the PC** again: shrunk to a size the
  clipboard takes, and pasted only once the PC has them.
- **The typing box keeps what you typed.** It no longer empties itself while
  you pause, after a tap on the touchpad, or when you switch apps and come
  back. Where the laptop can't read a field, what you typed stays, with a note
  when it may differ there and a button to start afresh.
- **Chrome and Electron apps share their text fields** (Claude, VS Code,
  Slack, web pages) while you type from the phone, so the box shows what's
  already in them, multi-paragraph prompts included. The PC asks each app once,
  only when the phone types into it; Settings › General, "Show browser fields
  on the phone", turns it off.
- **Bluetooth fixes.** A message of exactly 4 KB no longer ends the link,
  more than about 20 keys typed in a burst no longer time out over it, and a
  PC whose Bluetooth is off no longer offers the link.
- **The typing box doesn't freeze or fill in suggestions.** It keeps following
  the laptop after an edit that didn't go through, or a read that failed
  while an app changed its field. A browser's address-bar suggestion stays out
  of the box, and what you type next replaces it on the laptop as typing there
  would. Once you've typed, the keyboard stays open until you close it.
- **The bubble over the typing box shows the app's icon,** with the field's
  name only when it adds something ("Claude · Claude" is gone), and no longer
  crowds the keys above it. It follows the window you're in, not another
  app's focus.
- **Confirmations come as toasts.** Dismissing the phone's notifications on
  the PC says so in a toast with Undo, instead of a row in the feed. On the
  phone, sharing to the PC closes the sheet with a toast when there's nothing
  more to do (the sheet stays to offer Paste on a PC that takes it), as does
  a share that waits for an offline PC.
- **The PC app scrolls with the touchpad** the way GNOME's own apps do: a
  flick keeps a list going and slows it down, instead of stopping the moment
  your fingers lift. Every list and page that scrolls up and down does it,
  from Photos and Messages to Settings and the sheets.
- **Copying a photo on the PC is quicker and says how it's going.** Copy
  spins until the photo is on the clipboard, then says Copied; Save no longer
  spins at the same time. It uses the full photo that clicking the tile
  already started bringing, rather than fetching it a second time, keeps it
  for the next copy and the viewer, and converts it for the clipboard in
  about half the time.

- **The PC's Bluetooth beacon no longer gives it away.** It used to broadcast
  part of the PC's ID all the time, so anyone scanning could recognise and
  follow the PC. Now it changes every 15 minutes, only your paired phones can
  recognise it, and with no phone paired the PC broadcasts nothing. On the
  phone, "Wake when PC is nearby" asks for the Nearby devices permission, and
  keeps working after the PC restarts, which it often didn't. The old beacon
  still goes out while a paired phone has an older G7 Link, so update both.
- **Figtree for text.** Both apps set their text in Figtree, a calmer and
  more readable face. Geist Mono stays for codes, keys, commands and timers.
- **Motion in both apps.** Pages, menus, sheets, banners and notifications
  move with one shared set of timings, and keys come back smoothly when the
  phone's keyboard goes down. Both apps follow the system's reduced-motion
  setting, and nothing animates while it can't be seen.
- **Pairing with a link** shows a code on both screens to compare.
- **Text and links shared from other apps** always ask which PC first.
- **The PC asks before opening a link** from a phone.
- **Phones can't type on a locked PC,** and PCs can't control a locked
  phone; the phone says when a PC controls it.
- **Elevated starts only on trusted Wi-Fi networks.**
- **The phone's name is on the network only while pairing,** and USB
  pairing works only while the pairing screen is open.
- **Copy says "Copied" on its button only,** without a second message.
- A phone's link in the timeline says "Sent from".
- The Screen tab's buttons show their whole names, with room above the
  keyboard.
- **Paste on the Touchpad tab is one quiet line** above the mouse keys, so
  the touchpad keeps its room.
- **Scroll mode shows a small pill** on the touchpad instead of a sentence
  across it.

### Fixed

- mDNS no longer busy-loops after it restarts, and closes the sockets of
  networks the PC has left.
- A phone or app window opens in front of the main window, not behind it.
- The conversation list stays where it was when you open a conversation.
- G7 Island no longer redraws every frame while music plays.
- The phone's touchpad moves the cursor at once, instead of now and then
  seconds later when control moved to the phone.
- Enter on the phone's keyboard loads a link in the same browser tab, instead
  of opening a new window; elsewhere it's still a new line.
- The virtual webcam no longer keeps a CPU core busy while nobody uses it.
- On GNOME, a copied code really reaches the clipboard. With the G7 Linux
  extension 1.5 it stays out of clipboard histories; with older ones, G7
  Linux's history sees it until it's wiped.
- Call audio only goes to your phone. The PC takes a Bluetooth device for
  your phone only when it has exactly the phone's name, never one whose name
  just contains it (someone else's "Pixel 8 Pro" for your "Pixel 8"), and
  remembers it only once you connect call audio to it. "Not this device" on
  the Calls page makes it forget a wrong one. Headsets and speakers are never
  taken for a phone.
- A call that ends while its audio is connecting no longer leaves the PC on
  call audio saying the phone "is still using its own audio".
- The PC's Bluetooth and hotspot settings files are written safely, and a
  damaged one is kept aside instead of being replaced.
- The phone says where to turn on "Your PC in your pocket" when the PC's
  files aren't shared.
- Much less memory for notification pictures, copied pictures, recordings'
  sound, screen sharing and the timeline.
- Received files are saved under names claimed exclusively, without
  text-direction tricks, and synced files stay inside the sync folder.
- Many limits on what other devices on the network and paired devices can
  ask for, and the G7 Link data folder is private to the user.

## 0.1.11 (2026-11-12)

Screenshots and recordings of the PC from the phone, a Paste chip, your own
say over Bluetooth media, and G7's own themes.

### Added

- **Screenshot the PC from the phone.** Home's "Screenshot" takes the PC's
  screen at full resolution: crop it on the phone, then save it, share it or
  copy it back to the PC. It is on the PC's clipboard too.
- **Record the PC's screen from the phone,** with its sound, from Home or
  the remote's Screen tab. The video lands in the PC's Videos and on the
  phone when you stop. Both need "See this screen" on for that phone, never
  work while the PC is locked, and the PC says each time.
- **Paste chip.** When the PC copies something while the phone's trackpad
  is open, a chip with its first line appears: tap to paste. Terminals get
  Ctrl+Shift+V. On GNOME this needs the G7 Linux extension 1.4.
- **Phone media on this PC,** per phone, in Home and Settings. Off by
  default: a phone connected over Bluetooth keeps its music on its own
  speaker or headphones. A change made while one device is away carries
  over when they reconnect, the latest one winning.
- **Type like a chat app.** The phone's keyboard field grows, Enter makes a
  new line, and a round button sends or dictates (hold to talk). Images
  paste where the PC is typing.
- **The phone's keyboard opens by itself** when a text box gets the focus on
  the PC.
- **Middle locks the trackpad to scrolling.**
- **Relays:** add, check and pick relay servers on both apps.

### Changed

- **G7's own themes.** Both apps use G7 Linux's palettes, or follow G7 Linux
  with "Match G7 Linux". The old Hive, Glass, Graphite and Bloom looks are
  gone.
- **What's on is visible.** Active buttons, tabs and rows use the accent in
  both apps.
- **The PC's player** puts its controls under the title, centred.
- **Copy says "Copied" where you clicked.**

### Fixed

- Phone notification pictures show whole instead of squeezed.
- An old chat no longer pops up again when another one gets a message.
- No message box and no Call for senders that take no replies.
- On GNOME, the phone's clipboard reaches the PC's clipboard whether or not
  G7 Link has the focus, and password managers' copies are never recorded.
- Many hardening fixes for pairing, storage paths, USB, Elevated and
  untrusted replies.

## 0.1.10 (2026-11-12)

Faster and more truthful everywhere: mirroring, calls, copying, the trackpad
and Bluetooth, plus a new Home built for a busy phone.

### Changed

- **Home, redesigned.** The actions sit in a fixed bar that never scrolls
  away; notifications are grouped by app, with the app's real icon, and
  scroll on their own; the phone's controls stay on the right.
- **Badges that mean something.** Messages and Calls count only what arrived
  since you last opened them, and clear when you do.
- **Messages has app tabs** (All, SMS, then each chat app) and shows each
  conversation's app icon.
- **The mirror window is the phone's screen and nothing else.** Its controls
  appear on hover. Mirroring converts colors on the GPU for a steadier 60 fps,
  and app windows lay out exactly as on the phone.
- **Real icons.** Both apps draw G7 Linux's glyphs, each matching what its
  row does, and an icon stays on the first line of a wrapped label.
- **Notifications on the PC** read as sender, then message, with the phone
  app's icon.

### Fixed

- Mirroring no longer turns up the phone's volume.
- Answer and Decline react at once, and clicking a phone notification no
  longer leaves a busy pointer.
- Copy shows "Copied" right away and never freezes the window.
- The phone's trackpad scrolls smoothly with two fingers, glides after a
  flick, and no longer right-clicks after a short scroll.
- The phone's trackpad, keys and buttons never wait behind slow PC replies.
- Replies are offered only to SMS senders that can receive them.
- Bluetooth call audio connects with one targeted request, shows
  "Connecting…", and says "On PC" only when the call is really there.
- Elevated starts over Wireless debugging, without a cable.
- A dead link is noticed within about 10 s while the app is open.
- Sharing the PC's screen with the phone recovers after a bad patch.
- The app opens maximized under the top bar, not over it.

## 0.1.9 (2026-11-11)

Both apps are redesigned in G7 Linux's own look. There were no 0.1.7 or 0.1.8
releases; those numbers went to test builds.

### Changed

- **Redesigned desktop app.** A phone picker and search in the header, a
  sidebar of sections with colored glyphs, and a footer with the connection,
  the battery, each screen's main action and Actions (Ctrl B), which lists
  everything else on that screen. Every screen is rebuilt with dense rows and
  Geist Mono, and the phone is drawn large only in the mirror window.
- **One welcome screen** replaces the setup walkthrough: it checks the local
  network, notifications, the webcam module and mouse and keyboard control,
  each with its fix, then pairs a phone.
- **Redesigned phone app.** Home lists what you can send to the PC, how you
  can control it and what the phone can do, as rows with colored icons; Guide
  and Settings sit in a bottom bar. First run is one screen of permissions.
- **Notifications read as sender, then message,** with the phone app's icon.
  The phone's name joins the title only when more than one phone is paired.
- **The window opens maximized**, under the top bar instead of covering it.
  F11 still makes it full screen.
- **The phone asks for the camera only when you use it**, not when pairing.

## 0.1.6 (2026-11-11)

The first release of G7 Link: the phone companion for G7 Linux, on a Linux PC
and an Android phone.

### New

- **Linux only.** The desktop app is built for Linux and installs as a `.deb`,
  `.rpm`, AppImage or tarball, or with `install.sh`. It uses the desktop's own
  notifications, media controls (MPRIS), clipboard, file manager and system
  tray.
- **Device keys sealed with your keyring.** On the PC the device key, clipboard
  history, the LocalSend identity and queued sends are sealed with a key kept
  in the desktop's Secret Service (GNOME Keyring or KWallet). Without a keyring
  they stay in files only your account can read. Existing keys are sealed on
  first start, and a key the keyring can't open is never overwritten.
- **G7's look.** Both apps follow G7's design: dark first, G7's colors and
  glyphs, Geist Mono for code, and no card boxes. The Cobalt theme and a bottom
  dock are new on the desktop; the other themes stay in Settings.
- **The phone app is one scan away.** The installer ends with a QR code to scan
  with the phone's camera for the Android app; `g7link-desktop --phone-app`
  shows it again.
- **Full screen.** The app opens full screen, and phone and app windows can go
  full screen too.
- **Answer a ringing call from Home.**

### Fixed

- Work for the Qt thread is never run after the code that asked for it has
  given up.
- `install.sh --uninstall` runs the app's own cleanup first.
