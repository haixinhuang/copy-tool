# copy-tool

copy-tool is a Tauri desktop utility for macOS and Windows. It types local text
into the currently focused remote desktop or bastion input field by sending
keyboard events, which helps when normal clipboard paste is disabled.

## Platform Support

| Platform | Status | Notes |
| --- | --- | --- |
| macOS | Supported and tested locally | Requires Accessibility permission. Use `/Applications/copy-tool.app` rather than a temporary debug app path. |
| Windows | Supported by code path, needs Windows build/test | Build on Windows with Tauri. Global `Esc` stop is enabled on Windows. |

The app intentionally supports only characters that can be sent reliably as
keyboard events:

```text
Tab, newline, and printable ASCII from space through ~
 !"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\]^_`abcdefghijklmnopqrstuvwxyz{|}~
```

Chinese characters, Chinese punctuation, emoji, accented letters, smart quotes,
and other Unicode characters are rejected before typing starts.

## Install Dependencies

```bash
npm install
```

You also need the normal Tauri prerequisites for your platform:

- macOS: Xcode Command Line Tools and Rust.
- Windows: Rust, WebView2, and Microsoft C++ Build Tools.

## Run During Development

```bash
npm run tauri:dev
```

For permission-sensitive macOS testing, prefer the installed app flow below
instead of running from `src-tauri/target/...`.

## macOS Usage

For day-to-day use on macOS, install and run the app from a stable path:

```bash
npm run mac:install
open "/Applications/copy-tool.app"
```

Then grant Accessibility permission to `/Applications/copy-tool.app`.

macOS may keep prompting if you run unsigned debug builds from
`src-tauri/target/...` or rebuild the app frequently. The install script signs
the app after copying it to `/Applications`. It uses a stable ad-hoc designated
requirement by default; for the most stable permission behavior across machines
and macOS updates, use a real Apple Development or Developer ID certificate:

```bash
MACOS_CODESIGN_IDENTITY="Apple Development: Your Name (TEAMID)" npm run mac:install
```

If prompts continue, remove old `copy-tool` entries from System Settings ->
Privacy & Security -> Accessibility, add `/Applications/copy-tool.app`, enable it,
and restart the app.

## Windows Usage

Build and run on a Windows machine:

```powershell
npm install
npm run tauri:dev
```

To create a Windows bundle:

```powershell
npm run tauri:build
```

Then run the generated app from `src-tauri\target\release\bundle\...`.

Windows notes:

- Use a normal desktop text field in the RDP or bastion session.
- `Esc` can stop the active typing task on Windows.
- UAC secure desktop, lock screens, password fields, elevated-window isolation,
  and applications that block simulated input are not guaranteed.

## How To Use

1. Paste text into the editor, or import a `.txt` file.
2. Confirm the text contains only supported characters.
3. Set the countdown and typing speed.
4. Click `开始输入`.
5. During the countdown, focus the target input box in the RDP or bastion window.
6. Wait for the app to finish, or return to copy-tool and click `停止`.

When all characters have been sent, the app returns to the ready state so you can
edit the text and start again.

## Platform Notes

- macOS requires Accessibility permission for simulated keyboard input. Global
  `Esc` monitoring is disabled on macOS because the event-listener backend can
  crash inside system input-source APIs on recent macOS versions; use the window
  `停止` button instead.
- The app does not use the clipboard to transfer content into the remote session.
