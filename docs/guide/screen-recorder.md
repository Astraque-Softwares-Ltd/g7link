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
6. While it records, a quiet notification has **Pause** and **Stop**. Opening the recorder again pauses the recording first, so its window isn't in your video.
7. When you stop, the video is in your Videos folder.

## What the Options Do

- **Screen**, **Window** or **Area**: Only what your desktop lets apps record is there. **Camera** is there if one is connected.
  - A window is recorded also when others are in front of it. The video keeps the size the window had at the start: if you make the window larger or smaller, its picture is scaled to fit, with black borders. When the window closes, the recording is saved.
  - An area can be any size from 64 × 64 pixels, or keep to 16:9, 9:16 or 1:1. With the keyboard, the arrow keys move it, with `Shift` in larger steps and with `Ctrl` they change its size; `Enter` starts and `Esc` cancels.
- **Camera**: Puts you over the screen, in a bubble you drag to its place on the small picture of your video. It can be a circle, a square, wide or tall, and small, medium or large; with the keyboard, the arrow keys move it. What you see there is what's in the video, also with **Mirror image**. While the recording is paused you can move the bubble, let the camera fill the whole video, or hide it. Choose **Camera** beside **Area** to record nothing but the camera. It's on only while you see it here or record with it.
- **Microphone** and **PC sound**: What you hear in the video. Both are mixed into one track. With more than one microphone, click the row to choose; if the chosen one is unplugged, your desktop's default one is used. The bars show how loud it is. They stay away for a Bluetooth headset, because opening its microphone makes everything it plays sound like a call.
- **Pointer**: Whether the mouse pointer is in the video.
- **Picture size**: **Automatic** picks the largest size your PC keeps up with, which G7 Link measures. You can also choose a size up to your screen's own; what your PC was too slow for says **may stutter**.
- **Smoothness**: 30 or 60 frames a second, or **Automatic**.
- **File**: **Smaller**, **Balanced** or **Best**. The window shows the most a minute can take.
- **Format**: Only there if your graphics card can make H.265. **Automatic** is H.264, which plays everywhere, and H.265 for screens too large for it (wider than 4096 pixels).
- **Countdown**: 3, 5 or 10 seconds, or **None**.
- **Shortcuts**: Set your own for starting or stopping and for pausing in **Settings › Shortcuts & Rules**. They are off until you do.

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

- **Where data stays**: Recordings are ordinary files in your Videos folder that only your user can read. G7 Link keeps no copy.
- **Where data travels**: Nowhere.

## Limits

- Cameras that need libcamera, as in some newer laptops with an Intel IPU6, can't be used yet, nor can your phone's camera.
- On X11, a window can be recorded while it's on another workspace only if your desktop keeps drawing it there.
- Without `libpipewire`, a Wayland screen is read through GStreamer and its PipeWire plugin if those are installed; windows and areas can't be recorded then.
- A lock screen that tells neither the system nor other apps that it's on can't be noticed, and the recording goes on. GNOME, KDE, Cinnamon, MATE and Xfce say so, and G7 Link knows the usual lockers for window managers, such as swaylock, hyprlock and i3lock.
- Some desktops show their own sharing indicator, which can be in the video.
