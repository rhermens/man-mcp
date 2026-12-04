use fastembed::{Embedding, EmbeddingModel, TextEmbedding, TextInitOptions};
use futures::StreamExt;
use indicatif::ProgressBar;
use qdrant_client::{
    Payload, Qdrant, QdrantError,
    qdrant::{
        CreateCollectionBuilder, PointStruct, QueryPointsBuilder, ScoredPoint, UpsertPointsBuilder,
        VectorParamsBuilder,
    },
};
use serde::Serialize;
use std::{io, sync::Mutex};
use tokio::process::Command;
use uuid::Uuid;

const TEXT_EMBEDDING_MODEL: EmbeddingModel = EmbeddingModel::EmbeddingGemma300MQ;
const DB_COLLECTION: &str = "man";

pub struct ManIndex {
    db: Qdrant,
    text_embedding_model: Mutex<TextEmbedding>,
}

#[derive(Debug, Serialize)]
pub struct Binary {
    pub name: String,
    pub description: String,
    pub man: Option<String>,

    #[serde(skip)]
    pub embedding: Option<Embedding>,
}

impl Binary {
    pub async fn load_man(&mut self) {
        let output = Command::new("man")
            .args([&self.name])
            .env("MANWIDTH", "80")
            .output()
            .await
            .expect("Error querying man");

        if output.status.success() {
            self.man = Some(strip_overstrike(&String::from_utf8_lossy(&output.stdout)));
        }
    }

    /// Text to embed. Leads with the `man -k` description, because embedding truncates
    /// at `max_length` tokens.
    fn document(&self) -> String {
        let body = self
            .man
            .as_deref()
            .unwrap_or_default()
            .lines()
            .skip(1) // Page header, e.g. "LS(1)  General Commands Manual  LS(1)"
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join("\n");

        format!(
            "title: {} | text: {} - {}\n{}",
            self.name, self.name, self.description, body
        )
    }
}

impl ManIndex {
    pub fn new() -> Self {
        let db = Qdrant::from_url("http://localhost:6334")
            .build()
            .expect("Failed to build client");

        // Absolute path, so the model cache doesn't depend on the working directory.
        let cache_dir = dirs::cache_dir()
            .expect("Failed to find user cache directory")
            .join("man-mcp");

        let text_embedding_model = TextEmbedding::try_new(
            TextInitOptions::new(TEXT_EMBEDDING_MODEL).with_cache_dir(cache_dir),
        )
        .expect("Failed to load embedding model");

        Self {
            db,
            text_embedding_model: Mutex::new(text_embedding_model),
        }
    }

    pub async fn setup_collection(&self) {
        let _ = self
            .db
            .create_collection(
                CreateCollectionBuilder::new(DB_COLLECTION).vectors_config(
                    VectorParamsBuilder::new(
                        TextEmbedding::get_model_info(&TEXT_EMBEDDING_MODEL)
                            .expect("Failed to get model info")
                            .dim
                            .try_into()
                            .unwrap(),
                        qdrant_client::qdrant::Distance::Cosine,
                    ),
                ),
            )
            .await
            .expect("Failed to setup db");
    }

    pub async fn search(&self, query: String) -> Result<Vec<ScoredPoint>, QdrantError> {
        // EmbeddingGemma retrieval prompt; documents use "title: … | text: …" (see Binary::document).
        let query = format!("task: search result | query: {query}");
        // The guard is a temporary, so the lock is released before the `.await` below.
        let query = self
            .text_embedding_model
            .lock()
            .expect("Embedding model lock poisoned")
            .embed([&query], None)
            .expect("Failed to create embedding for query")
            .remove(0);
        let response = self
            .db
            .query(
                QueryPointsBuilder::new(DB_COLLECTION)
                    .query(query)
                    .limit(4)
                    .with_payload(true),
            )
            .await;
        response.map(|r| r.result)
    }

    pub async fn describe(&self, name: String) -> Result<String, std::io::Error> {
        let output = Command::new("man")
            .args(["--", &name])
            .env("MANWIDTH", "120")
            .env_remove("MAN_KEEP_FORMATTING")
            .output()
            .await?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        if output.status.success() {
            Ok(stdout.to_string())
        } else {
            Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                stderr.to_string(),
            ))
        }
    }

    pub async fn index(&mut self) {
        let mut binaries = self.list_binaries().await;
        binaries.sort_by(|x, b| x.name.cmp(&b.name));
        binaries.dedup_by_key(|x| x.name.to_owned());
        self.load_mans(&mut binaries).await;
        binaries.retain(|x| x.man.is_some());
        self.create_embeddings(&mut binaries);

        self.db
            .upsert_points(UpsertPointsBuilder::new(
                DB_COLLECTION,
                binaries
                    .into_iter()
                    .map(|bin| {
                        let payload = Payload::try_from(
                            serde_json::to_value(&bin).expect("Failed to serialize binary"),
                        )
                        .expect("Failed to create payload");

                        PointStruct::new(
                            Uuid::new_v5(&Uuid::NAMESPACE_OID, bin.name.as_bytes()).to_string(),
                            bin.embedding.expect("No embedding"),
                            payload,
                        )
                    })
                    .collect::<Vec<PointStruct>>(),
            ))
            .await
            .expect("Failed to upsert points");
    }

    fn create_embeddings(&mut self, binaries: &mut Vec<Binary>) {
        let pb = ProgressBar::new(
            binaries
                .len()
                .try_into()
                .expect("Failed to load progress bar"),
        )
        .with_prefix("Embedding..");

        for chunk in binaries.chunks_mut(32) {
            let docs: Vec<String> = chunk.iter().map(Binary::document).collect();

            let embeddings = self
                .text_embedding_model
                .get_mut()
                .expect("Embedding model lock poisoned")
                .embed(&docs, Some(16))
                .expect("Failed to embed");

            for (bin, emb) in chunk.iter_mut().zip(embeddings) {
                bin.embedding = Some(emb);
            }
            pb.inc(chunk.len() as u64);
        }
    }

    async fn load_mans(&self, binaries: &mut Vec<Binary>) {
        let pb = ProgressBar::new(
            binaries
                .len()
                .try_into()
                .expect("Failed to load progress bar"),
        )
        .with_prefix("Reading mans..");

        let _: Vec<_> = pb
            .wrap_stream(
                futures::stream::iter(binaries.iter_mut())
                    .map(Binary::load_man)
                    .buffered(16),
            )
            .collect()
            .await;
    }

    pub async fn list_binaries(&self) -> Vec<Binary> {
        let output = Command::new("man")
            .args(["-k", ".", "--sections", "1"])
            .output()
            .await
            .expect("Error querying man");

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);

        if output.status.success() {
            stdout
                .lines()
                .map(|man| {
                    let mut parts = man.split(" - ");

                    Binary {
                        name: parts
                            .next()
                            // "git(1), git-foo(1)" lists several names; keep the first.
                            .and_then(|x| x.split(',').next())
                            .map(|x| x.rsplit_once('(').map_or(x, |(n, _)| n).trim())
                            .expect("Failed to get name")
                            .to_owned(),
                        description: parts
                            .last()
                            .map(|x| x.trim())
                            .expect("Failed to get description")
                            .to_owned(),
                        man: None,
                        embedding: None,
                    }
                })
                .collect()
        } else {
            eprintln!("{stderr}");
            panic!("Error reading man");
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
