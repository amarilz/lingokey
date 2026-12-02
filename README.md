# LingoKey

Translate selected text on macOS with a keyboard shortcut and copy the result to your clipboard. Requires Rust and Google Chrome.

## Installation

From the repository directory, run `cargo install --path .`. Edit the source and target languages and the Chrome executable path in `config.toml`, then restart LingoKey to apply changes. The default language pair is English to Italian.

## Hammerspoon integration

Add this line to `~/.hammerspoon/init.lua`, replacing the example path with the absolute path to your checkout, then reload Hammerspoon.

```lua
dofile("/absolute/path/to/lingokey/hammerspoon.lua")
```

Grant Hammerspoon Accessibility permission. Select text, press and release **⌘ + `\`**, and wait for “Translation copied.” Paste with **⌘V**. To change the shortcut, edit the binding in `hammerspoon.lua`.

Hammerspoon runs the `lingokey` executable from `~/.cargo/bin`, or from `$CARGO_HOME/bin` if `CARGO_HOME` is set in its environment. It simulates **⌘C** and passes the clipboard change count to the translation service. If you copy something else while a translation is running, LingoKey preserves the newer clipboard contents.

## Native mode

From the repository directory, run `lingokey` to register **⌘⇧Y** directly. Grant Accessibility permission to the terminal or the executable as prompted. Use one shortcut integration at a time.

## How translation works

LingoKey starts headless Chrome on the first request and closes it after two minutes of inactivity. Hammerspoon displays “Starting Chrome…” whenever a new browser session is needed.

Long selections are split into blocks of up to 5,000 characters at sentence boundaries where possible. If a single sentence exceeds the limit, LingoKey tries to split it between words. Hammerspoon displays the number of source characters translated after each block. LingoKey copies the complete translation only after all blocks succeed.

Selected text is sent to Google Translate. If Google shows a consent screen, LingoKey attempts to reject optional cookies in its headless profile. Changes to the Google Translate page can break result extraction.

## Tests

Run `cargo test --release --locked` for local tests. Run `cargo test --release --locked -- --ignored` for the live test, which sends sample text to Google Translate through Chrome.

## Releases

Prebuilt archives for Apple Silicon and Intel Macs are published on the [GitHub Releases](https://github.com/amarilz/lingokey/releases) page. Extract the archive and install the `lingokey` binary in `~/.cargo/bin`. Keep `config.toml` and `hammerspoon.lua` in the same directory if you use Hammerspoon. For native mode, run the command from the directory containing `config.toml`.

For a new release, edit `VERSION` and run `make sync-version`. Commit `VERSION`, `Cargo.toml`, and `Cargo.lock` together. Check the installed version with `lingokey --version`.

The Release workflow runs on pushes to `main` and can be dispatched manually from `main`. It tests and packages both macOS targets, creates the `v<version>` tag, and publishes the archives with release notes. An already published version is skipped.

Run `make release` to package your Mac's architecture locally in `dist/`. Use `make release-all` to package both architectures when both Rust targets are installed.
