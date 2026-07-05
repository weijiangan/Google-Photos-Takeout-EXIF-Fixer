use std::path::PathBuf;

use clap::Parser;

/// gphotos-takeout-tool: Restore Google Takeout metadata to media files
#[derive(Parser, Debug)]
#[command(name = "gphotos-takeout-tool", version, about)]
pub struct Config {
    /// Path to the Google Takeout directory to process
    #[arg(long)]
    pub input: PathBuf,

    /// Preview mode: show what would be done without writing metadata
    #[arg(long, default_value_t = false)]
    pub dry_run: bool,

    /// Log level (debug, info, warn, error)
    #[arg(long, default_value = "info")]
    pub log: String,

    /// Export matched pairs to a CSV file
    #[arg(long)]
    pub export_csv: Option<PathBuf>,

    /// Export Live Photo pairs to a JSON file (still → video mapping)
    #[arg(long)]
    pub live_photo_json: Option<PathBuf>,

    /// Compare existing EXIF with JSON sidecar values (implies --dry-run)
    #[arg(long, default_value_t = false)]
    pub compare: bool,

    /// When used with --compare, only show files with conflicting values
    /// (existing value differs from what the JSON would write)
    #[arg(long, default_value_t = false)]
    pub conflicts_only: bool,

    /// Only write values that differ from existing EXIF (batch-reads first)
    #[arg(long, default_value_t = false)]
    pub write_diff_only: bool,
}

impl Config {
    /// Validate the configuration
    pub fn validate(&self) -> Result<(), String> {
        if !self.input.exists() {
            return Err(format!(
                "Input directory does not exist: {}",
                self.input.display()
            ));
        }

        match self.log.as_str() {
            "debug" | "info" | "warn" | "error" | "off" => Ok(()),
            other => Err(format!("Invalid log level: {} (expected debug, info, warn, error, or off)", other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_nonexistent_input() {
        let config = Config {
            input: PathBuf::from("/nonexistent/path"),
            dry_run: true,
            log: "info".to_string(),
            export_csv: None,
            live_photo_json: None,
            compare: false,
            conflicts_only: false,
            write_diff_only: false,
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn test_config_valid_input() {
        let config = Config {
            input: std::env::current_dir().unwrap(),
            dry_run: true,
            log: "info".to_string(),
            export_csv: None,
            live_photo_json: None,
            compare: false,
            conflicts_only: false,
            write_diff_only: false,
        };
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_config_invalid_log_level() {
        let config = Config {
            input: std::env::current_dir().unwrap(),
            dry_run: true,
            log: "invalid".to_string(),
            export_csv: None,
            live_photo_json: None,
            compare: false,
            conflicts_only: false,
            write_diff_only: false,
        };
        assert!(config.validate().is_err());
    }
}
