use crate::SCHEMA_VERSION;
use rusqlite::{
    backup::{Backup, StepResult},
    Connection, OpenFlags,
};
use std::{
    io,
    path::Path,
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, thiserror::Error)]
pub enum MaintenanceError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("Not a supported AKS database (schema version {0})")]
    Schema(i64),
    #[error("SQLite integrity check failed")]
    Integrity,
    #[error("The database stayed busy while taking the backup")]
    Busy,
    #[error("The destination already exists")]
    Exists,
}

fn open_source(path: &Path) -> Result<Connection, MaintenanceError> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(Duration::from_secs(2))?;
    // Databases supplied by the operator are data, including their schema.
    conn.execute_batch("PRAGMA trusted_schema = OFF")?;
    Ok(conn)
}

fn schema(conn: &Connection) -> Result<(), MaintenanceError> {
    let version = conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?;
    let tables = conn.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN
         ('objects','revisions','events','schemas','spaces')",
        [],
        |row| row.get::<_, i64>(0),
    )?;
    if !(1..=SCHEMA_VERSION).contains(&version) || tables != 5 {
        return Err(MaintenanceError::Schema(version));
    }
    Ok(())
}

fn validate(conn: &Connection) -> Result<(), MaintenanceError> {
    schema(conn)?;
    let integrity = conn.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))?;
    let mut foreign_keys = conn.prepare("PRAGMA foreign_key_check")?;
    if integrity != "ok" || foreign_keys.query([])?.next()?.is_some() {
        return Err(MaintenanceError::Integrity);
    }
    Ok(())
}

pub fn verify(path: &Path) -> Result<(), MaintenanceError> {
    let mut conn = open_source(path)?;
    let transaction = conn.transaction()?;
    validate(&transaction)
}

/// Copy a consistent database snapshot to a new file, including committed WAL data.
pub fn copy_to_new_file(source: &Path, destination: &Path) -> Result<(), MaintenanceError> {
    if destination.symlink_metadata().is_ok() {
        return Err(MaintenanceError::Exists);
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let source = open_source(source)?;
    schema(&source)?;
    let file = tempfile::Builder::new()
        .prefix(".aks-copy-")
        .tempfile_in(parent)?;
    let mut output = Connection::open(file.path())?;
    output.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA synchronous = FULL")?;
    {
        let backup = Backup::new(&source, &mut output)?;
        let mut busy_since = None;
        loop {
            match backup.step(128)? {
                StepResult::Done => break,
                StepResult::More => busy_since = None,
                _ => {
                    if busy_since.get_or_insert_with(Instant::now).elapsed()
                        > Duration::from_secs(5)
                    {
                        return Err(MaintenanceError::Busy);
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
    let journal = output.query_row("PRAGMA journal_mode=DELETE", [], |row| {
        row.get::<_, String>(0)
    })?;
    if journal != "delete" {
        return Err(MaintenanceError::Integrity);
    }
    validate(&output)?;
    output.close().map_err(|(_, error)| error)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(destination).map_err(|error| {
        if error.error.kind() == io::ErrorKind::AlreadyExists {
            MaintenanceError::Exists
        } else {
            MaintenanceError::Io(error.error)
        }
    })?;
    #[cfg(unix)]
    std::fs::File::open(parent)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use aks_core::KnowledgeService;
    use aks_domain::*;
    use aks_embedding::HashEmbedding;
    use std::sync::Arc;

    fn service(path: &Path) -> KnowledgeService {
        KnowledgeService::new(
            Arc::new(crate::SqliteStore::open(path).unwrap()),
            vec![Arc::new(HashEmbedding::default())],
        )
        .unwrap()
    }

    #[test]
    fn online_backup_and_restore_preserve_history_and_releases() {
        let directory = tempfile::tempdir().unwrap();
        let live = directory.path().join("live.sqlite3");
        let backup = directory.path().join("backup.sqlite3");
        let recovered = directory.path().join("recovered.sqlite3");
        let owner = Principal {
            id: "owner".into(),
            namespace: "default".into(),
            role: Role::Owner,
        };
        let reader = Principal {
            id: "reader".into(),
            namespace: "default".into(),
            role: Role::Reader,
        };
        let running = service(&live);
        let note = || {
            serde_json::from_value(serde_json::json!({
                "kind": "note", "title": "Original", "content": "Persisted content",
            }))
            .unwrap()
        };
        let id = running.create(&owner, note()).unwrap().id();
        let projection = running
            .approve_projection(
                &owner,
                id,
                ApproveProjection {
                    expected_revision: 1,
                    title: "Released".into(),
                    summary: "Reviewed content".into(),
                },
            )
            .unwrap();
        let release_id = projection.release.unwrap().id;
        assert!(directory.path().join("live.sqlite3-wal").is_file());

        copy_to_new_file(&live, &backup).unwrap();
        assert!(!directory.path().join("backup.sqlite3-wal").exists());
        verify(&backup).unwrap();
        running
            .revoke_projection(
                &owner,
                id,
                RevisionRequest {
                    expected_revision: 2,
                },
            )
            .unwrap();
        copy_to_new_file(&backup, &recovered).unwrap();
        let restored = service(&recovered);
        assert_eq!(
            restored.history(&owner, id, 1).unwrap().object.content,
            "Persisted content"
        );
        assert_eq!(restored.audit(&owner, 10).unwrap().len(), 2);
        assert_eq!(
            restored
                .read_in(&reader, release_id, Some(Representation::Projection))
                .unwrap()
                .id(),
            release_id
        );
        assert_eq!(
            restored
                .revoke_projection(
                    &owner,
                    id,
                    RevisionRequest {
                        expected_revision: 2
                    }
                )
                .unwrap(),
            3
        );
        assert!(matches!(
            copy_to_new_file(&live, &backup),
            Err(MaintenanceError::Exists)
        ));
        verify(&backup).unwrap();
    }

    #[test]
    fn failed_restore_creates_no_database() {
        let directory = tempfile::tempdir().unwrap();
        let unrelated = directory.path().join("other.sqlite3");
        let recovered = directory.path().join("recovered.sqlite3");
        Connection::open(&unrelated)
            .unwrap()
            .execute_batch("CREATE TABLE unrelated (id INTEGER)")
            .unwrap();
        assert!(matches!(
            copy_to_new_file(&unrelated, &recovered),
            Err(MaintenanceError::Schema(0))
        ));
        assert!(!recovered.exists());
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }
}
