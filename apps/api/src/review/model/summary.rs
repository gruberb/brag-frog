use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::kernel::crypto::UserCrypto;
use crate::kernel::error::AppError;

/// Raw database row with AES-256-GCM encrypted `content` and `prompt_used` BLOBs.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SummaryRow {
    pub id: i64,
    pub phase_id: i64,
    pub section: String,
    pub content: Vec<u8>,
    pub prompt_used: Option<Vec<u8>>,
    pub model_used: Option<String>,
    pub generated_at: String,
    /// `markdown` for legacy rows, `blocknote` once saved from the SPA editor.
    pub content_format: String,
}

impl SummaryRow {
    /// Decrypts content and prompt into a [`Summary`].
    pub fn decrypt(self, crypto: &UserCrypto) -> Result<Summary, AppError> {
        Ok(Summary {
            id: self.id,
            phase_id: self.phase_id,
            section: self.section,
            content: crypto.decrypt(&self.content)?,
            prompt_used: crypto.decrypt_opt(&self.prompt_used)?,
            model_used: self.model_used,
            generated_at: self.generated_at,
            content_format: self.content_format,
        })
    }
}

/// AI-generated self-reflection summary for one review section within a phase.
/// Each phase has at most one summary per section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Summary {
    pub id: i64,
    pub phase_id: i64,
    pub section: String,
    pub content: String,
    pub prompt_used: Option<String>,
    pub model_used: Option<String>,
    pub generated_at: String,
    pub content_format: String,
}

/// A single review section definition loaded from config.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewSection {
    pub slug: String,
    pub title: String,
    pub question: String,
    /// Optional form-style rendering metadata for review platforms with
    /// explicit prompts, bullets, and required-answer placeholders.
    #[serde(default)]
    pub form_question_number: Option<String>,
    #[serde(default)]
    pub form_required: bool,
    #[serde(default)]
    pub form_question: Option<String>,
    #[serde(default)]
    pub form_guidance: Option<String>,
    #[serde(default)]
    pub form_bullets: Vec<String>,
    #[serde(default)]
    pub form_tip: Option<String>,
    #[serde(default)]
    pub form_placeholder: Option<String>,
    /// Markdown outline the editor can start from (headline, status, impact, ...).
    #[serde(default)]
    pub template: Option<String>,
    /// When true, the review UI lets the user pick department goals to
    /// emphasize for this section's AI draft. The field name is retained for
    /// compatibility with existing review_sections.toml overlays.
    #[serde(default)]
    pub focus_priorities: bool,
    #[serde(default)]
    pub focus_priority_help: Option<String>,
    pub prompt: String,
    /// Optional alternate prompt used when CLG level information is available.
    #[serde(default)]
    pub prompt_with_clg: Option<String>,
    /// Extra text appended to the prompt when the user is targeting promotion.
    #[serde(default)]
    pub promotion_addendum: String,
}

/// One organization value that review answers are expected to reflect.
/// Deployments define their own in `custom/review_sections.toml`; the default config has none.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrgValue {
    pub name: String,
    pub statement: String,
    /// Observable behaviors for the value. They give the AI draft concrete hooks to tie
    /// evidence to, instead of claiming the value in general terms.
    #[serde(default)]
    pub practices: Vec<String>,
}

/// Top-level review config loaded from TOML.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewConfig {
    pub review_platform: String,
    #[serde(default)]
    pub values: Vec<OrgValue>,
    pub sections: Vec<ReviewSection>,
}

static REVIEW_CONFIG: OnceLock<ReviewConfig> = OnceLock::new();

/// Loads review sections from the TOML config file. Must be called once at startup.
pub fn load_review_config(path: &str) {
    let content = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("Failed to read review config at {}: {}", path, e));
    let config: ReviewConfig = toml::from_str(&content)
        .unwrap_or_else(|e| panic!("Failed to parse review config at {}: {}", path, e));
    REVIEW_CONFIG
        .set(config)
        .unwrap_or_else(|_| panic!("Review config already loaded"));
}

/// Returns the loaded review configuration.
pub fn review_config() -> &'static ReviewConfig {
    REVIEW_CONFIG
        .get()
        .expect("Review config not loaded. Call load_review_config() at startup.")
}

/// Returns the ReviewSection for a given slug.
pub fn get_section(slug: &str) -> Option<&'static ReviewSection> {
    review_config().sections.iter().find(|s| s.slug == slug)
}

/// The engineer's own notes for one review section, decrypted. AI drafts of the section
/// build on them; they are never part of the section's text.
#[derive(Debug, Clone)]
pub struct ReviewNote {
    pub section: String,
    pub notes: String,
}

/// Raw `review_notes` row with the AES-256-GCM encrypted `notes` BLOB.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ReviewNoteRow {
    pub section: String,
    pub notes: Vec<u8>,
}

impl ReviewNoteRow {
    pub fn decrypt(self, crypto: &UserCrypto) -> Result<ReviewNote, AppError> {
        Ok(ReviewNote {
            section: self.section,
            notes: crypto.decrypt(&self.notes)?,
        })
    }
}
