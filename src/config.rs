use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Config {
    pub source: String,
    pub target: String,
    pub chrome_path: String,
    pub copy_timeout_ms: u64,
    pub translation_timeout_ms: u64,
}

impl Config {
    pub fn load() -> Result<Self> {
        let contents = std::fs::read_to_string("config.toml")
            .context("Could not read config.toml from the working directory")?;
        toml::from_str(&contents).context("Invalid config.toml")
    }
}
