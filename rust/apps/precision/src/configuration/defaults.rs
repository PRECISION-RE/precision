use super::log_level::LogLevel;

/// Built-in logging includes failures and warnings.
pub(super) const fn log_level() -> LogLevel {
    LogLevel::Warn
}

#[cfg(test)]
mod tests {
    use super::LogLevel;

    #[test]
    fn built_in_logging_includes_failures_and_warnings() {
        assert_eq!(
            LogLevel::default().filter(),
            tracing_subscriber::filter::LevelFilter::WARN
        );
    }
}
