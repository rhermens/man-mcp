use anyhow::{Result, anyhow};
use serde::Serialize;
use tokio::process::Command;

pub struct ManIndex;

#[derive(Debug, Serialize)]
pub struct Binary {
    pub name: String,
    pub description: String,
}

impl ManIndex {
    pub fn new() -> Self {
        Self {}
    }

    pub async fn search(&self, query: String) -> Result<Vec<Binary>> {
        let output = Command::new("man")
            .args(["-S", "1", "-k", &query])
            .output()
            .await?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        if output.status.success() {
            Ok(stdout
                .lines()
                .map(|man| {
                    let mut parts = man.split(" - ");

                    Binary {
                        name: parts
                            .next()
                            .and_then(|x| x.split(',').next())
                            .map(|x| x.rsplit_once('(').map_or(x, |(n, _)| n).trim())
                            .expect("Failed to get name")
                            .to_owned(),
                        description: parts
                            .last()
                            .map(|x| x.trim())
                            .expect("Failed to get description")
                            .to_owned(),
                    }
                })
                .collect())
        } else {
            Err(anyhow!(stderr.to_string()))
        }
    }

    pub async fn describe(&self, name: String) -> Result<String> {
        let output = Command::new("man")
            .args(["--", &name])
            .env("MANWIDTH", "120")
            .env_remove("MAN_KEEP_FORMATTING")
            .output()
            .await?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        if output.status.success() {
            Ok(strip_overstrike(&stdout.to_string()))
        } else {
            Err(anyhow!(stderr.to_string()))
        }
    }
}

impl Default for ManIndex {
    fn default() -> Self {
        Self::new()
    }
}

fn strip_overstrike(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c == '\u{8}' {
            out.pop();
        } else {
            out.push(c);
        }
    }
    out
}
