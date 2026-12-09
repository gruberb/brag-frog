-- The engineer's own notes for one review section (goals, key points, rough paragraphs).
-- AI drafts of that section build on them. Kept apart from `summaries` because a section's
-- text is replaced by delete-and-insert on every save, and notes outlive drafts and edits.
-- notes is AES-256-GCM encrypted.
CREATE TABLE IF NOT EXISTS review_notes (
    phase_id INTEGER NOT NULL REFERENCES brag_phases(id) ON DELETE CASCADE,
    section TEXT NOT NULL,
    notes BLOB NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (phase_id, section)
);
