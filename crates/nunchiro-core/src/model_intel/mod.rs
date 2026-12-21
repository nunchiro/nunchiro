//! 3-layer grounded model intelligence and new-model discovery:
//! - Layer 0/1: legal-safe bundled offline baseline (`models.toml` + `baseline.rs`)
//! - Layer 1.5: explicit on-demand OpenRouter metadata ingest (`openrouter.rs`)
//! - Layer 2: on-demand Model Scout discovery, 3-line comparison, and 1-click adoption (`scout.rs`)
//! - Layer 3: passive local workspace empirical scoreboard (`stats.rs`)
pub mod baseline;
pub mod openrouter;
pub mod scout;
pub mod stats;

/// Plain safe model identifier (no flags, whitespace, or control characters).
pub fn valid_model_id(model: &str) -> bool {
    let trimmed = model.trim();
    !trimmed.is_empty()
        && trimmed == model
        && trimmed.len() <= 128
        && trimmed.starts_with(|c: char| c.is_ascii_alphanumeric())
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/[]-".contains(c))
}
