use crate::database::{execute, id, one, query, Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::Path;

// The archive owns its text; source links may disappear without deleting a work.
pub(crate) fn archive(
    db: &Connection,
    workflow: &Value,
    generated_at: i64,
    through_index: Option<i64>,
) -> Result<String> {
    let workflow_id = workflow["id"].as_str().ok_or("流程编号无效。")?;
    if let Some(deleted) = query(
        db,
        "SELECT w.id FROM NativeWorkflowWork f JOIN NativeWork w ON w.id=f.workId
         WHERE f.workflowId=? AND w.deletedAt IS NOT NULL",
        &[json!(workflow_id)],
    )?.first() {
        return Ok(deleted["id"].as_str().ok_or("作品编号无效。")?.to_owned());
    }
    let config: Value = serde_json::from_str(workflow["configJson"].as_str().unwrap_or("{}"))
        .map_err(|_| "流程配置损坏。")?;
    let project_id = workflow["projectId"].as_str().ok_or("项目不存在。")?;
    let plan_id = config["planId"].as_str().ok_or("续写方向不存在。")?;
    let (work_id, _) = save_direction(db, project_id, plan_id, workflow_id, generated_at, through_index)?;
    capture_memory(db, &work_id, workflow_id)?;
    execute(
        db,
        "INSERT OR IGNORE INTO NativeWorkflowWork(workflowId,workId) VALUES(?,?)",
        &[json!(workflow_id), json!(work_id)],
    )?;
    Ok(work_id)
}

pub fn archive_plan(db: &mut Connection, project_id: &str, plan_id: &str) -> Result<Value> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    if crate::automation::active(&tx, project_id)? {
        return Err("请等待本轮自动续写结束后再手动保存。".into());
    }
    let (work_id, added) = save_direction(
        &tx,
        project_id,
        plan_id,
        &format!("manual:{plan_id}:{}", id()),
        crate::database::now(),
        None,
    )?;
    capture_draft_memory(&tx, &work_id, project_id, plan_id, None)?;
    let work = detail(&tx, &work_id)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(json!({"work":work,"addedChapters":added}))
}

// Prefer an already-merged legacy work so subsequent saves inherit its merge boundary.
fn bind_existing_work(db: &Connection, project_id: &str, plan_id: &str) -> Result<Option<String>> {
    if let Some(work) = query(
        db,
        "SELECT workId FROM NativeDirectionWork WHERE planId=?",
        &[json!(plan_id)],
    )?
    .first()
    {
        return Ok(work["workId"].as_str().map(str::to_owned));
    }
    let rows = query(db,
        "SELECT w.id,w.deletedAt,w.startChapterId,w.startChapterNumber,w.continuationScope,m.workId AS mergedWorkId
         FROM NativeWork w LEFT JOIN NativeWorkflow f ON f.id=w.workflowId
         LEFT JOIN NativeWorkMerge m ON m.workId=w.id
         WHERE w.sourceProjectId=?1 AND
           (json_extract(f.configJson,'$.planId')=?2 OR
            (instr(?2,':')=0 AND substr(w.workflowId,1,length(?2)+8)='manual:'||?2||':'))
         ORDER BY w.deletedAt IS NOT NULL, m.chapterCount DESC,
           (SELECT COUNT(*) FROM NativeWorkChapter c WHERE c.workId=w.id) DESC, w.generatedAt, w.id",
        &[json!(project_id), json!(plan_id)])?;
    let work_id = rows
        .first()
        .and_then(|work| work["id"].as_str())
        .map(str::to_owned);
    if let Some(work_id) = &work_id {
        execute(
            db,
            "INSERT INTO NativeDirectionWork(planId,workId) VALUES(?,?)",
            &[json!(plan_id), json!(work_id)],
        )?;
        if rows.len() > 1 && rows[0]["deletedAt"].is_null() {
            collapse_legacy_prefixes(db, work_id, &rows[0], &rows[1..])?;
        }
    }
    Ok(work_id)
}

fn collapse_legacy_prefixes(
    db: &Connection,
    work_id: &str,
    current: &Value,
    candidates: &[Value],
) -> Result<()> {
    let chapters_sql =
        "SELECT \"index\",title,content FROM NativeWorkChapter WHERE workId=? ORDER BY \"index\"";
    let first_number = crate::chapter_titles::work_first(db, work_id)?;
    let mut chapters = query(db, chapters_sql, &[json!(work_id)])?;
    for candidate in candidates {
        if !candidate["deletedAt"].is_null()
            || !candidate["mergedWorkId"].is_null()
            || ["startChapterId", "startChapterNumber", "continuationScope"]
                .iter()
                .any(|key| current[*key] != candidate[*key])
        {
            continue;
        }
        let other_id = candidate["id"].as_str().ok_or("作品编号无效。")?;
        let other = query(db, chapters_sql, &[json!(other_id)])?;
        if other.is_empty()
            || chapters.is_empty()
            || !(chapters.starts_with(&other) || other.starts_with(&chapters))
            || crate::chapter_titles::work_first(db, other_id)? != first_number
        {
            continue;
        }
        for chapter in other.iter().skip(chapters.len()) {
            insert_chapter(db, work_id, chapter)?;
        }
        if other.len() > chapters.len() {
            chapters = other;
        }
        execute(db,
            "INSERT OR IGNORE INTO NativeWorkMemory(id,workId,chapterIndex,sourceProposalId,payloadJson)
             SELECT lower(hex(randomblob(16))),?,chapterIndex,sourceProposalId,payloadJson
             FROM NativeWorkMemory WHERE workId=?",
            &[json!(work_id), json!(other_id)])?;
        execute(
            db,
            "INSERT OR IGNORE INTO NativeWorkSuperseded(workId,currentWorkId) VALUES(?,?)",
            &[json!(other_id), json!(work_id)],
        )?;
    }
    Ok(())
}

pub(crate) fn current_work(db: &Connection, work_id: &str) -> Result<Value> {
    Ok(query(
        db,
        "SELECT currentWorkId FROM NativeWorkSuperseded WHERE workId=?",
        &[json!(work_id)],
    )?
    .first()
    .map(|row| row["currentWorkId"].clone())
    .unwrap_or(Value::Null))
}

pub(crate) fn direction_work(db: &Connection, plan_id: &str) -> Result<Value> {
    Ok(query(
        db,
        "SELECT w.id FROM NativeDirectionWork d JOIN NativeWork w ON w.id=d.workId
                  WHERE d.planId=? AND w.deletedAt IS NULL",
        &[json!(plan_id)],
    )?
    .first()
    .map(|row| row["id"].clone())
    .unwrap_or(Value::Null))
}

fn save_direction(
    db: &Connection,
    project_id: &str,
    plan_id: &str,
    workflow_id: &str,
    generated_at: i64,
    through_index: Option<i64>,
) -> Result<(String, usize)> {
    let project = one(
        db,
        "SELECT name FROM NovelProject WHERE id=?",
        &[json!(project_id)],
    )?;
    let plan = one(db,
        "SELECT direction,startChapterId,startChapterNumber,continuationScope FROM ContinuationPlan WHERE id=? AND projectId=?",
        &[json!(plan_id), json!(project_id)])?;
    if query(
        db,
        "SELECT 1 FROM DraftChapter WHERE projectId=?1 AND planId=?2
         AND (?3 IS NULL OR \"index\"<=?3) LIMIT 1",
        &[json!(project_id), json!(plan_id), json!(through_index)],
    )?
    .is_empty()
    {
        return Err("当前方向尚无草稿正文，无法保存到作品库。".into());
    }

    let work_id = if let Some(work_id) = bind_existing_work(db, project_id, plan_id)? {
        execute(
            db,
            "UPDATE NativeWork SET deletedAt=NULL WHERE id=? AND deletedAt IS NOT NULL",
            &[json!(work_id)],
        )?;
        work_id
    } else {
        let work_id = id();
        let title = format!(
            "{} · {}",
            project["name"].as_str().unwrap_or("续写作品"),
            plan["direction"].as_str().unwrap_or("续写")
        );
        let scope = if plan["continuationScope"] == "project_end" {
            if crate::project_fork::origin(db, project_id)?.is_some() {
                json!("fork_end")
            } else {
                json!("project_end")
            }
        } else {
            Value::Null
        };
        execute(db,
            "INSERT INTO NativeWork(continuationScope,id,workflowId,title,sourceProjectId,sourceProjectName,direction,generatedAt,startChapterId,startChapterNumber)
             VALUES(?,?,?,?,?,?,?,?,?,?)",
            &[scope,json!(work_id),json!(workflow_id),json!(title),json!(project_id),project["name"].clone(),
              plan["direction"].clone(),json!(generated_at),plan["startChapterId"].clone(),plan["startChapterNumber"].clone()])?;
        crate::chapter_titles::save_work(
            db,
            &work_id,
            crate::chapter_titles::plan_first(db, plan_id)?,
        )?;
        execute(
            db,
            "INSERT INTO NativeDirectionWork(planId,workId) VALUES(?,?)",
            &[json!(plan_id), json!(work_id)],
        )?;
        work_id
    };
    let chapters = query(db,
        "SELECT d.\"index\",d.title,d.content FROM DraftChapter d WHERE d.projectId=?1 AND d.planId=?2
         AND NOT EXISTS (SELECT 1 FROM NativeWorkChapter c WHERE c.workId=?3 AND c.\"index\"=d.\"index\")
         AND (?4 IS NULL OR d.\"index\"<=?4) ORDER BY d.\"index\"",
        &[json!(project_id), json!(plan_id), json!(work_id), json!(through_index)])?;
    let mut added = 0;
    for chapter in chapters {
        added += insert_chapter(db, &work_id, &chapter)?;
    }
    Ok((work_id, added))
}

fn insert_chapter(db: &Connection, work_id: &str, chapter: &Value) -> Result<usize> {
    db.execute(
        "INSERT INTO NativeWorkChapter(id,workId,\"index\",title,content) VALUES(?,?,?,?,?)
                ON CONFLICT(workId,\"index\") DO NOTHING",
        rusqlite::params![
            id(),
            work_id,
            chapter["index"].as_i64().ok_or("章序无效。")?,
            crate::chapter_titles::display_title(&chapter["title"]),
            chapter["content"].as_str().ok_or("正文无效。")?
        ],
    )
    .map_err(|e| e.to_string())
}

fn capture_memory(db: &Connection, work_id: &str, workflow_id: &str) -> Result<()> {
    let workflow = one(db, "SELECT projectId,json_extract(configJson,'$.planId') AS planId FROM NativeWorkflow WHERE id=?",
        &[json!(workflow_id)])?;
    if let (Some(project), Some(plan)) =
        (workflow["projectId"].as_str(), workflow["planId"].as_str())
    {
        capture_draft_memory(db, work_id, project, plan, Some(workflow_id))?;
    }
    Ok(())
}

fn capture_draft_memory(
    db: &Connection,
    work_id: &str,
    project: &str,
    plan: &str,
    workflow: Option<&str>,
) -> Result<()> {
    let rows = query(db,
        "SELECT p.*,c.\"index\" AS workChapterIndex FROM NativeWorkChapter c
         JOIN DraftChapter d ON d.projectId=?2 AND d.planId=?3 AND d.\"index\"=c.\"index\" AND d.content=c.content
         JOIN MemoryProposal p ON p.draftId=d.id JOIN AnalysisRun r ON r.id=p.runId
         WHERE c.workId=?1 AND p.state!='rejected' AND r.taskType='draft-memory'
           AND (?4 IS NULL OR json_extract(r.inputRangeJson,'$.payload.workflowId')=?4)
         ORDER BY c.\"index\",p.createdAt",
        &[json!(work_id), json!(project), json!(plan), json!(workflow)])?;
    for row in rows {
        execute(db,
            "INSERT OR IGNORE INTO NativeWorkMemory(id,workId,chapterIndex,sourceProposalId,payloadJson)
             VALUES(?,?,?,?,?)",
            &[json!(id()), json!(work_id), row["workChapterIndex"].clone(), row["id"].clone(), json!(row.to_string())])?;
    }
    Ok(())
}

pub fn backfill(db: &Connection) -> Result<()> {
    let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    for row in query(
        &tx,
        "SELECT p.id,p.projectId FROM ContinuationPlan p
         WHERE NOT EXISTS (SELECT 1 FROM NativeDirectionWork d WHERE d.planId=p.id)
           AND EXISTS (SELECT 1 FROM NativeWork w WHERE w.sourceProjectId=p.projectId)",
        &[],
    )? {
        bind_existing_work(
            &tx,
            row["projectId"].as_str().ok_or("项目编号无效。")?,
            row["id"].as_str().ok_or("方向编号无效。")?,
        )?;
    }
    execute(
        &tx,
        "INSERT OR IGNORE INTO NativeWorkflowWork(workflowId,workId)
         SELECT f.id,w.id FROM NativeWorkflow f JOIN NativeWork w ON w.workflowId=f.id",
        &[],
    )?;
    let rows = query(&tx,
        "SELECT w.*,CAST(w.updatedAt AS INTEGER) AS finishedMillis FROM NativeWorkflow w
         JOIN ContinuationPlan p ON p.id=json_extract(w.configJson,'$.planId') AND p.projectId=w.projectId
         WHERE w.kind='continue' AND w.status='done'
           AND NOT EXISTS (SELECT 1 FROM NativeWorkflowWork k WHERE k.workflowId=w.id)
           AND EXISTS (SELECT 1 FROM DraftChapter d WHERE d.planId=p.id)
         ORDER BY w.updatedAt,w.id", &[])?;
    for row in rows {
        let generated_at = row["finishedMillis"].as_i64().ok_or("历史流程时间无效。")?;
        let workflow_id = row["id"].as_str().ok_or("流程编号无效。")?;
        let existing = query(
            &tx,
            "SELECT w.id,w.deletedAt FROM NativeDirectionWork d JOIN NativeWork w ON w.id=d.workId
             WHERE d.planId=json_extract(?,'$.planId')",
            &[row["configJson"].clone()],
        )?;
        if let Some(deleted) = existing.first().filter(|work| !work["deletedAt"].is_null()) {
            execute(
                &tx,
                "INSERT OR IGNORE INTO NativeWorkflowWork(workflowId,workId) VALUES(?,?)",
                &[json!(workflow_id), deleted["id"].clone()],
            )?;
        } else {
            archive(&tx, &row, generated_at, None)?;
        }
    }
    for work in query(&tx,
        "SELECT w.id,w.workflowId FROM NativeWork w JOIN NativeWorkflow f ON f.id=w.workflowId
         WHERE w.deletedAt IS NULL AND NOT EXISTS (SELECT 1 FROM NativeWorkMerge m WHERE m.workId=w.id)", &[])? {
        capture_memory(&tx, work["id"].as_str().ok_or("作品编号无效。")?,
            work["workflowId"].as_str().ok_or("流程编号无效。")?)?;
    }
    tx.commit().map_err(|e| e.to_string())
}
pub fn route(db: &mut Connection, root: &Path, method: &str, parts: &[&str], body: &Value) -> Option<Result<Value>> {
    Some(match (method, parts) {
        ("GET", ["api", "works"]) => list(db),
        ("POST", ["api", "works", "from-plan"]) => (|| {
            let project_id = body["projectId"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("缺少项目编号。")?;
            let plan_id = body["planId"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("缺少续写方向编号。")?;
            archive_plan(db, project_id, plan_id)
        })(),
        ("GET", ["api", "works", work]) => detail(db, work).map(|work| json!({"work":work})),
        ("GET", ["api", "works", work, "merge-preview"]) => crate::work_merge::preview_merge(db, work),
        ("POST", ["api", "works", work, "merge"]) => if body["confirmed"] != true { Err("请先确认将正文和记忆并入原作。".into()) } else { crate::work_merge::merge(db, root, work, body) },
        ("POST", ["api", "works", work, "fork-project"]) => if body["confirmed"] != true { Err("请先确认将分支合并为独立新项目。".into()) } else { crate::work_merge::fork_to_project(db, root, work, body["name"].as_str()) },
        ("DELETE", ["api", "works", work]) => (|| {
            let tx = db.transaction().map_err(|e| e.to_string())?;
            execute(
                &tx,
                "UPDATE NativeWork SET deletedAt=? WHERE id=? AND deletedAt IS NULL",
                &[json!(crate::database::now()), json!(work)],
            )?;
            execute(&tx,"DELETE FROM NativeWorkMemory WHERE workId=?", &[json!(work)])?;
            execute(
                &tx,
                "DELETE FROM NativeWorkChapter WHERE workId=?",
                &[json!(work)],
            )?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(json!({"ok":true}))
        })(),
        _ => return None,
    })
}
pub(crate) fn is_branch_work(db: &Connection, work: &Value) -> Result<bool> {
    if work["continuationScope"].is_string() {
        return Ok(false);
    }
    let Some(project_id) = work["sourceProjectId"].as_str() else {
        return Ok(false);
    };
    if !query(db, "SELECT 1 FROM NativeWorkMerge WHERE workId=? AND projectId=?",
        &[work["id"].clone(), json!(project_id)])?.is_empty()
    {
        return Ok(false);
    }
    let chapters = query(
        db,
        "SELECT id,normalizedIndex,sortOrder FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(project_id)],
    )?;
    Ok(crate::continuation::is_branch_start(
        &chapters,
        work["startChapterId"].as_str(),
        work["startChapterNumber"].as_i64(),
    ))
}
fn list(db: &Connection) -> Result<Value> {
    let mut rows=query(db,"SELECT w.id,w.title,w.sourceProjectId,w.sourceProjectName,w.direction,w.generatedAt,w.continuationScope,w.startChapterId,w.startChapterNumber,m.mergedAt,m.projectId AS mergedProjectId,COALESCE(m.chapterCount,0) AS mergedChapterCount,COUNT(c.id) AS chapterCount,COALESCE(SUM(LENGTH(c.content)),0) AS charCount,(SELECT COUNT(*) FROM NativeWorkMemory n WHERE n.workId=w.id) AS memoryCount FROM NativeWork w LEFT JOIN NativeWorkChapter c ON c.workId=w.id LEFT JOIN NativeWorkMerge m ON m.workId=w.id WHERE w.deletedAt IS NULL AND NOT EXISTS (SELECT 1 FROM NativeWorkSuperseded s WHERE s.workId=w.id) GROUP BY w.id ORDER BY w.generatedAt DESC,w.id", &[])?;
    for row in &mut rows {
        let branch = is_branch_work(db, row)?;
        row["isBranch"] = json!(branch);
        row["canMerge"] = json!(!branch && row["mergedChapterCount"].as_u64() < row["chapterCount"].as_u64() && row["sourceProjectId"].is_string());
        row["canFork"] = json!(branch && row["mergedProjectId"].is_null() && row["sourceProjectId"].is_string());
    }
    Ok(json!({"works":rows}))
}
fn detail(db: &Connection, id: &str) -> Result<Value> {
    let mut work=one(db,"SELECT w.id,w.title,w.sourceProjectId,w.sourceProjectName,w.direction,w.generatedAt,w.continuationScope,w.startChapterId,w.startChapterNumber,m.mergedAt,m.projectId AS mergedProjectId,COALESCE(m.chapterCount,0) AS mergedChapterCount,(SELECT COUNT(*) FROM NativeWorkMemory n WHERE n.workId=w.id) AS memoryCount FROM NativeWork w LEFT JOIN NativeWorkMerge m ON m.workId=w.id WHERE w.id=? AND w.deletedAt IS NULL", &[json!(id)])?;
    let branch = is_branch_work(db, &work)?;
    work["isBranch"] = json!(branch);
    let first = crate::chapter_titles::work_first(db, id)?;
    let mut chapters = query(db,"SELECT id,\"index\",title,content,1 AS version FROM NativeWorkChapter WHERE workId=? ORDER BY \"index\"", &[json!(id)])?;
    for chapter in &mut chapters { chapter["chapterNumber"] = json!(first + chapter["index"].as_i64().unwrap_or(1) - 1); chapter["title"] = json!(crate::chapter_titles::display_title(&chapter["title"])); }
    work["chapterCount"] = json!(chapters.len());
    work["currentWorkId"] = current_work(db, id)?;
    work["currentWorkAvailable"] = json!(work["currentWorkId"].is_string() && !query(
        db, "SELECT 1 FROM NativeWork WHERE id=? AND deletedAt IS NULL", &[work["currentWorkId"].clone()],
    )?.is_empty());
    work["canMerge"] = json!(work["currentWorkId"].is_null() && !branch
        && work["mergedChapterCount"].as_u64() < work["chapterCount"].as_u64() && work["sourceProjectId"].is_string());
    work["canFork"] = json!(work["currentWorkId"].is_null() && branch
        && work["mergedProjectId"].is_null() && work["sourceProjectId"].is_string());
    work["charCount"] = json!(chapters.iter().map(|chapter| chapter["content"].as_str().unwrap_or("").chars().count()).sum::<usize>());
    work["chapters"] = json!(chapters);
    Ok(work)
}
