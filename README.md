# Camera Crop

**Zoom your webcam in, for every app at once.**

Wide-angle webcams show too much room. Camera Crop sits between your real webcam and Zoom, Teams, Slack or any other video app. You draw a box around the part of the picture you want, and those apps get just that part, scaled back up to full size.

That's the whole app. It adds a new camera called **Camera Crop** to Windows; you pick it in your meeting app instead of your real webcam.

```
your webcam  →  Camera Crop (crops + zooms)  →  Zoom / Teams / Slack / any app
```

![Screenshot of Camera Crop usage](camera-crop-software-camera-screenshot.png)

## Install

You need Windows 11 and [Rust](https://rustup.rs) (the MSVC toolchain, which `rustup` installs by default).

1. **Build it.** In a terminal in this folder:
   ```powershell
   cargo build --release
   ```
2. **Register the virtual camera with Windows.** This step needs admin rights, so open PowerShell **as administrator** in this folder and run:
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\install-vcam.ps1
   ```
   It copies the camera driver piece to `C:\ProgramData\CameraCrop\bin` and registers it. It briefly restarts the Windows camera service, so close any video call first. Run it again whenever you rebuild.
3. **Run the app** as your normal user:
   ```powershell
   target\release\camera-crop.exe
   ```

## Use

1. Pick your webcam from the **Camera** list.
2. Drag the yellow box to frame yourself. Drag a corner or scroll to zoom (1x to 8x). The right-hand pane shows what others will see.
3. Click **Start virtual camera**.
4. In Zoom, Teams or Slack, choose **Camera Crop** as your camera. (Windows may list it as "Camera Crop (Windows Virtual Camera)".)

While the virtual camera is on, you can keep moving the box; your meeting follows along. If the picture is upside down, tick **Rotate 180°**. Some webcams (the NexiGo HD, for one) need this.

The camera stays available while the app is open and disappears when you close it. Your crop is remembered.

To remove it, run `scripts\uninstall-vcam.ps1` as administrator.

## How it works

| Part            | What it does                                                                                                                                                                                                                                                                                                                 |
| --------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `crates/app`    | The window: camera picker, live preview, crop box, Start/Stop button.                                                                                                                                                                                                                                                        |
| `crates/vcam`   | The virtual camera, a DLL that Windows' camera service loads. It reads your real webcam through Windows' shared camera handle (so other apps can still use the webcam), crops each frame, and hands Windows a 1280x720 picture at 30 fps. It's a Rust port of [smourier/VCamSample](https://github.com/smourier/VCamSample). |
| `crates/shared` | Code both use: crop settings, webcam capture, crop and scale.                                                                                                                                                                                                                                                                |
| `crates/probe`  | Small test tools (see Troubleshooting).                                                                                                                                                                                                                                                                                      |
| `scripts/`      | Install and uninstall the virtual camera (admin).                                                                                                                                                                                                                                                                            |

The app writes your crop box to `C:\ProgramData\CameraCrop\config.json`. The virtual camera re-reads that file whenever it changes, so moving the box updates your meeting within a fraction of a second.

## Troubleshooting

- The virtual camera logs to `C:\ProgramData\CameraCrop\vcam.log`.
- If Camera Crop can't get frames from your webcam, it shows a moving test pattern and keeps retrying. The log says why.
- `target\release\vcam_live_test.exe 150 out.bmp` checks the whole path through Windows: it starts the virtual camera, reads 150 frames like a meeting app would, and saves one as an image.
- `target\release\vcam_selftest.exe target\release\camera_crop_vcam.dll 150 out.bmp` tests the DLL without installing it.
- `target\release\cam_info.exe "<camera name>"` prints what format a camera delivers.

## Limits (it's a proof of concept)

- Output is fixed at 1280x720, 30 fps. Cameras that aren't widescreen (16:9) will look stretched.
- Everything runs on the CPU; it holds about 30 fps on a typical PC.
- **Camera Crop** serves one app at a time. If a second app tries to open it, that app gets a "camera in use" error, so close the first one. (The webcam itself can still be shared.)
- When a call starts the camera, you may see about a second of test pattern first.

## Credits

Built by [Claude](https://claude.com/claude-code) (Anthropic's AI coding assistant) in about an hour, from the first line of code to a working virtual camera, with Micah Murray steering, testing and approving each step. That hour included writing the Windows COM plumbing in Rust, porting the virtual camera sample, and tracking down why the picture came out upside down.
