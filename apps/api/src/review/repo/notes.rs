use sqlx::SqlitePool;

use crate::kernel::crypto::UserCrypto;
use crate::kernel::error::AppError;
use crate::review::model::{ReviewNote, ReviewNoteRow};

impl ReviewNote {
    /// Notes of every section of a phase that has any.
    pub async fn list_for_phase(
        pool: &SqlitePool,
        phase_id: i64,
        crypto: &UserCrypto,
    ) -> Result<Vec<Self>, AppError> {
        let rows = sqlx::query_as::<_, ReviewNoteRow>(
            "SELECT section, notes FROM review_notes WHERE phase_id = ?",
        )
        .bind(phase_id)
        .fetch_all(pool)
        .await?;
        rows.into_iter().map(|r| r.decrypt(crypto)).collect()
    }

    /// Notes of one section, `None` when there are none.
    pub async fn find(
        pool: &SqlitePool,
        phase_id: i64,
        section: &str,
        crypto: &UserCrypto,
    ) -> Result<Option<String>, AppError> {
        let row = sqlx::query_as::<_, ReviewNoteRow>(
            "SELECT section, notes FROM review_notes WHERE phase_id = ? AND section = ?",
        )
        .bind(phase_id)
        .bind(section)
        .fetch_optional(pool)
        .await?;
        row.map(|r| r.decrypt(crypto).map(|n| n.notes)).transpose()
    }

    /// Replaces the notes of a section. Blank notes delete the row, so "no notes" has one
    /// representation and the prompt never gets an empty notes block.
    pub async fn save(
        pool: &SqlitePool,
        phase_id: i64,
        section: &str,
        notes: &str,
        crypto: &UserCrypto,
    ) -> Result<Option<String>, AppError> {
        if notes.trim().is_empty() {
            sqlx::query("DELETE FROM review_notes WHERE phase_id = ? AND section = ?")
                .bind(phase_id)
                .bind(section)
                .execute(pool)
                .await?;
            return Ok(None);
        }
        sqlx::query(
            r#"
            INSERT INTO review_notes (phase_id, section, notes) VALUES (?, ?, ?)
            ON CONFLICT (phase_id, section)
            DO UPDATE SET notes = excluded.notes, updated_at = datetime('now')
            "#,
        )
        .bind(phase_id)
        .bind(section)
        .bind(crypto.encrypt(notes)?)
        .execute(pool)
        .await?;
        Ok(Some(notes.to_string()))
    }
}
