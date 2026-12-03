# PerchWin

**See when Claude Code needs you, answer it right where your notifications appear, and jump back.**
An unofficial Windows port of [Perch](https://github.com/asafofer/perch), the macOS notch app by Asaf Ofer.

> Early: v0.1 is the first working slice. Not affiliated with Perch or Anthropic.

## What it does today

- **Live status.** Claude Code tells PerchWin the moment a session starts working, finishes, fails or asks for permission.
- **Answer from the card.** When a Claude app (Code tab) session asks to run a command or asks you a question, a card slides
  out of the corner at the taskbar's right end, where Windows shows notifications (below the taskbar when it is at the top), with **Allow / Deny** or the choices. The app's own prompt stays up too; whichever you answer first wins.
  When nothing needs you, the card tucks back into the corner and PerchWin takes no room on screen.
- **Type your own answer.** A question card also has **Other…**: click it, type, press <kbd>Enter</kbd> (or
  <kbd>Esc</kbd> to go back to the choices). Only then does PerchWin take the keyboard, and it hands it back to the
  window you were in as soon as you send, cancel or click away.
- **Always allow.** When Claude Code offers its own "Yes, and don't ask again" rule for a request, the card shows that
  rule and where it will be kept (say, `Bash(npm test *)` in this project, just for you) before you press **Always
  allow**. PerchWin only passes Claude Code's rule on: it never changes the permission mode, never adds a folder, and
  never lets a whole shell through (`Bash`, `Bash(*)`). Each rule you keep is written to the log. To take one back,
  remove it from `.claude/settings.local.json` (or the settings file the card named), or use `/permissions` in a terminal.
- **Several at once.** When more than one session waits on you, the cards pile up like cards in a wallet, newest on
  top: a new request drops onto the pile, and the ones under it sink a step. The top card is whole and answerable; up
  to four more peek out under it, each a little narrower. Move the mouse onto the pile and the top card lifts away while
  the pile opens under it, every card the same size with its title showing. The card under the mouse shows whole (answer it
  right there), with the newer ones stacked above it and the older ones below; click one to bring it to the top. Or press **+N ▾** to lay them
  all out (up to half the screen; scroll for the rest, a blur at the bottom says more is below). The card you are
  typing in stays on top when another request arrives.
- **Jump back.** One click opens the session in the Claude app, or its folder in VS Code for a terminal session.
- **While you were away.** Step away for a while (10 min by default) and, when you are back, one card says what each
  session did meanwhile: what finished and when, what is still waiting on you (answer it right there), with Pick up to
  go back. It waits while you present or play full screen. Change or turn it off from the tray (Welcome back after),
  or open it any time with **Where was I**.
- **All sessions.** <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>P</kbd> (or the tray icon) lists every session PerchWin has heard from.

PerchWin never takes the keyboard, and a terminal session's prompt is never held: there, the card only tells you, and you
answer where it is asked.

## Install

1. Download `PerchWin_x.y.z_x64-setup.exe` from the [latest release](../../releases/latest) and run it. It installs for
   you only, with no admin rights. The installer is not code-signed yet, so Windows may say "Windows protected your
   PC": choose More info → Run anyway.
2. Right-click the tray icon and turn on **Live status for Claude Code**. This adds PerchWin's hook entries to
   `%USERPROFILE%\.claude\settings.json` (your file is backed up once as `settings.json.before-perchwin`). Turning it off
   removes only PerchWin's entries.
3. Start a **local** session in the Claude app's Code tab. Cloud sessions run elsewhere, so their hooks cannot reach your PC.

PerchWin uses no tokens: it only listens to hooks and reads files on your PC. It never calls a model.

## How it works

```mermaid
flowchart LR
  A["Claude Code hook<br>perchwin.exe hook claude Stop"] -- "named pipe<br>\\.\pipe\perchwin-USER" --> B["perchwin-core<br>hub: status, held requests"]
  B -- snapshot JSON --> C["Card (WebView2)<br>ui/"]
  C -- "allow / deny / open" --> B
  B -- "answer" --> A
```

- `core/` is pure Rust with no Windows APIs: hook events, what an agent asks, live status, the hub that decides what is
  held and shown, and the hook installer. Its modules mirror Perch's `PerchCore` so fixes upstream are easy to carry over.
  `cargo test -p perchwin-core` runs on any OS.
- `app/` is the Tauri 2 shell: the panel (no taskbar button, never activated), the tray, the shortcut and the pipe server.
  The same `perchwin.exe` is also the hook: run as `perchwin.exe hook <agent> <event>`, it forwards stdin to the pipe and
  prints the answer. No shell script, curl or Git Bash needed.
- `ui/` is plain HTML, CSS and JS. Open `ui/index.html?s=ask` (or `question`, `done`, `list`) in a browser to see every
  state with sample data. Serve the repo root with any static server and open `tests/ui/lifecycle.html` to run the
  card's show / tuck-in tests in a browser.

## Release a new version

Set the version in `Cargo.toml` and `app/tauri.conf.json`, commit, then push a tag with the same number:

```powershell
git tag v0.4.0
git push origin v0.4.0
```

GitHub Actions builds the installer and publishes it as a release. A tag that does not match the version stops the build.

## Build from source

Needs Windows 10/11, [Rust](https://rustup.rs), the Visual Studio C++ Build Tools and WebView2 (built into Windows 11).

```powershell
cargo test -p perchwin-core
cargo install tauri-cli --version "^2" --locked
cd app
cargo tauri dev      # run it
cargo tauri build    # the installer, in target\release\bundle\nsis
```

## Not yet

From Perch, still to come: replies, the list of sessions from transcripts (not just
hooks), Codex / OpenCode / Cursor, keyboard answers, and multi-question cards. See `core/src/lib.rs` for how the code maps to Perch's.

## License

MIT. PerchWin ports code and design from [Perch](https://github.com/asafofer/perch) (MIT, © Asaf Ofer and Perch
contributors); its notice is kept in [LICENSE](LICENSE).
