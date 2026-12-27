# Recording Your PC's Screen

G7 Link records your PC's screen, a window or an area of the screen, with the PC's sound, your microphone and your camera, to one MP4 on your PC. It needs no phone, account or internet, and nothing is uploaded.

## What You Need

| Part | Requirements |
| :--- | :--- |
| **The screen** | On Wayland: PipeWire and a desktop portal that can share the screen. On X11: nothing more. |
| **The video** | FFmpeg's `libavcodec` for your graphics card's encoder, or OpenH264. |
| **A camera** | One the kernel knows (V4L2), which is nearly every USB and built-in one, that sends ordinary or JPEG pictures. |
| **Sound** | `libavcodec`, and `parec` or `pw-record`. Without them the recording is made without sound. |

The G7 Link packages install these as recommended packages.

## Step-by-Step Use

1. Open the recorder: **Record screen** in the G7 menu or the tray, **Record Screen** in the `Command Palette` or in the G7 Linux launcher, or `g7link-desktop --task record-screen`.
2. Choose what to record and press **Start recording**.
3. On Wayland, your desktop asks which screen to share the first time. G7 Link remembers it if your desktop allows that; **Change** asks again. On X11, G7 Link asks only if you have more than one screen.
4. For an area, drag over a picture of your screen, and press **Start recording** there. It's used again the next time; **Change** lets you draw another. For a window, your desktop asks which one, or on X11 you click it.
5. A countdown runs. Click it or press `Esc` to cancel.
6. While it records, the tray icon has a red dot, and its menu has **Pause**, **Stop**, the microphone, **Draw on the screen** and the camera. A quiet notification has **Pause** and **Stop** too. Opening the recorder, also with a click on the tray icon, pauses the recording first, so its window isn't in your video.
7. When you stop, the video is in your Videos folder. **Trim** opens it for cutting.

## What the Options Do

- **Screen**, **Window** or **Area**: Only what your desktop lets apps record is there. **Camera** is there if one is connected.
  - A window is recorded also when others are in front of it. The video keeps the size the window had at the start: if you make the window larger or smaller, its picture is scaled to fit, with black borders. When the window closes, the recording is saved.
  - An area can be any size from 64 × 64 pixels, or keep to 16:9, 9:16 or 1:1. With the keyboard, the arrow keys move it, with `Shift` in larger steps and with `Ctrl` they change its size; `Enter` starts and `Esc` cancels.
- **Camera**: Puts you over the screen, in a bubble you drag to its place on the small picture of your video. It can be a circle, a square, wide or tall, and small, medium or large; with the keyboard, the arrow keys move it. What you see there is what's in the video, also with **Mirror image**. While the recording is paused you can move the bubble, let the camera fill the whole video, or hide it. Choose **Camera** beside **Area** to record nothing but the camera. It's on only while you see it here or record with it.
- **Microphone** and **PC sound**: What you hear in the video. Both are mixed into one track. Click the microphone's row to choose another one; if the chosen one is unplugged, your desktop's default one is used. **Reduce background noise**, in the same menu, takes a fan or hiss out of it. It's on unless you turn it off. The bars show how loud it is. They stay away for a Bluetooth headset, because opening its microphone makes everything it plays sound like a call.
- **Pointer**: Whether the mouse pointer is in the video.
- **Show clicks**: Puts a ring around the pointer in the video wherever you click. It's there on X11, and on GNOME with the G7 Linux Companion extension 1.6 or newer, for recordings of a screen or an area.
- **Picture size**: **Automatic** picks the largest size your PC keeps up with, which G7 Link measures. You can also choose a size up to your screen's own; what your PC was too slow for says **may stutter**.
- **Smoothness**: 30 or 60 frames a second, or **Automatic**.
- **File**: **Smaller**, **Balanced** or **Best**. The window shows the most a minute can take.
- **Format**: Only there if your graphics card can make H.265. **Automatic** is H.264, which plays everywhere, and H.265 for screens too large for it (wider than 4096 pixels).
- **Hide notifications**: Turns on your desktop's do not disturb while you record a screen or an area, so that nobody's message ends up in the video, and turns it off again afterwards. It's only there where G7 Link knows how to do that, and it leaves a do not disturb alone that you turned on yourself.
- **Countdown**: 3, 5 or 10 seconds, or **None**.
- **Speaker notes**: A window for what you want to say, see [Notes to Read From](#notes-to-read-from).
- **Shortcuts**: `Ctrl+Alt+R` opens this window, closes it again while it's in front, and stops and saves a recording. Press other keys for it in **Settings › Shortcuts**, or turn it off. There you can also set keys for pausing, the microphone, how the camera is shown, and drawing, which have none until you do.
  - Your desktop may ask you once whether G7 Link can use its shortcuts. If you said no, **Ask again** in the same settings brings the question back.
  - If your desktop has no shortcuts for apps, bind keys to these commands in its own settings: `g7link-desktop --task record-toggle`, `record-pause`, `record-stop`, `record-mute`, `record-camera` and `record-draw`.

When only a window or the camera is recorded, a small bar with the same controls stays on the screen, because it can't get into the video.

## Drawing on the Screen

While you record a screen or an area, **Draw on the screen** in the tray's menu, a shortcut, or the paused recorder lets you draw over everything with the mouse or a pen. What you draw is in the video and fades away after three seconds. Until you're done, clicks draw instead of reaching your apps.

| Key | What it does |
| :--- | :--- |
| `1` to `5` | Red, yellow, green, blue or white |
| Mouse wheel | Thicker or thinner |
| Right click, `Delete` | Wipe everything away |
| `Esc` | Stop drawing |

On desktops that don't show what's behind a window, such as most window managers on Wayland, you draw on a still picture of the screen.

## Notes to Read From

**Speaker notes** opens a window for what you want to say. **Size** sets how large the text is. With **Rolling**, it moves on by itself while you record, from the top; scroll at any time to go back.

The notes never get into the video. While you record a window or the camera, they stay on the screen for you to read. While you record a screen or an area, they hide, unless they're on another screen than the one you record.

## Watching, Trimming and Joining

**Screen Recordings** lists what you recorded: the camera button in the recorder's title, **Screen Recordings** in the `Command Palette`, or `g7link-desktop --task screen-recordings`. Right-click one to play it in your video player, show it in its folder, copy, rename or delete it.

Click a recording to open it:

- **Shorten it**: Pull the grips at both ends of the timeline in.
- **Cut something out**: Drag over the pictures to choose a part, and press **Cut out**. Click a part that's cut out to put it back.
- **Save** replaces the recording and moves the old one to the trash. **Save a copy** keeps both. Until then nothing changes in the file, and cuts you haven't saved are still there when you open the recording again while G7 Link runs.
- **Join several**: In the list, hold `Ctrl` and click them in the order they should have, then press **Join**. They must have the same picture size.

Most of the video is copied as it is, so saving takes moments and loses no quality; only the pictures right after a cut are made anew.

| Key | What it does |
| :--- | :--- |
| `Space` | Play or pause |
| `←` `→` | One picture back or on; with `Shift`, five seconds |
| `Home` `End` | To the beginning or the end |
| `I` `O` | The chosen part begins, or ends, here |
| `Delete` | Cut out what's chosen, or put it back |
| `Ctrl+Z` `Ctrl+Shift+Z` | Undo, redo |
| `Ctrl+S` | Save |
| `Esc` | Back to the list |

## When Something Gets in the Way

- **You lock the PC**: The recording pauses. It goes on when you unlock and press **Resume**.
- **Your PC can't keep up**: The recording goes on with fewer frames a second, and the notification says so. Sound and length stay right. When there's time again, so do the frames.
- **Nothing comes from the microphone**: The notification says so after a few seconds.
- **The camera is unplugged**: The recording goes on without it, and the notification says so. When it's back, so is your picture.
- **Another app is using the camera**: The recorder says so before it starts.
- **The disk fills up**: The recording stops and is saved while there's still room.
- **You stop sharing from your desktop's own indicator**: The recording is saved.
- **G7 Link or the PC stops**: The recording is finished the next time G7 Link starts. The last seconds may be missing.
- **You quit G7 Link**: The recording is saved first.

## Data and Privacy

- **Where data stays**: Recordings are ordinary files in your Videos folder that only your user can read. G7 Link keeps no copy, only a small picture of each and its length, to list them; they go when the recording does. Your speaker notes are kept in G7 Link's data folder, for your user only, until you empty them.
- **Where data travels**: Nowhere.

## Limits

- A click shorter than a picture of the video, as some touchpads make, can be missing from **Show clicks**. KDE has its own effect for this, **Mouse Click Animation** in its desktop effects.
- Cameras that need libcamera, as in some newer laptops with an Intel IPU6, can't be used yet, nor can your phone's camera.
- On X11, a window can be recorded while it's on another workspace only if your desktop keeps drawing it there.
- Without `libpipewire`, a Wayland screen is read through GStreamer and its PipeWire plugin if those are installed; windows and areas can't be recorded then.
- A lock screen that tells neither the system nor other apps that it's on can't be noticed, and the recording goes on. GNOME, KDE, Cinnamon, MATE and Xfce say so, and G7 Link knows the usual lockers for window managers, such as swaylock, hyprlock and i3lock.
- Some desktops show their own sharing indicator, which can be in the video.
