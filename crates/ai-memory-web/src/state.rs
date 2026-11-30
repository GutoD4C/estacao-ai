//! Web router state — the handle a request handler receives.
//!
//! Holds the read-only store pool + the wiki handle. Cheap to clone
//! (everything inside is `Arc`-shaped already), so axum's
//! `State<Arc<WebState>>` extractor stays free of clone-heavy code.

use std::sync::Arc;

use ai_memory_store::ReaderPool;
use ai_memory_wiki::Wiki;

use crate::health::HealthSources;
use crate::recall::Recall;

/// Shared state for every web route. Construct once via
/// [`crate::router`].
#[derive(Clone)]
pub struct WebState {
    pub(crate) station: Arc<std::sync::OnceLock<Arc<crate::estacao::estado::Estacao>>>,
    /// Optional shutdown notifier wired by `serve` so self-updates can stop cleanly.
    pub(crate) shutdown: Arc<std::sync::OnceLock<Arc<tokio::sync::Notify>>>,
    /// Configured LLM providers shared with the autonomous `.lua` kernel.
    pub(crate) llm_providers: Arc<std::sync::OnceLock<ai_memory_llm::LlmProviders>>,
    /// Safe effective startup configuration; absent for unwired embedders.
    pub runtime: Option<crate::features::RuntimeFeatures>,
    /// Read-only SQLite pool — drives FTS5 search, page metadata,
    /// project list aggregates.
    pub reader: ReaderPool,
    /// Wiki handle — reads page bodies from disk.
    pub wiki: Wiki,
    /// Process-lifetime, content-free hook-ingestion counters. `None` keeps
    /// standalone embedders and tests backward-compatible.
    pub ingest_metrics: Option<Arc<ai_memory_core::IngestMetrics>>,
    /// A trusted identity proxy asserts usernames, so the deployment tells
    /// operators apart even with no `users` rows. Root-only pages pass it to
    /// `ReaderPool::distinguishes_operators`, as the `/admin` gate does.
    pub trusted_proxy_identity: bool,
    /// The configured embedder and reranker, so project search runs the same
    /// hybrid ranker as `memory_query`. Empty on a zero-LLM server.
    pub recall: Recall,
    /// Process-side sources for the root-only health page. `None` when the
    /// host did not wire them (the page then says so).
    pub health: Option<Arc<HealthSources>>,
}

impl WebState {
    /// Build a new shared state.
    #[must_use]
    pub fn new(reader: ReaderPool, wiki: Wiki) -> Self {
        Self {
            station: Default::default(),
            shutdown: Default::default(),
            llm_providers: Default::default(),
            runtime: None,
            reader,
            wiki,
            ingest_metrics: None,
            trusted_proxy_identity: false,
            recall: Recall::default(),
            health: None,
        }
    }

    /// Attach a shutdown notifier invoked when the desktop UI triggers a self-update exit.
    pub fn attach_shutdown(&self, notify: Arc<tokio::sync::Notify>) {
        let _ = self.shutdown.set(notify);
    }

    /// Attach configured server LLM providers for the autonomous `.lua` kernel.
    pub fn attach_llm_providers(&self, providers: ai_memory_llm::LlmProviders) {
        let _ = self.llm_providers.set(providers);
    }

    /// Return attached server LLM providers when running inside a full server.
    #[must_use]
    pub fn llm_providers(&self) -> Option<&ai_memory_llm::LlmProviders> {
        self.llm_providers.get()
    }

    /// Signal the hosting HTTP server to drain and exit cleanly.
    pub fn request_shutdown(&self) {
        if let Some(notify) = self.shutdown.get() {
            notify.notify_one();
        }
    }

    /// Attach safe startup switches without retaining raw configuration.
    pub fn with_runtime(mut self, runtime: Option<crate::features::RuntimeFeatures>) -> Self {
        self.runtime = runtime;
        self
    }

    /// Attach the server's shared hook-health counters to a web surface.
    #[must_use]
    pub fn with_ingest_metrics(mut self, metrics: Arc<ai_memory_core::IngestMetrics>) -> Self {
        self.ingest_metrics = Some(metrics);
        self
    }

    /// Record whether a trusted identity proxy is configured.
    #[must_use]
    pub fn with_trusted_proxy_identity(mut self, trusted_proxy_identity: bool) -> Self {
        self.trusted_proxy_identity = trusted_proxy_identity;
        self
    }

    /// Use the server's configured embedder and reranker for search.
    #[must_use]
    pub fn with_recall(mut self, recall: Recall) -> Self {
        self.recall = recall;
        self
    }

    /// Attach the process-side sources the health page reads.
    #[must_use]
    pub fn with_health(mut self, health: Arc<HealthSources>) -> Self {
        self.health = Some(health);
        self
    }
}
