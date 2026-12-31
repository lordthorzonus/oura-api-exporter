pub mod admin;
pub mod app;
pub mod config;
pub mod domain;
pub mod exporters;
pub mod http;
pub mod metrics;
pub mod oura;
pub mod poller;
pub mod state_file;
#[cfg(test)]
mod strategies;
pub mod time_range;

use std::error::Error;

/// Formats an error with all of its sources, for log lines.
pub fn error_chain(error: &dyn Error) -> String {
    let mut parts = vec![error.to_string()];
    let mut source = error.source();
    while let Some(error) = source {
        parts.push(error.to_string());
        source = error.source();
    }
    parts.join(": ")
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    fn rust_files(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .flat_map(|path| {
                if path.is_dir() {
                    rust_files(&path)
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    vec![path]
                } else {
                    Vec::new()
                }
            })
            .collect()
    }

    /// Files under `module` that mention `forbidden`.
    fn mentions(module: &str, forbidden: &str) -> Vec<PathBuf> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join(module);
        rust_files(&dir)
            .into_iter()
            .filter(|path| std::fs::read_to_string(path).unwrap().contains(forbidden))
            .collect()
    }

    /// Data flows oura → domain → exporters; imports point the other way, never forward.
    /// One crate cannot enforce this, so this test does.
    #[test]
    fn imports_follow_the_pipeline() {
        assert_eq!(mentions("oura", "crate::domain"), Vec::<PathBuf>::new());
        assert_eq!(mentions("oura", "crate::exporters"), Vec::<PathBuf>::new());
        assert_eq!(
            mentions("domain", "crate::exporters"),
            Vec::<PathBuf>::new()
        );
    }
}
