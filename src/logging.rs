/// Logging infrastructure for gphotos-takeout-tool.
///
/// Initializes `tracing-subscriber` based on the configured log level.

use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

/// Initialize the tracing subscriber based on the given log level.
///
/// Supported levels: `debug`, `info`, `warn`, `error`, `off`.
/// Defaults to `info` if an unknown level is provided.
pub fn init_logging(level: &str) {
    let filter = match level {
        "debug" => EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("debug")),
        "info" => EnvFilter::new("info"),
        "warn" => EnvFilter::new("warn"),
        "error" => EnvFilter::new("error"),
        "off" => EnvFilter::new("off"),
        _ => EnvFilter::new("info"),
    };

    let subscriber = tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(false));

    let _ = subscriber.try_init();
}
