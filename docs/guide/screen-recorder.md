# Recording Your PC's Screen

G7 Link records your PC's screen, its sound and your microphone to one MP4 on your PC. It needs no phone, account or internet, and nothing is uploaded.

## What You Need

| Part | Requirements |
| :--- | :--- |
| **The screen** | On Wayland: PipeWire, GStreamer with its PipeWire plugin, and a desktop portal that can share the screen. On X11: nothing more. |
| **The video** | FFmpeg's `libavcodec` for your graphics card's encoder, or OpenH264. |
| **Sound** | `libavcodec`, and `parec` or `pw-record`. Without them the recording is made without sound. |

The G7 Link packages install these as recommended packages.

## Step-by-Step Use

1. Open the recorder: **Record screen** in the G7 menu or the tray, **Record Screen** in the `Command Palette` or in the G7 Linux launcher, or `g7link-desktop --task record-screen`.
2. Choose what to record and press **Start recording**.
3. On Wayland, your desktop asks which screen to share the first time. G7 Link remembers it if your desktop allows that; **Change** asks again.
4. A countdown runs. Click it or press `Esc` to cancel.
5. While it records, a quiet notification has **Pause** and **Stop**. Opening the recorder again pauses the recording first, so its window isn't in your video.
6. When you stop, the video is in your Videos folder.

## What the Options Do

- **Microphone** and **PC sound**: What you hear in the video. Both are mixed into one track.
- **Pointer**: Whether the mouse pointer is in the video.
- **Picture size**: **Automatic** picks the largest size your PC keeps up with. You can also choose a size up to your screen's own.
- **Smoothness**: 30 or 60 frames a second, or **Automatic**.
- **File**: **Smaller**, **Balanced** or **Best**. The window shows the most a minute can take.
- **Countdown**: 3, 5 or 10 seconds, or **None**.
- **Shortcuts**: Set your own for starting or stopping and for pausing in **Settings › Shortcuts & Rules**. They are off until you do.

## When Something Gets in the Way

- **You lock the PC**: The recording pauses. It goes on when you unlock and press **Resume**.
- **The disk fills up**: The recording stops and is saved while there's still room.
- **You stop sharing from your desktop's own indicator**: The recording is saved.
- **G7 Link or the PC stops**: The recording is finished the next time G7 Link starts. The last seconds may be missing.
- **You quit G7 Link**: The recording is saved first.

## Data and Privacy

- **Where data stays**: Recordings are ordinary files in your Videos folder that only your user can read. G7 Link keeps no copy.
- **Where data travels**: Nowhere.

## Limits

- It records one whole screen. Choosing a window or an area isn't possible yet.
- A lock screen that tells neither the system nor other apps that it's on can't be noticed, and the recording goes on. GNOME, KDE, Cinnamon, MATE and Xfce say so, and G7 Link knows the usual lockers for window managers, such as swaylock, hyprlock and i3lock.
- Some desktops show their own sharing indicator, which can be in the video.
