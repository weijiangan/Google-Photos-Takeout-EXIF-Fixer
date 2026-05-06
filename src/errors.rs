/// Errors for the gphotos-takeout-tool
#[derive(thiserror::Error, Debug)]
pub enum AppError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Parse error: {0}")]
    Parse(String),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Invalid argument: {0}")]
    InvalidArg(String),

    #[error("Execution error: {0}")]
    Execution(String),
}

/// Result type alias for the application
pub type Result<T> = std::result::Result<T, AppError>;
