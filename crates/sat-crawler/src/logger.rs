pub struct Logger;

impl Logger {
    pub fn new() -> Self {
        Self
    }

    pub fn info(&self, message: &str) {
        tracing::info!("{message}");
    }

    pub fn error(&self, message: &str) {
        tracing::error!("{message}");
    }
}
