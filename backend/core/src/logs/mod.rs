mod layer;
mod terminal;
mod writer;

pub use layer::LogLayer;
pub use writer::{LogWriter, WriterHandle};

const QUEUE_CAPACITY: usize = 10_000;

pub fn install(terminal: tracing_subscriber::EnvFilter) -> LogWriter {
    use tracing_subscriber::{Layer, layer::SubscriberExt};
    let (layer, writer) = channel(QUEUE_CAPACITY);
    let ansi = std::io::IsTerminal::is_terminal(&std::io::stdout());
    let subscriber = tracing_subscriber::registry()
        .with(terminal::layer(std::io::stdout, ansi).with_filter(terminal))
        .with(layer.filtered());
    tracing::subscriber::set_global_default(subscriber).expect("subscriber installed once");
    writer
}

pub fn channel(capacity: usize) -> (LogLayer, LogWriter) {
    let (tx, rx) = tokio::sync::mpsc::channel(capacity);
    let dropped = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    (
        LogLayer {
            tx,
            dropped: dropped.clone(),
        },
        LogWriter { rx, dropped },
    )
}

pub const RETENTION_DAYS: i32 = 90;

pub fn error_chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut out = e.to_string();
    let mut cur = e.source();
    while let Some(c) = cur {
        let msg = c.to_string();
        if !out.ends_with(&msg) {
            out.push_str(": ");
            out.push_str(&msg);
        }
        cur = c.source();
    }
    out
}

#[derive(Debug, Clone)]
pub struct LogLine {
    pub at: chrono::DateTime<chrono::Utc>,
    pub level: &'static str,
    pub target: String,
    pub message: String,
    pub fields: serde_json::Value,
}

pub fn capture(capacity: usize) -> (tracing::subscriber::DefaultGuard, LogWriter) {
    use tracing_subscriber::layer::SubscriberExt;
    static KEEP: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    KEEP.get_or_init(|| tracing::Dispatch::new(Sometimes));
    let (layer, writer) = channel(capacity);
    let guard =
        tracing::subscriber::set_default(tracing_subscriber::registry().with(layer.filtered()));
    (guard, writer)
}

struct Sometimes;

impl tracing::Subscriber for Sometimes {
    fn register_callsite(
        &self,
        _: &'static tracing::Metadata<'static>,
    ) -> tracing::subscriber::Interest {
        tracing::subscriber::Interest::sometimes()
    }
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        false
    }
    fn max_level_hint(&self) -> Option<tracing::level_filters::LevelFilter> {
        None
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, _: &tracing::Event<'_>) {}
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("outer failed")]
    struct Outer(#[source] Inner);

    #[derive(Debug, thiserror::Error)]
    #[error("inner timed out")]
    struct Inner;

    #[test]
    fn error_chain_joins_every_cause() {
        assert_eq!(error_chain(&Outer(Inner)), "outer failed: inner timed out");
    }

    #[test]
    fn error_chain_of_a_leaf_is_its_message() {
        assert_eq!(error_chain(&Inner), "inner timed out");
    }
}
