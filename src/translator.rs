use crate::config::Config;
use anyhow::{anyhow, bail, Context, Result};
use chromiumoxide::{error::CdpError, Browser, BrowserConfig, Page};
use futures::StreamExt;
use std::{future::Future, time::Duration};
use unicode_segmentation::UnicodeSegmentation;
use url::Url;

pub const BROWSER_IDLE_TIMEOUT: Duration = Duration::from_secs(120);

const MAX_TRANSLATION_CHARS: usize = 5_000;

fn translation_chunks(text: &str, limit: usize) -> impl Iterator<Item = &str> {
    let mut sentence_ends = text
        .split_sentence_bound_indices()
        .map(|(start, sentence)| start + sentence.trim_end().len())
        .peekable();
    let mut start = 0;
    std::iter::from_fn(move || {
        let remaining = text.get(start..).filter(|text| !text.is_empty())?;
        let content = remaining.trim_start();
        let leading = remaining.len() - content.len();
        let Some((max_end, _)) = content.char_indices().nth(limit) else {
            start = text.len();
            return Some(remaining);
        };

        // Keep whole sentences together. For a sentence longer than the limit,
        // fall back to a word boundary, or split an unusually long word.
        let max_end = max_end + leading;
        let mut sentence_end = None;
        while let Some(end) = sentence_ends.next_if(|&end| end <= start + max_end) {
            if end > start + leading {
                sentence_end = Some(end - start);
            }
        }
        let end = sentence_end
            .or_else(|| {
                remaining[..max_end]
                    .trim_end()
                    .rfind(char::is_whitespace)
                    .filter(|&end| !remaining[..end].trim().is_empty())
            })
            .unwrap_or(max_end);

        start += end;
        Some(&remaining[..end])
    })
}

pub enum TranslationEvent {
    ChromeStarting,
    ChunkTranslated { number: usize, characters: usize },
}

pub struct Translator {
    session: Option<BrowserSession>,
    config: Config,
}

struct BrowserSession {
    browser: Browser,
    page: Page,
}

impl Translator {
    pub fn new(config: Config) -> Self {
        Self {
            session: None,
            config,
        }
    }

    pub async fn wait_for_request<F: Future>(
        &mut self,
        request: F,
        idle_timeout: Duration,
    ) -> F::Output {
        tokio::pin!(request);
        if self.session.is_some() {
            match tokio::time::timeout(idle_timeout, request.as_mut()).await {
                Ok(value) => return value,
                Err(_) => {
                    self.close_browser().await;
                    tracing::info!("Chrome closed after inactivity");
                }
            }
        }
        request.await
    }

    pub async fn close_browser(&mut self) {
        if let Some(session) = self.session.take() {
            session.close().await;
        }
    }

    pub async fn translate(
        &mut self,
        text: &str,
        mut on_event: impl FnMut(TranslationEvent) -> Result<()>,
    ) -> Result<String> {
        if self.session.is_none() {
            on_event(TranslationEvent::ChromeStarting)?;
            self.session = Some(BrowserSession::launch(&self.config).await?);
        }
        let session = self.session.as_ref().unwrap();
        let mut translated = String::new();
        for (index, chunk) in translation_chunks(text, MAX_TRANSLATION_CHARS).enumerate() {
            let content = chunk.trim();
            if content.is_empty() {
                translated.push_str(chunk);
                continue;
            }

            let result = match session.translate(&self.config, content).await {
                Ok(result) => result,
                Err(error) => {
                    self.close_browser().await;
                    return Err(error)
                        .with_context(|| format!("Could not translate part {}", index + 1));
                }
            };
            let leading = chunk.len() - chunk.trim_start().len();
            translated.push_str(&chunk[..leading]);
            translated.push_str(&result);
            translated.push_str(&chunk[leading + content.len()..]);
            on_event(TranslationEvent::ChunkTranslated {
                number: index + 1,
                characters: content.chars().count(),
            })?;
        }
        Ok(translated)
    }
}

impl BrowserSession {
    async fn launch(config: &Config) -> Result<Self> {
        let browser_config = BrowserConfig::builder()
            .chrome_executable(&config.chrome_path)
            .build()
            .map_err(|e| anyhow!("{e}"))?;
        let (browser, mut handler) = Browser::launch(browser_config).await?;
        tokio::spawn(async move {
            while let Some(event) = handler.next().await {
                match event {
                    // Newer Chrome versions can emit CDP messages unknown to this client.
                    Ok(()) | Err(CdpError::Serde(_)) => {}
                    Err(error) => {
                        tracing::warn!(?error, "Browser handler stopped");
                        break;
                    }
                }
            }
        });
        let page = browser.new_page("about:blank").await?;
        Ok(Self { browser, page })
    }

    async fn close(mut self) {
        let graceful = tokio::time::timeout(Duration::from_secs(3), async {
            self.browser.close().await?;
            self.browser.wait().await?;
            Ok::<(), anyhow::Error>(())
        })
        .await;
        if !matches!(graceful, Ok(Ok(()))) {
            if let Some(Err(error)) = self.browser.kill().await {
                tracing::warn!(%error, "Could not stop Chrome");
            }
        }
    }

    async fn translate(&self, config: &Config, text: &str) -> Result<String> {
        let mut url = Url::parse("https://translate.google.com/")?;
        url.query_pairs_mut()
            .append_pair("sl", &config.source)
            .append_pair("tl", &config.target)
            .append_pair("text", text)
            .append_pair("op", "translate")
            .append_pair("hl", "en");
        tokio::time::timeout(Duration::from_millis(config.translation_timeout_ms), async {
            self.page.goto(url.as_str()).await?;
            let host: String = self.page.evaluate("location.hostname").await?.into_value()?;
            if host == "consent.google.com" {
                let rejected: bool = self.page.evaluate(r#"(() => {
                    const reject = Array.from(document.querySelectorAll('button')).find(button =>
                        ['Reject all', 'Alle ablehnen', 'Rifiuta tutto'].includes(button.textContent.trim()));
                    if (!reject) return false;
                    setTimeout(() => reject.click(), 100);
                    return true;
                })()"#).await?.into_value()?;
                if !rejected {
                    bail!("Could not find the button to reject optional Google cookies");
                }
                loop {
                    let current = self.page.url().await?.and_then(|url| Url::parse(&url).ok());
                    if current.as_ref().and_then(Url::host_str) == Some("translate.google.com") {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                self.page.goto(url.as_str()).await?;
                let host: String = self.page.evaluate("location.hostname").await?.into_value()?;
                if host == "consent.google.com" {
                    bail!("Google Translate still requires consent after rejecting optional cookies");
                }
            }
            let mut previous = String::new();
            let mut stable = 0;
            loop {
                // Google Translate DOM selectors are not a public API.
                let value: String = self.page.evaluate(r#"(() => Array.from(document.querySelectorAll('span[jsname="W297wb"]')).map(e => e.innerText).filter(Boolean).join(' ').trim())()"#).await?.into_value()?;
                if !value.is_empty() && value == previous { stable += 1; } else { stable = 0; }
                if stable >= 3 { return Ok::<String, anyhow::Error>(value); }
                previous = value;
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }).await.context("Timed out waiting for Google Translate")?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_at_sentence_boundaries_before_the_limit() {
        let text = "The price is 3.14. Next sentence! Last one?";
        let chunks: Vec<_> = translation_chunks(text, 24).collect();
        assert_eq!(chunks, ["The price is 3.14.", " Next sentence! Last one?"]);
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn moves_the_entire_overflowing_sentence_to_the_next_chunk() {
        let first = format!("{}.", "A".repeat(4_989));
        let second = "This sentence must stay together.";
        let text = format!("{first} {second}");
        assert_eq!(
            translation_chunks(&text, MAX_TRANSLATION_CHARS)
                .map(str::trim)
                .collect::<Vec<_>>(),
            [&first, second]
        );
    }

    #[test]
    fn falls_back_to_words_and_counts_unicode_characters() {
        let text = "Été délicieux";
        assert_eq!(
            translation_chunks(text, 8).collect::<Vec<_>>(),
            ["Été", " délicieu", "x"]
        );
        assert_eq!(
            translation_chunks("ééé", 2).collect::<Vec<_>>(),
            ["éé", "é"]
        );
    }

    #[tokio::test]
    #[ignore = "requires local Chrome and access to Google Translate"]
    async fn translates_english_to_italian_with_live_chrome() -> Result<()> {
        let config = Config {
            source: "en".into(),
            target: "it".into(),
            ..Config::load()?
        };
        let mut translator = Translator::new(config);
        assert!(translator.session.is_none());
        assert_eq!(
            translator
                .translate("good morning", |_| Ok(()))
                .await?
                .to_lowercase(),
            "buongiorno"
        );

        let idle_timeout = Duration::from_millis(50);
        translator
            .wait_for_request(tokio::time::sleep(idle_timeout * 3), idle_timeout)
            .await;
        assert!(translator.session.is_none());
        let text = format!(
            "{}\nGood evening.",
            "This is a test of the translation system. ".repeat(125)
        );
        assert!(text.chars().count() > MAX_TRANSLATION_CHARS);
        let mut completed = Vec::new();
        let result = translator
            .translate(&text, |event| {
                if let TranslationEvent::ChunkTranslated { number, characters } = event {
                    completed.push((number, characters));
                }
                Ok(())
            })
            .await;
        assert!(translator.session.is_some());
        translator.close_browser().await;
        let result = result?.to_lowercase();
        assert_eq!(
            completed,
            translation_chunks(&text, MAX_TRANSLATION_CHARS)
                .enumerate()
                .map(|(index, chunk)| (index + 1, chunk.trim().chars().count()))
                .collect::<Vec<_>>()
        );
        assert!(completed.len() > 1);
        assert!(result.starts_with("questo"), "{result}");
        assert!(result.trim_end().ends_with("buonasera."), "{result}");
        Ok(())
    }
}
