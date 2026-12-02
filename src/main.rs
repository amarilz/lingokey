mod clipboard;
mod config;
mod translator;

use anyhow::{bail, Context, Result};
use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
};
use std::io::{self, Write};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use translator::{TranslationEvent, BROWSER_IDLE_TIMEOUT};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::WindowId,
};

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => run_native(),
        [mode] if mode == "--hammerspoon" => {
            tokio::runtime::Runtime::new()?.block_on(run_hammerspoon())
        }
        [mode] if mode == "--version" || mode == "-V" => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => bail!("Usage: lingokey [--hammerspoon | --version]"),
    }
}

async fn run_hammerspoon() -> Result<()> {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let mut translator = translator::Translator::new(config::Config::load()?);
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    writeln!(io::stdout(), "ready")?;
    while let Some(line) = translator
        .wait_for_request(lines.next_line(), BROWSER_IDLE_TIMEOUT)
        .await?
    {
        let result = async {
            let count = line
                .parse::<isize>()
                .context("Invalid clipboard change count")?;
            let text = clipboard::read_selection(count)?;
            translate_selection(&mut translator, &text, count, |event| {
                match event {
                    TranslationEvent::ChromeStarting => writeln!(io::stdout(), "chrome_starting")?,
                    TranslationEvent::ChunkTranslated { number, characters } => {
                        writeln!(io::stdout(), "chunk_translated {number} {characters}")?
                    }
                }
                Ok(())
            })
            .await
        }
        .await;
        match result {
            Ok(()) => writeln!(io::stdout(), "ok")?,
            Err(error) => {
                tracing::warn!(%error, "Translation failed");
                writeln!(io::stdout(), "error")?;
            }
        }
    }
    translator.close_browser().await;
    Ok(())
}

async fn translate_selection(
    translator: &mut translator::Translator,
    text: &str,
    count: isize,
    on_event: impl FnMut(TranslationEvent) -> Result<()>,
) -> Result<()> {
    let translated = translator.translate(text, on_event).await?;
    clipboard::publish(translated, count)
}

fn run_native() -> Result<()> {
    let config = config::Config::load()?;
    let event_loop = EventLoop::<()>::with_user_event().build()?;
    let manager = GlobalHotKeyManager::new()?;
    let hotkey = HotKey::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::KeyY);
    manager.register(hotkey)
        .context("Could not register Cmd+Shift+Y. Close any other app using it, or use --hammerspoon with the project Lua module")?;
    let id = hotkey.id();
    let proxy = event_loop.create_proxy();
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.id == id && event.state == HotKeyState::Released {
            let _ = proxy.send_event(());
        }
    }));
    let runtime = tokio::runtime::Runtime::new()?;
    let (tx, mut rx) = mpsc::channel::<()>(1);
    let busy = Arc::new(AtomicBool::new(false));
    let worker_busy = busy.clone();
    runtime.spawn(async move {
        let copy_timeout = config.copy_timeout_ms;
        let mut translator = translator::Translator::new(config);
        tracing::info!("Ready: Cmd+Shift+Y");
        while translator
            .wait_for_request(rx.recv(), BROWSER_IDLE_TIMEOUT)
            .await
            .is_some()
        {
            let start = Instant::now();
            let result = async {
                // Allow the user to release shortcut modifiers before copying.
                tokio::time::sleep(Duration::from_millis(120)).await;
                let (text, count) = clipboard::capture(copy_timeout).await?;
                translate_selection(&mut translator, &text, count, |event| {
                    match event {
                        TranslationEvent::ChromeStarting => tracing::info!("Starting Chrome"),
                        TranslationEvent::ChunkTranslated { number, characters } => {
                            tracing::info!(number, characters, "Block translated");
                        }
                    }
                    Ok(())
                })
                .await
            }
            .await;
            match result {
                Ok(()) => tracing::info!(
                    ms = start.elapsed().as_millis() as u64,
                    "Translation copied"
                ),
                Err(error) => tracing::warn!(?error, "Translation failed"),
            }
            worker_busy.store(false, Ordering::Release);
        }
        translator.close_browser().await;
    });
    event_loop.set_control_flow(ControlFlow::Wait);
    event_loop.run_app(&mut NativeHotkeyHandler { busy, tx })?;
    Ok(())
}

struct NativeHotkeyHandler {
    busy: Arc<AtomicBool>,
    tx: mpsc::Sender<()>,
}

impl ApplicationHandler<()> for NativeHotkeyHandler {
    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

    fn user_event(&mut self, _: &ActiveEventLoop, _: ()) {
        if !self.busy.swap(true, Ordering::AcqRel) && self.tx.try_send(()).is_err() {
            self.busy.store(false, Ordering::Release);
        }
    }
}
