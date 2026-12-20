use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{params_from_iter, types::ValueRef, Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::{
    fs,
    path::{Component, Path, PathBuf},
    time::Duration,
};

pub type Result<T> = std::result::Result<T, String>;

pub fn now() -> i64 {
    Utc::now().timestamp_millis()
}
pub fn id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub fn open(directory: &Path) -> Result<Connection> {
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let db = Connection::open(directory.join("app.db")).map_err(|e| e.to_string())?;
    db.busy_timeout(Duration::from_secs(5))
        .map_err(|e| e.to_string())?;
    db.execute_batch("PRAGMA foreign_keys=ON;")
        .map_err(|e| e.to_string())?;
    let exists: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if exists == 0 {
        let tx = db.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute_batch(include_str!("schema.sql"))
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    validate(&db)?;
    db.execute_batch(include_str!("automation.sql"))
        .map_err(|e| e.to_string())?;
    migrate_creation_scope(&db)?;
    migrate_creation_workflow_settings(&db)?;
    migrate_plan_items(&db)?;
    crate::project_fork::recover(&db, directory)?;
    crate::works::backfill(&db)?;
    crate::chapter_titles::backfill(&db)?;
    crate::token_usage::migrate(&db)?;
    Ok(db)
}

fn ensure_column(db: &Connection, table: &str, column: &str, definition: &str) -> Result<()> {
    let columns = query(db, &format!("PRAGMA table_info(\"{table}\")"), &[])?;
    if columns.iter().any(|row| row["name"].as_str() == Some(column)) {
        return Ok(());
    }
    db.execute(
        &format!("ALTER TABLE \"{table}\" ADD COLUMN \"{column}\" {definition}"),
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn migrate_creation_workflow_settings(db: &Connection) -> Result<()> {
    let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    for (column, definition) in [
        ("autoFixMode", "TEXT NOT NULL DEFAULT 'error_only' CHECK(autoFixMode IN ('error_only', 'none', 'all'))"),
        ("batchReview", "INTEGER NOT NULL DEFAULT 1 CHECK(batchReview IN (0, 1))"),
        ("batchMemory", "INTEGER NOT NULL DEFAULT 1 CHECK(batchMemory IN (0, 1))"),
        ("coreMemoryFirst", "INTEGER NOT NULL DEFAULT 1 CHECK(coreMemoryFirst IN (0, 1))"),
        ("maxChaptersPerRun", "INTEGER NOT NULL DEFAULT 30 CHECK(typeof(maxChaptersPerRun) = 'integer' AND maxChaptersPerRun BETWEEN 1 AND 100)"),
        ("chaptersPerRound", "INTEGER NOT NULL DEFAULT 4 CHECK(typeof(chaptersPerRound)='integer' AND chaptersPerRound BETWEEN 1 AND 10)"),
        ("requirementItemsJson", "TEXT NOT NULL DEFAULT '[]'"),
        ("legacyRequirementMigrated", "INTEGER NOT NULL DEFAULT 0 CHECK(legacyRequirementMigrated IN (0,1))"),
        ("targetDraftChars", "INTEGER NOT NULL DEFAULT 2000 CHECK(typeof(targetDraftChars) = 'integer' AND targetDraftChars BETWEEN 1000 AND 6000)"),
    ] {
        ensure_column(&tx, "NativeCreationSettings", column, definition)?;
    }
    tx.commit().map_err(|e| e.to_string())
}

#[cfg(test)]
#[test]
fn creation_workflow_migration_preserves_old_settings_and_is_idempotent() {
    use crate::continuation::{
        creation_settings_row, creation_workflow_settings, AutoFixMode, CreationWorkflowSettings,
    };

    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE NativeCreationSettings (
            projectId TEXT PRIMARY KEY, startChapterId TEXT, requirement TEXT NOT NULL,
            branchMode TEXT NOT NULL, updatedAt INTEGER NOT NULL
         );
         INSERT INTO NativeCreationSettings VALUES ('project', 'chapter', 'keep this', 'free', 123);",
    ).unwrap();

    migrate_creation_workflow_settings(&db).unwrap();
    let row = creation_settings_row(&db, "project").unwrap().unwrap();
    assert_eq!(row["startChapterId"], "chapter");
    assert_eq!(row["requirement"], "keep this");
    assert_eq!(row["branchMode"], "free");
    assert_eq!(row["updatedAt"], "1970-01-01T00:00:00.123Z");
    assert_eq!(
        creation_workflow_settings(&db, "project").unwrap(),
        CreationWorkflowSettings::default()
    );

    db.execute(
        "UPDATE NativeCreationSettings SET autoFixMode='none', targetDraftChars=2800",
        [],
    )
    .unwrap();
    migrate_creation_workflow_settings(&db).unwrap();
    let settings = creation_workflow_settings(&db, "project").unwrap();
    assert_eq!(settings.auto_fix_mode, AutoFixMode::None);
    assert_eq!(settings.target_draft_chars, 2800);
}

fn extract_source_chapters(citations_json: &str, extra_chapter: Option<&str>) -> Vec<String> {
    let mut ids = Vec::new();
    let mut push = |cid: &str| {
        let trimmed = cid.trim();
        if !trimmed.is_empty() && !ids.iter().any(|item| item == trimmed) {
            ids.push(trimmed.to_string());
        }
    };
    if let Some(cid) = extra_chapter {
        push(cid);
    }
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(citations_json) {
        for item in items {
            if let Some(cid) = item["chapterId"].as_str() {
                push(cid);
            }
        }
    }
    ids
}

fn migrate_plan_items(db: &Connection) -> Result<()> {
    let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    for (column, definition) in [
        ("requirementItemsJson", "TEXT NOT NULL DEFAULT '[]'"),
        ("directionItemsJson", "TEXT NOT NULL DEFAULT '[]'"),
        ("arcProgressJson", "TEXT"),
        ("legacyMigrated", "INTEGER NOT NULL DEFAULT 0 CHECK(legacyMigrated IN (0,1))"),
    ] {
        ensure_column(&tx, "ContinuationPlan", column, definition)?;
    }
    tx.commit().map_err(|error| error.to_string())
}

fn migrate_creation_scope(db: &Connection) -> Result<()> {
    ensure_column(db, "ContinuationPlan", "continuationScope", "TEXT")?;
    ensure_column(db, "ContinuationPlan", "startChapterId", "TEXT")?;
    ensure_column(db, "ContinuationPlan", "startChapterNumber", "INTEGER")?;
    ensure_column(
        db,
        "ContinuationPlan",
        "creationRequirement",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    ensure_column(
        db,
        "ContinuationPlan",
        "branchMode",
        "TEXT NOT NULL DEFAULT 'follow_mainline'",
    )?;
    ensure_column(db, "ContinuationPlan", "refEndChapterNumber", "INTEGER")?;
    ensure_column(
        db,
        "NativeCreationSettings",
        "branchMode",
        "TEXT NOT NULL DEFAULT 'follow_mainline'",
    )?;
    ensure_column(db, "MemoryEntry", "layer", "TEXT NOT NULL DEFAULT 'original'")?;
    ensure_column(db, "MemoryEntry", "planId", "TEXT")?;
    ensure_column(
        db,
        "MemoryEntry",
        "sourceChaptersJson",
        "TEXT NOT NULL DEFAULT '[]'",
    )?;
    ensure_column(
        db,
        "MemoryProposal",
        "layer",
        "TEXT NOT NULL DEFAULT 'original'",
    )?;
    ensure_column(db, "MemoryProposal", "planId", "TEXT")?;
    ensure_column(
        db,
        "MemoryProposal",
        "sourceChaptersJson",
        "TEXT NOT NULL DEFAULT '[]'",
    )?;
    ensure_column(db, "NativeWork", "continuationScope", "TEXT")?;
    ensure_column(db, "NativeWork", "startChapterId", "TEXT")?;
    ensure_column(db, "NativeWork", "startChapterNumber", "INTEGER")?;
    ensure_column(
        db,
        "NativeAnalysisSettings",
        "onDemandUnderstanding",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    ensure_column(
        db,
        "NativeAnalysisSettings",
        "onDemandMaxCalls",
        "INTEGER NOT NULL DEFAULT 1",
    )?;
    ensure_column(
        db,
        "NativeAnalysisSettings",
        "onDemandMaxChars",
        "INTEGER NOT NULL DEFAULT 8000",
    )?;
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS \"MemoryEntry_scope_idx\" ON \"MemoryEntry\"(\"projectId\", \"layer\", \"planId\", \"category\", \"isCurrent\");
         CREATE INDEX IF NOT EXISTS \"MemoryProposal_scope_idx\" ON \"MemoryProposal\"(\"projectId\", \"layer\", \"planId\", \"state\");
         CREATE TABLE IF NOT EXISTS NativeCreationScopeMigration (id INTEGER PRIMARY KEY);",
    )
    .map_err(|e| e.to_string())?;
    if one(
        db,
        "SELECT count(*) AS count FROM NativeCreationScopeMigration WHERE id=1",
        &[],
    )?["count"]
        == 0
    {
        let tx = db.unchecked_transaction().map_err(|e| e.to_string())?;
        let chapter_set: std::collections::HashSet<(String, String)> = query(
            &tx,
            "SELECT id,projectId FROM Chapter",
            &[],
        )?
        .into_iter()
        .filter_map(|row| {
            Some((
                row["projectId"].as_str()?.to_string(),
                row["id"].as_str()?.to_string(),
            ))
        })
        .collect();
        for row in query(
            &tx,
            "SELECT id,projectId,category,key,sourceCitationsJson,sourceChaptersJson FROM MemoryEntry",
            &[],
        )? {
            if row["sourceChaptersJson"].as_str().unwrap_or("[]") != "[]" {
                continue;
            }
            let project_id = row["projectId"].as_str().unwrap_or("");
            let mut chapters = extract_source_chapters(
                row["sourceCitationsJson"].as_str().unwrap_or("[]"),
                None,
            );
            if chapters.is_empty() && row["category"] == "chapter-note" {
                if let Some(cid) = row["key"].as_str().and_then(|k| k.strip_prefix("ch:")) {
                    if chapter_set.contains(&(project_id.to_string(), cid.to_string())) {
                        chapters.push(cid.to_string());
                    }
                }
            }
            if !chapters.is_empty() {
                execute(
                    &tx,
                    "UPDATE MemoryEntry SET sourceChaptersJson=? WHERE id=?",
                    &[json!(json!(chapters).to_string()), row["id"].clone()],
                )?;
            }
        }
        for row in query(
            &tx,
            "SELECT id,chapterId,citationsJson,sourceChaptersJson FROM MemoryProposal",
            &[],
        )? {
            if row["sourceChaptersJson"].as_str().unwrap_or("[]") != "[]" {
                continue;
            }
            let chapters = extract_source_chapters(
                row["citationsJson"].as_str().unwrap_or("[]"),
                row["chapterId"].as_str(),
            );
            if !chapters.is_empty() {
                execute(
                    &tx,
                    "UPDATE MemoryProposal SET sourceChaptersJson=? WHERE id=?",
                    &[json!(json!(chapters).to_string()), row["id"].clone()],
                )?;
            }
        }
        execute(
            &tx,
            "INSERT OR IGNORE INTO NativeCreationScopeMigration(id) VALUES(1)",
            &[],
        )?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    migrate_ending_snapshots(db)
}

// Only classify an old snapshot when its chapter was demonstrably last at
// creation. Leave missing IDs, mixed timestamp formats and reference plans alone.
fn migrate_ending_snapshots(db: &Connection) -> Result<()> {
    if one(db, "SELECT count(*) AS count FROM NativeCreationScopeMigration WHERE id=2", &[])?["count"] != 0 {
        return Ok(());
    }
    let tx = db.unchecked_transaction().map_err(|e| e.to_string())?;
    for (table, project, time, condition) in [
        ("ContinuationPlan", "projectId", "createdAt", "snapshot.refEndChapterNumber IS NULL"),
        ("NativeWork", "sourceProjectId", "generatedAt",
         "NOT EXISTS (SELECT 1 FROM NativeWorkMerge m WHERE m.workId=snapshot.id AND m.projectId IS NOT snapshot.sourceProjectId)"),
    ] {
        execute(&tx, &format!(
            "UPDATE {table} AS snapshot SET continuationScope='project_end'
             WHERE snapshot.continuationScope IS NULL AND {condition}
               AND typeof(snapshot.{time})='integer'
               AND EXISTS (
                 SELECT 1 FROM Chapter start
                 WHERE start.id=snapshot.startChapterId AND start.projectId=snapshot.{project}
                   AND typeof(start.createdAt)='integer' AND start.createdAt<=snapshot.{time}
                   AND NOT EXISTS (
                     SELECT 1 FROM Chapter later WHERE later.projectId=start.projectId
                       AND later.sortOrder>start.sortOrder
                       AND (typeof(later.createdAt)!='integer' OR later.createdAt<=snapshot.{time})
                   )
               )"), &[])?;
    }
    execute(&tx, "INSERT OR IGNORE INTO NativeCreationScopeMigration(id) VALUES(2)", &[])?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn open_worker(directory: &Path) -> Result<Connection> {
    let db = Connection::open(directory.join("app.db")).map_err(|e| e.to_string())?;
    db.busy_timeout(Duration::from_secs(10))
        .map_err(|e| e.to_string())?;
    db.execute_batch("PRAGMA foreign_keys=ON;")
        .map_err(|e| e.to_string())?;
    Ok(db)
}

pub fn validate(db: &Connection) -> Result<()> {
    let health: String = db
        .query_row("PRAGMA quick_check", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if health != "ok" {
        return Err("数据库检查失败，请从备份恢复。".into());
    }
    for table in [
        "NovelProject",
        "SourceDocument",
        "Chapter",
        "ModelProfile",
        "MemoryEntry",
        "MemoryProposal",
        "ContinuityIssue",
        "DraftChapter",
        "ContinuationPlan",
        "AnalysisRun",
        "CharacterKnowledge",
        "SourceCitation",
    ] {
        db.prepare(&format!("SELECT * FROM \"{table}\" LIMIT 0"))
            .map_err(|_| "工作区数据库版本不兼容，请先使用原版完成升级。".to_string())?;
    }
    db.prepare("SELECT progressJson,updatedAt,authorizedAt FROM AnalysisRun LIMIT 0")
        .map_err(|_| "工作区需要先使用原版完成数据库升级。".to_string())?;
    db.prepare("SELECT draftId FROM MemoryProposal LIMIT 0")
        .map_err(|_| "工作区需要先使用原版完成数据库升级。".to_string())?;
    db.prepare("SELECT draftId FROM ContinuityIssue LIMIT 0")
        .map_err(|_| "工作区需要先使用原版完成数据库升级。".to_string())?;
    Ok(())
}

fn sql_value(v: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as S;
    match v {
        Value::Null => S::Null,
        Value::Bool(b) => S::Integer(i64::from(*b)),
        Value::Number(n) => n
            .as_i64()
            .map(S::Integer)
            .unwrap_or_else(|| S::Real(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => S::Text(s.clone()),
        _ => S::Text(v.to_string()),
    }
}

fn timestamp(value: Value) -> Value {
    if let Some(ms) = value.as_i64() {
        return DateTime::from_timestamp_millis(ms)
            .map(|d| json!(d.to_rfc3339_opts(SecondsFormat::Millis, true)))
            .unwrap_or(value);
    }
    if let Some(s) = value.as_str() {
        if let Ok(d) = DateTime::parse_from_rfc3339(s) {
            return json!(d.to_rfc3339_opts(SecondsFormat::Millis, true));
        }
        if let Ok(d) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f") {
            return json!(d.and_utc().to_rfc3339_opts(SecondsFormat::Millis, true));
        }
    }
    value
}

pub fn query(db: &Connection, sql: &str, args: &[Value]) -> Result<Vec<Value>> {
    let mut stmt = db.prepare(sql).map_err(|e| e.to_string())?;
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let rows = stmt
        .query_map(params_from_iter(args.iter().map(sql_value)), |row| {
            let mut item = Map::new();
            for (i, name) in names.iter().enumerate() {
                let mut value = match row.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(n) => json!(n),
                    ValueRef::Real(n) => json!(n),
                    ValueRef::Text(s) => json!(String::from_utf8_lossy(s)),
                    ValueRef::Blob(_) => Value::Null,
                };
                if name.ends_with("At") {
                    value = timestamp(value);
                }
                if [
                    "isReadOnly",
                    "isDefault",
                    "isLocal",
                    "isUserEdited",
                    "isCurrent",
                ]
                .contains(&name.as_str())
                {
                    value = value.as_i64().map(|n| json!(n != 0)).unwrap_or(value);
                }
                item.insert(name.clone(), value);
            }
            Ok(Value::Object(item))
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

pub fn one(db: &Connection, sql: &str, args: &[Value]) -> Result<Value> {
    query(db, sql, args)?
        .into_iter()
        .next()
        .ok_or_else(|| "记录不存在。".into())
}

pub fn execute(db: &Connection, sql: &str, args: &[Value]) -> Result<usize> {
    db.execute(sql, params_from_iter(args.iter().map(sql_value)))
        .map_err(|e| e.to_string())
}

pub fn safe_path(root: &Path, relative: &str) -> Result<PathBuf> {
    if relative.is_empty() || relative.contains('\\') || relative.contains(':') {
        return Err("文件路径无效。".into());
    }
    let path = Path::new(relative);
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("文件路径超出工作区。".into());
    }
    let target = root.join(path);
    let canonical_root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut ancestor = target.as_path();
    while !ancestor.exists() {
        ancestor = ancestor
            .parent()
            .ok_or_else(|| "文件路径无效。".to_string())?;
    }
    if !ancestor
        .canonicalize()
        .map_err(|e| e.to_string())?
        .starts_with(canonical_root)
    {
        return Err("文件路径超出工作区。".into());
    }
    Ok(target)
}

pub fn snapshot(source: &Path, destination: &Path) -> Result<()> {
    let db = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    validate(&db)?;
    db.backup("main", destination, None)
        .map_err(|e| e.to_string())
}
