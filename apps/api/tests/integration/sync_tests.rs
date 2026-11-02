use super::common;

use async_trait::async_trait;
use chrono::NaiveDate;

use brag_frog::integrations::model::{IntegrationConfig, SyncLog};
use brag_frog::integrations::{ConnectionStatus, SyncService, SyncedEntry};
use brag_frog::kernel::crypto::Crypto;
use brag_frog::kernel::error::AppError;
use brag_frog::worklog::model::BragEntry;

/// Mock sync service that returns a configurable list of entries.
struct MockSyncService {
    entries: Vec<SyncedEntry>,
}

impl MockSyncService {
    fn new(entries: Vec<SyncedEntry>) -> Box<Self> {
        Box::new(Self { entries })
    }
}

#[async_trait]
impl SyncService for MockSyncService {
    async fn sync(
        &self,
        _client: &reqwest::Client,
        _token: &str,
        _config: &serde_json::Value,
        _start_date: NaiveDate,
        _end_date: NaiveDate,
    ) -> Result<Vec<SyncedEntry>, AppError> {
        Ok(self.entries.clone())
    }

    async fn test_connection(
        &self,
        _client: &reqwest::Client,
        _token: &str,
        _config: &serde_json::Value,
    ) -> Result<ConnectionStatus, AppError> {
        Ok(ConnectionStatus {
            connected: true,
            username: Some("mock-user".to_string()),
            error: None,
        })
    }
}

/// Mock sync service that always returns an error.
struct FailingSyncService {
    error_msg: String,
}

#[async_trait]
impl SyncService for FailingSyncService {
    async fn sync(
        &self,
        _client: &reqwest::Client,
        _token: &str,
        _config: &serde_json::Value,
        _start_date: NaiveDate,
        _end_date: NaiveDate,
    ) -> Result<Vec<SyncedEntry>, AppError> {
        Err(AppError::Internal(self.error_msg.clone()))
    }

    async fn test_connection(
        &self,
        _client: &reqwest::Client,
        _token: &str,
        _config: &serde_json::Value,
    ) -> Result<ConnectionStatus, AppError> {
        Ok(ConnectionStatus {
            connected: false,
            username: None,
            error: Some(self.error_msg.clone()),
        })
    }
}

fn make_entry(
    source_id: &str,
    title: &str,
    entry_type: &'static str,
    occurred_at: &str,
) -> SyncedEntry {
    SyncedEntry {
        source: "github",
        source_id: source_id.to_string(),
        source_url: Some(format!("https://github.com/test/{}", source_id)),
        title: title.to_string(),
        description: None,
        entry_type,
        status: None,
        repository: Some("test-repo".to_string()),
        occurred_at: occurred_at.to_string(),
        meeting_role: None,
        recurring_group: None,
        start_time: None,
        end_time: None,
        collaborators: None,
        refresh_only: false,
    }
}

/// Set up a user + phase + integration, returning (pool, crypto, user_id, phase_id).
async fn setup_sync_test() -> (sqlx::SqlitePool, Crypto, i64, i64) {
    let pool = common::test_pool().await;
    let crypto = common::test_crypto();
    let user_id = common::create_test_user(&pool).await;
    let phase_id = common::create_test_phase(&pool, user_id).await;

    // Create an enabled integration with an encrypted token
    let user_crypto = crypto.for_user(user_id).unwrap();
    let encrypted_token = user_crypto.encrypt("fake-token-12345").unwrap();
    IntegrationConfig::upsert(&pool, user_id, "github", true, Some(&encrypted_token), None)
        .await
        .unwrap();

    (pool, crypto, user_id, phase_id)
}

// ── Basic sync ──

#[tokio::test]
async fn test_sync_creates_entries() {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();

    let mock = MockSyncService::new(vec![
        make_entry("gh-1", "Fix login bug", "pr_authored", "2025-03-10"),
        make_entry("gh-2", "Add tests", "pr_authored", "2025-03-11"),
        make_entry("gh-3", "Review docs", "pr_reviewed", "2025-03-12"),
    ]);

    let result = brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock,
    )
    .await
    .unwrap();

    assert_eq!(result.log.entries_created, 3);
    assert_eq!(result.log.entries_fetched, 3);
    assert_eq!(result.log.status, "success");

    // Verify entries in DB
    let user_crypto = crypto.for_user(user_id).unwrap();
    let entries = BragEntry::list_for_phase(&pool, phase_id, &user_crypto)
        .await
        .unwrap();
    assert_eq!(entries.len(), 3);
}

#[tokio::test]
async fn test_sync_empty_result() {
    let (pool, crypto, user_id, _phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();

    let mock = MockSyncService::new(vec![]);
    let result = brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock,
    )
    .await
    .unwrap();

    assert_eq!(result.log.entries_created, 0);
    assert_eq!(result.log.entries_fetched, 0);
    assert_eq!(result.log.status, "success");
}

#[tokio::test]
async fn test_sync_creates_correct_week() {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();

    // 2025-03-10 is a Monday, ISO week 11
    let mock = MockSyncService::new(vec![make_entry(
        "gh-week",
        "Week test",
        "pr_authored",
        "2025-03-12",
    )]);

    brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock,
    )
    .await
    .unwrap();

    // Check that a week was created for ISO week 11
    let weeks = brag_frog::cycle::model::Week::list_for_phase(&pool, phase_id)
        .await
        .unwrap();
    assert!(!weeks.is_empty());
    let week = weeks.iter().find(|w| w.iso_week == 11 && w.year == 2025);
    assert!(week.is_some(), "Should create week 11 of 2025");
}

// ── Upsert/dedup ──

#[tokio::test]
async fn test_sync_upserts_on_duplicate_source_id() {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();

    // First sync
    let mock1 = MockSyncService::new(vec![make_entry(
        "gh-dup",
        "Original Title",
        "pr_authored",
        "2025-03-10",
    )]);
    brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock1,
    )
    .await
    .unwrap();

    // Second sync with updated title
    let mock2 = MockSyncService::new(vec![make_entry(
        "gh-dup",
        "Updated Title",
        "pr_authored",
        "2025-03-10",
    )]);
    let result2 = brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock2,
    )
    .await
    .unwrap();

    // Should be updated, not created
    assert_eq!(result2.log.entries_created, 0);
    assert_eq!(result2.log.entries_updated, 1);

    // Only 1 entry in DB with updated title
    let user_crypto = crypto.for_user(user_id).unwrap();
    let entries = BragEntry::list_for_phase(&pool, phase_id, &user_crypto)
        .await
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].title, "Updated Title");
}

#[tokio::test]
async fn test_sync_preserves_user_priority() {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();

    // First sync
    let mock1 = MockSyncService::new(vec![make_entry(
        "gh-pri",
        "PR with priority",
        "pr_authored",
        "2025-03-10",
    )]);
    brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock1,
    )
    .await
    .unwrap();

    // Manually assign a priority
    let user_crypto = crypto.for_user(user_id).unwrap();
    let priority =
        common::create_test_priority(&pool, phase_id, user_id, "My Priority", None, &user_crypto)
            .await;
    let entry = BragEntry::find_by_source(&pool, "github", "gh-pri", user_id, &user_crypto)
        .await
        .unwrap()
        .unwrap();
    sqlx::query("UPDATE brag_entries SET priority_id = ? WHERE id = ?")
        .bind(priority.id)
        .bind(entry.id)
        .execute(&pool)
        .await
        .unwrap();

    // Re-sync
    let mock2 = MockSyncService::new(vec![make_entry(
        "gh-pri",
        "PR with priority updated",
        "pr_authored",
        "2025-03-10",
    )]);
    brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock2,
    )
    .await
    .unwrap();

    // priority_id should be preserved
    let found = BragEntry::find_by_id(&pool, entry.id, user_id, &user_crypto)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        found.priority_id,
        Some(priority.id),
        "priority_id should be preserved"
    );
}

// ── Entry types ──

#[tokio::test]
async fn test_sync_meeting_type() {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();

    let mock = MockSyncService::new(vec![SyncedEntry {
        source: "google_calendar",
        source_id: "cal-1".to_string(),
        source_url: None,
        title: "Team Standup".to_string(),
        description: None,
        entry_type: "meeting",
        status: None,
        repository: None,
        occurred_at: "2025-03-10".to_string(),
        meeting_role: None,
        recurring_group: None,
        start_time: None,
        end_time: None,
        collaborators: None,
        refresh_only: false,
    }]);

    // Need google_calendar integration instead
    let user_crypto = crypto.for_user(user_id).unwrap();
    let encrypted_token = user_crypto.encrypt("fake-cal-token").unwrap();
    IntegrationConfig::upsert(
        &pool,
        user_id,
        "google_calendar",
        true,
        Some(&encrypted_token),
        None,
    )
    .await
    .unwrap();

    brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "google_calendar",
        mock,
    )
    .await
    .unwrap();

    let entries = BragEntry::list_for_phase(&pool, phase_id, &user_crypto)
        .await
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].entry_type, "meeting");
}

#[tokio::test]
async fn test_sync_drive_types() {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();

    let user_crypto = crypto.for_user(user_id).unwrap();
    let encrypted_token = user_crypto.encrypt("fake-drive-token").unwrap();
    IntegrationConfig::upsert(
        &pool,
        user_id,
        "google_drive",
        true,
        Some(&encrypted_token),
        None,
    )
    .await
    .unwrap();

    let mock = MockSyncService::new(vec![
        SyncedEntry {
            source: "google_drive",
            source_id: "drive:abc:created:2025-03-10".to_string(),
            source_url: None,
            title: "Design Doc".to_string(),
            description: None,
            entry_type: "drive_created",
            status: None,
            repository: None,
            occurred_at: "2025-03-10".to_string(),
            meeting_role: None,
            recurring_group: None,
            start_time: None,
            end_time: None,
            collaborators: None,
            refresh_only: false,
        },
        SyncedEntry {
            source: "google_drive",
            source_id: "drive:def:edited:2025-03-11".to_string(),
            source_url: None,
            title: "Spec Update".to_string(),
            description: None,
            entry_type: "drive_edited",
            status: None,
            repository: None,
            occurred_at: "2025-03-11".to_string(),
            meeting_role: None,
            recurring_group: None,
            start_time: None,
            end_time: None,
            collaborators: None,
            refresh_only: false,
        },
    ]);

    brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "google_drive",
        mock,
    )
    .await
    .unwrap();

    let entries = BragEntry::list_for_phase(&pool, phase_id, &user_crypto)
        .await
        .unwrap();
    assert_eq!(entries.len(), 2);
    let types: Vec<&str> = entries.iter().map(|e| e.entry_type.as_str()).collect();
    assert!(types.contains(&"drive_created"));
    assert!(types.contains(&"drive_edited"));
}

// ── SyncLog ──

#[tokio::test]
async fn test_sync_log_recorded() {
    let (pool, crypto, user_id, _phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();

    let mock = MockSyncService::new(vec![
        make_entry("gh-log-1", "Entry 1", "pr_authored", "2025-03-10"),
        make_entry("gh-log-2", "Entry 2", "pr_authored", "2025-03-11"),
    ]);

    brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock,
    )
    .await
    .unwrap();

    let logs = SyncLog::recent_for_user(&pool, user_id, 10).await.unwrap();
    assert!(!logs.is_empty());
    let log = &logs[0];
    assert_eq!(log.service, "github");
    assert_eq!(log.status, "success");
    assert_eq!(log.entries_created, 2);
    assert_eq!(log.entries_fetched, 2);
}

#[tokio::test]
async fn test_sync_log_records_error() {
    let (pool, crypto, user_id, _phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();

    let mock: Box<dyn SyncService> = Box::new(FailingSyncService {
        error_msg: "API rate limited".to_string(),
    });

    let result = brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock,
    )
    .await;

    assert!(result.is_err());

    let logs = SyncLog::recent_for_user(&pool, user_id, 10).await.unwrap();
    assert!(!logs.is_empty());
    let log = &logs[0];
    assert_eq!(log.status, "error");
    assert!(
        log.error_message
            .as_deref()
            .unwrap()
            .contains("API rate limited")
    );
}

// ── Integration config ──

#[tokio::test]
async fn test_sync_requires_enabled_integration() {
    let pool = common::test_pool().await;
    let crypto = common::test_crypto();
    let user_id = common::create_test_user(&pool).await;
    let _phase_id = common::create_test_phase(&pool, user_id).await;
    let http_client = reqwest::Client::new();

    // No integration configured at all
    let mock = MockSyncService::new(vec![]);
    let result = brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock,
    )
    .await;

    assert!(result.is_err());
    let err = match result {
        Err(e) => format!("{}", e),
        Ok(_) => panic!("Expected error"),
    };
    assert!(err.contains("not configured") || err.contains("Not found"));
}

#[tokio::test]
async fn test_sync_rejects_disabled_integration() {
    let pool = common::test_pool().await;
    let crypto = common::test_crypto();
    let user_id = common::create_test_user(&pool).await;
    let _phase_id = common::create_test_phase(&pool, user_id).await;
    let http_client = reqwest::Client::new();

    // Create a disabled integration
    let user_crypto = crypto.for_user(user_id).unwrap();
    let encrypted_token = user_crypto.encrypt("some-token").unwrap();
    IntegrationConfig::upsert(
        &pool,
        user_id,
        "github",
        false,
        Some(&encrypted_token),
        None,
    )
    .await
    .unwrap();

    let mock = MockSyncService::new(vec![]);
    let result = brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock,
    )
    .await;

    assert!(result.is_err());
    let err = match result {
        Err(e) => format!("{}", e),
        Ok(_) => panic!("Expected error"),
    };
    assert!(err.contains("not enabled"));
}

#[tokio::test]
async fn test_sync_with_configured_integration() {
    let (pool, crypto, user_id, _phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();

    let mock = MockSyncService::new(vec![make_entry(
        "gh-cfg",
        "Configured sync",
        "pr_authored",
        "2025-03-10",
    )]);

    let result = brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        mock,
    )
    .await;

    assert!(result.is_ok());
    assert_eq!(result.unwrap().log.entries_created, 1);
}

// ── Pending review requests ──

#[tokio::test]
async fn test_sync_replaces_pending_review_requests() {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();
    let run = |entries| {
        brag_frog::integrations::run_sync_with_service(
            &pool,
            &crypto,
            &http_client,
            user_id,
            "github",
            MockSyncService::new(entries),
        )
    };

    run(vec![
        make_entry(
            "gh-1",
            "Reviewed later",
            "pr_review_requested",
            "2025-03-10",
        ),
        make_entry(
            "gh-2",
            "Request withdrawn",
            "pr_review_requested",
            "2025-03-10",
        ),
        make_entry("gh-3", "My PR", "pr_authored", "2025-03-10"),
    ])
    .await
    .unwrap();

    // gh-1 got reviewed, gh-2 is no longer requested, gh-3 is simply outside this fetch.
    let result = run(vec![make_entry(
        "gh-1",
        "Reviewed later",
        "pr_reviewed",
        "2025-03-11",
    )])
    .await
    .unwrap();
    assert_eq!(result.log.entries_deleted, 1);

    let user_crypto = crypto.for_user(user_id).unwrap();
    let mut left: Vec<(String, String)> = BragEntry::list_for_phase(&pool, phase_id, &user_crypto)
        .await
        .unwrap()
        .into_iter()
        .map(|e| (e.source_id.unwrap(), e.entry_type))
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            ("gh-1".into(), "pr_reviewed".into()),
            ("gh-3".into(), "pr_authored".into())
        ]
    );
}

#[tokio::test]
async fn test_failed_sync_keeps_pending_review_requests() {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();
    brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        MockSyncService::new(vec![make_entry(
            "gh-1",
            "Please review",
            "pr_review_requested",
            "2025-03-10",
        )]),
    )
    .await
    .unwrap();

    let failing = Box::new(FailingSyncService {
        error_msg: "GitHub down".into(),
    });
    let _ = brag_frog::integrations::run_sync_with_service(
        &pool,
        &crypto,
        &http_client,
        user_id,
        "github",
        failing,
    )
    .await;

    let user_crypto = crypto.for_user(user_id).unwrap();
    let entries = BragEntry::list_for_phase(&pool, phase_id, &user_crypto)
        .await
        .unwrap();
    assert_eq!(entries.len(), 1);
}

// ── Refresh-only items ──

#[tokio::test]
async fn test_refresh_only_updates_existing_rows_and_creates_nothing() {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();
    let ticket = |id: &str, status: &str, refresh_only| SyncedEntry {
        status: Some(status.to_string()),
        refresh_only,
        ..make_entry(id, id, "jira_story", "2025-03-10")
    };
    let run = |entries| {
        brag_frog::integrations::run_sync_with_service(
            &pool,
            &crypto,
            &http_client,
            user_id,
            "github",
            MockSyncService::new(entries),
        )
    };

    run(vec![ticket("A-1", "In Progress", false)])
        .await
        .unwrap();
    // A-1 moved to Done, which the settings exclude; A-2 was never imported.
    let result = run(vec![
        ticket("A-1", "Done", true),
        ticket("A-2", "Done", true),
    ])
    .await
    .unwrap();
    assert_eq!(result.synced_source_ids.get("github"), None);

    let user_crypto = crypto.for_user(user_id).unwrap();
    let entries = BragEntry::list_for_phase(&pool, phase_id, &user_crypto)
        .await
        .unwrap();
    let rows: Vec<_> = entries
        .iter()
        .map(|e| {
            (
                e.source_id.as_deref().unwrap(),
                e.status.as_deref().unwrap(),
            )
        })
        .collect();
    assert_eq!(rows, [("A-1", "Done")]);
}

// ── Write avoidance ──

#[tokio::test]
async fn test_resync_skips_unchanged_entries_and_writes_changed_ones() {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let http_client = reqwest::Client::new();
    let run = |entries| {
        brag_frog::integrations::run_sync_with_service(
            &pool,
            &crypto,
            &http_client,
            user_id,
            "github",
            MockSyncService::new(entries),
        )
    };
    let stamp = |id: &'static str| {
        sqlx::query_scalar::<_, String>("SELECT updated_at FROM brag_entries WHERE source_id = ?")
            .bind(id)
            .fetch_one(&pool)
    };

    run(vec![
        make_entry("gh-1", "Same", "pr_authored", "2025-03-10"),
        make_entry("gh-2", "Moves", "pr_authored", "2025-03-10"),
    ])
    .await
    .unwrap();
    sqlx::query("UPDATE brag_entries SET updated_at = 'before'")
        .execute(&pool)
        .await
        .unwrap();

    let result = run(vec![
        make_entry("gh-1", "Same", "pr_authored", "2025-03-10"),
        make_entry("gh-2", "Moves", "pr_authored", "2025-03-17"),
    ])
    .await
    .unwrap();

    assert_eq!(result.log.entries_created, 0);
    assert_eq!(result.log.entries_updated, 1);
    assert_eq!(
        stamp("gh-1").await.unwrap(),
        "before",
        "unchanged entry was rewritten"
    );
    assert_ne!(stamp("gh-2").await.unwrap(), "before");
    let user_crypto = crypto.for_user(user_id).unwrap();
    let moved = BragEntry::find_by_source(&pool, "github", "gh-2", user_id, &user_crypto)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(moved.occurred_at, "2025-03-17");
    assert_eq!(
        BragEntry::list_for_phase(&pool, phase_id, &user_crypto)
            .await
            .unwrap()
            .len(),
        2
    );
}

// ── Calendar: pruning and logbook exclusion ──

/// Calendar-like mock: reports a prune window, so unreturned rows inside it are deleted.
struct PruningSyncService {
    entries: Vec<SyncedEntry>,
}

#[async_trait]
impl SyncService for PruningSyncService {
    async fn sync(
        &self,
        _client: &reqwest::Client,
        _token: &str,
        _config: &serde_json::Value,
        _start_date: NaiveDate,
        _end_date: NaiveDate,
    ) -> Result<Vec<SyncedEntry>, AppError> {
        Ok(self.entries.clone())
    }

    fn prune_window(&self, start: NaiveDate, end: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
        Some((start, end))
    }

    async fn test_connection(
        &self,
        _client: &reqwest::Client,
        _token: &str,
        _config: &serde_json::Value,
    ) -> Result<ConnectionStatus, AppError> {
        unreachable!()
    }
}

fn meeting(source_id: &str, occurred_at: &str) -> SyncedEntry {
    SyncedEntry {
        source: "google_calendar",
        entry_type: "meeting",
        repository: None,
        source_url: None,
        ..make_entry(source_id, source_id, "meeting", occurred_at)
    }
}

async fn setup_calendar(config_json: Option<&str>) -> (sqlx::SqlitePool, Crypto, i64, i64) {
    let (pool, crypto, user_id, phase_id) = setup_sync_test().await;
    let token = crypto.for_user(user_id).unwrap().encrypt("t").unwrap();
    IntegrationConfig::upsert(
        &pool,
        user_id,
        "google_calendar",
        true,
        Some(&token),
        config_json,
    )
    .await
    .unwrap();
    (pool, crypto, user_id, phase_id)
}

async fn sync_calendar(
    pool: &sqlx::SqlitePool,
    crypto: &Crypto,
    user_id: i64,
    entries: Vec<SyncedEntry>,
) {
    brag_frog::integrations::run_sync_with_service(
        pool,
        crypto,
        &reqwest::Client::new(),
        user_id,
        "google_calendar",
        Box::new(PruningSyncService { entries }),
    )
    .await
    .unwrap();
}

async fn calendar_ids(
    pool: &sqlx::SqlitePool,
    phase_id: i64,
    crypto: &Crypto,
    user_id: i64,
) -> Vec<String> {
    let user_crypto = crypto.for_user(user_id).unwrap();
    BragEntry::list_calendar_meetings_in_range(
        pool,
        phase_id,
        "2025-01-01",
        "2025-06-30",
        &user_crypto,
    )
    .await
    .unwrap()
    .into_iter()
    .filter_map(|e| e.source_id)
    .collect()
}

#[tokio::test]
async fn test_calendar_sync_deletes_meetings_it_no_longer_returns() {
    let (pool, crypto, user_id, phase_id) = setup_calendar(None).await;
    sync_calendar(
        &pool,
        &crypto,
        user_id,
        vec![
            meeting("calendar:kept", "2025-03-10"),
            meeting("calendar:declined", "2025-03-11"),
            meeting("calendar:prepped", "2025-03-12"),
        ],
    )
    .await;

    // A prep note on a meeting that later disappears must survive the prune.
    sqlx::query(
        "INSERT INTO meeting_prep_notes (user_id, week_id, entry_id)
         SELECT ?, week_id, id FROM brag_entries WHERE source_id = 'calendar:prepped'",
    )
    .bind(user_id)
    .execute(&pool)
    .await
    .unwrap();

    sync_calendar(
        &pool,
        &crypto,
        user_id,
        vec![meeting("calendar:kept", "2025-03-10")],
    )
    .await;

    assert_eq!(
        calendar_ids(&pool, phase_id, &crypto, user_id).await,
        vec!["calendar:kept", "calendar:prepped"]
    );
}

#[tokio::test]
async fn test_excluded_calendar_series_stays_in_calendar_but_leaves_logbook() {
    // The stored id is the original series; Google split it, so instances carry `_R...`.
    let (pool, crypto, user_id, phase_id) = setup_calendar(Some(
        r#"{"excluded_events":[{"event_id":"series","title":"1:1"}]}"#,
    ))
    .await;
    let instance = "calendar:series_R20250301T100000_20250310T100000Z";

    for _ in 0..2 {
        sync_calendar(
            &pool,
            &crypto,
            user_id,
            vec![
                meeting(instance, "2025-03-10"),
                meeting("calendar:other", "2025-03-11"),
            ],
        )
        .await;
    }

    assert_eq!(
        calendar_ids(&pool, phase_id, &crypto, user_id).await,
        vec![instance, "calendar:other"]
    );
    let user_crypto = crypto.for_user(user_id).unwrap();
    let logbook: Vec<_> = BragEntry::list_for_phase(&pool, phase_id, &user_crypto)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|e| e.source_id)
        .collect();
    assert_eq!(logbook, vec!["calendar:other"]);
}
