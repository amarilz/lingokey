use anyhow::{anyhow, bail, Result};
use arboard::Clipboard;
use enigo::{
    Direction::{Click, Press, Release},
    Enigo, Key, Keyboard, Settings,
};
use objc2_app_kit::NSPasteboard;
use std::time::{Duration, Instant};

fn change_count() -> isize {
    NSPasteboard::generalPasteboard().changeCount()
}

pub async fn capture(timeout_ms: u64) -> Result<(String, isize)> {
    let mut clipboard = Clipboard::new()?;
    let before = change_count();
    {
        let mut keyboard = Enigo::new(&Settings::default()).map_err(|e| anyhow!("{e:?}"))?;
        keyboard
            .key(Key::Meta, Press)
            .map_err(|e| anyhow!("{e:?}"))?;
        let copy = keyboard.key(Key::Unicode('c'), Click);
        let release = keyboard.key(Key::Meta, Release);
        copy.map_err(|e| anyhow!("{e:?}"))?;
        release.map_err(|e| anyhow!("{e:?}"))?;
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(timeout_ms) {
        let count = change_count();
        if count != before {
            if let Ok(text) = clipboard.get_text() {
                if count == change_count() && !text.trim().is_empty() {
                    return Ok((text, count));
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    bail!("No selected text copied; check Accessibility permissions")
}

pub fn read_selection(expected_count: isize) -> Result<String> {
    let mut clipboard = Clipboard::new()?;
    if change_count() != expected_count {
        bail!("Clipboard changed before translation");
    }
    let text = clipboard.get_text()?;
    if change_count() != expected_count {
        bail!("Clipboard changed while reading selection");
    }
    if text.trim().is_empty() {
        bail!("No selected text copied");
    }
    Ok(text)
}

pub fn publish(text: String, expected_count: isize) -> Result<()> {
    let mut clipboard = Clipboard::new()?;
    if change_count() != expected_count {
        bail!("Clipboard changed during translation; result not written");
    }
    clipboard.set_text(text)?;
    Ok(())
}
