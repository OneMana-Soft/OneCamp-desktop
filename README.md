# OneCamp for the desktop

OneCamp in its own window, for Windows, macOS and Linux. Chat, docs, tasks,
calls and AI teammates from your workspace, with native notifications and a
tray icon that keeps it running so messages still reach you.

**Download:** [the latest release](https://github.com/OneMana-Soft/OneCamp-desktop/releases/latest).

| Your computer | File |
|---|---|
| Windows | `OneCamp_x.y.z_x64-setup.exe` |
| Mac with Apple silicon (M1 and later) | `OneCamp_x.y.z_aarch64.dmg` |
| Mac with Intel | `OneCamp_x.y.z_x64.dmg` |
| Linux | `.AppImage`, `.deb` or `.rpm` |

## Using it

1. Open OneCamp and enter your workspace's address, the one you open in your
   browser, for example `onecamp.yourcompany.com`. No workspace yet? Choose
   **Try the live demo**.
2. Sign in as usual. Google and single sign-on work inside the app.
3. Closing the window keeps OneCamp in the tray. To quit, use the tray icon's
   menu. **Open at login** (off until you tick it; OneCamp then starts in the
   tray), **Change workspace…** and **Check for updates** are there too.

What's unread shows on the app's icon: a count on the dock on macOS and on a
Linux dock that reads Unity's launcher count (libunity installed), a dot on the
Windows taskbar, and in the tray icon's tooltip where the system shows one. Clicking a notification opens
what it's about (on macOS, coming back to the window soon after one does).

Links that start `onecamp://open/app/` open that page of your workspace in the
app: `onecamp://open/app/chat/…` is your workspace's `/app/chat/…`.

The app holds no copy of OneCamp: it opens your workspace, so it always matches
the version your server runs. Links to other sites open in your browser.

### Tabs

Open pages in tabs, each with its own Back and Forward, in a slim strip above
the app. Tabs come from your workspace's web app, so they show once your server
runs a version that has them.

| | Windows and Linux | macOS |
|---|---|---|
| New tab on this page | Ctrl+T | ⌘T |
| Close this tab | Ctrl+W | ⌘W |
| Next / previous tab | Ctrl+Tab / Ctrl+Shift+Tab, or Ctrl+PageDown / Ctrl+PageUp | Ctrl+Tab / Ctrl+Shift+Tab |
| Tab 1 to 8 / the last tab | Ctrl+1 to Ctrl+8 / Ctrl+9 | ⌘1 to ⌘8 / ⌘9 |
| Back / Forward in this tab | Alt+Left / Alt+Right, Ctrl+[ / Ctrl+], or the mouse's side buttons | ⌥← / ⌥→, ⌘[ / ⌘] |
| Open a link in a new tab | Ctrl+click or middle-click it (add Shift to go to it) | ⌘-click or middle-click it (add Shift to go to it) |

Right-click a tab to pin, duplicate or close it, or to close the others. A
pinned tab sits at the left as its icon, and you unpin it before closing it; a
link or a notification you open while on it opens in a new tab. The last tab
always stays, and there can be up to 20.

Your tabs are kept on this computer for this workspace and for you alone, come
back as you left them when you open the app again, and are deleted when you
sign out. During a call the strip steps aside, and in a window narrower than
640 pixels it hides.

### Dictation that stays on your computer

In the app, **Dictate** (the microphone in the AI panel, or in the composer's
AI menu) transcribes on your own computer: the audio never leaves it, and it
works even if your workspace has no speech engine set up. The first time, choose
**Set up dictation**: the app downloads a speech model of about 690 MB
([Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3),
25 European languages) and ONNX Runtime, each checked against a pinned
checksum. While it listens, the tray icon says **OneCamp is listening…**.

It needs a Mac with Apple silicon, or Windows or Linux on x64 or ARM. On an
Intel Mac, dictation uses your workspace's speech engine when it has one.

### Calls on Linux

On Linux the app lets your workspace use your camera and microphone, and
capture your screen where your desktop offers screen sharing (PipeWire and the
desktop portal). A call itself needs WebRTC, and Debian, Ubuntu, Fedora and
Arch build the system's web engine (WebKitGTK) without it, so on those, join
calls from your browser. Where WebKitGTK has WebRTC, calls work in the app.

The Windows installer is not yet code-signed: Windows may show "Windows
protected your PC"; choose **More info**, then **Run anyway**. The Mac app is
signed, but not notarized by Apple, so the first time you open it macOS says it
cannot check it: choose **Done**, then in **System Settings → Privacy &
Security** choose **Open Anyway** beside OneCamp (on macOS 14 and earlier,
right-click the app and choose **Open**).

## Building

Requirements: Rust (stable), Node 20 and pnpm, plus on Linux
`libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libasound2-dev`.

```
pnpm install
pnpm dev      # run it
pnpm build    # installers in src-tauri/target/release/bundle
cd src-tauri && cargo test
```

On Linux, `tests/linux-calls/run.sh` checks calls end to end: it runs the app
under Xvfb with WebKitGTK's fake camera and microphone and checks that your
workspace can use them and another site cannot. It needs `xvfb`, `dbus` and the
GStreamer plugins listed in `.github/workflows/ci.yml`, which runs it on every
push to main.

Releases are built by `.github/workflows/release.yml` when a `v*` tag is pushed.

## Security

- Only the bundled setup page may change which workspace the app opens.
- Your workspace's pages may show notifications, set the unread count and use
  on-device dictation, and can do nothing else through the app. No other site
  gets any of these.
- An `onecamp://` link only ever opens a page under `/app/` of your own
  workspace. Any other link is refused: another path, host or site, `..`, a
  port or a user. It never reaches your browser or a shell, and your
  workspace's own access rules decide what the page shows.
- Calls: on Windows and macOS the system asks you before a page may use your
  camera or microphone. On Linux the app decides: your workspace's pages may
  use the camera, the microphone and screen sharing, and no other site may.
- Any new window a page asks for opens in your browser instead.
- Updates are signed, and the app refuses one whose signature does not match.

Report security problems to support@onemana.dev.

## Licence

MIT. The OneCamp server is at https://github.com/OneMana-Soft/OneCamp and the
web app at https://github.com/OneMana-Soft/OneCamp-fe.

Dictation follows the approach of [Handy](https://github.com/cjpais/Handy)
(MIT) and runs NVIDIA's Parakeet TDT 0.6B v3, used under
[CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/), through
[transcribe-rs](https://crates.io/crates/transcribe-rs) and the ONNX export by
[istupakov](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx).
