use crate::database::{execute, id, now, one, query, Result};
use rusqlite::{Connection, TransactionBehavior};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

pub fn route(
    db: &mut Connection,
    method: &str,
    parts: &[&str],
    path: &str,
    body: &Value,
) -> Option<Result<Value>> {
    let result = match (method, parts) {
        ("GET", ["api", "projects", project_id, "creation"]) => {
            get_creation_settings(db, project_id)
        }
        ("PATCH", ["api", "projects", project_id, "creation"]) => {
            save_creation_settings(db, project_id, body)
        }
        ("GET", ["api", "projects", project_id, "plans"]) => {
            list_plans(db, project_id).map(|plans| json!({"plans":plans}))
        }
        ("POST", ["api", "projects", project_id, "plans"]) => {
            create_plan(db, project_id, body).map(|plan| json!({"plan":plan}))
        }
        ("GET", ["api", "projects", project_id, "plans", plan_id]) => {
            plan(db, project_id, plan_id).map(|plan| json!({"plan":plan}))
        }
        ("PATCH", ["api", "projects", project_id, "plans", plan_id]) => {
            update_plan(db, project_id, plan_id, body).map(|plan| json!({"plan":plan}))
        }
        ("POST", ["api", "projects", project_id, "plans", plan_id, "migration-preview"]) => {
            migration_preview(db, project_id, plan_id)
        }
        ("POST", ["api", "projects", project_id, "plans", plan_id, "sync-progress"]) => {
            let result = (|| {
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(|error| error.to_string())?;
                rebuild_arc_progress(&tx, project_id, plan_id, None, true)?;
                let plan = plan(&tx, project_id, plan_id)?;
                tx.commit().map_err(|error| error.to_string())?;
                Ok(json!({"plan":plan}))
            })();
            result
        }
        ("DELETE", ["api", "projects", project_id, "plans", plan_id]) => {
            delete_plan(db, project_id, plan_id)
        }
        ("POST", ["api", "projects", project_id, "plans", plan_id, "activate"]) => {
            activate(db, project_id, plan_id).map(|plan| json!({"plan":plan}))
        }
        ("GET", ["api", "projects", project_id, "plans", plan_id, "drafts"]) => {
            list_drafts(db, project_id, plan_id).map(|drafts| json!({"drafts":drafts}))
        }
        ("GET", ["api", "projects", project_id, "drafts", draft_id]) => {
            draft(db, project_id, draft_id).map(|draft| json!({"draft":draft}))
        }
        ("PATCH", ["api", "projects", project_id, "drafts", draft_id]) => {
            update_draft(db, project_id, draft_id, body).map(|draft| json!({"draft":draft}))
        }
        ("DELETE", ["api", "projects", project_id, "drafts", draft_id]) => {
            delete_draft(db, project_id, draft_id)
        }
        ("GET", ["api", "projects", project_id, "issues"]) => {
            list_issues(db, project_id, path).map(|issues| json!({"issues":issues}))
        }
        ("GET", ["api", "projects", project_id, "issues", issue_id]) => {
            issue(db, project_id, issue_id).map(|issue| json!({"issue":issue}))
        }
        ("PATCH", ["api", "projects", project_id, "issues", issue_id]) => {
            update_issue(db, project_id, issue_id, body).map(|issue| json!({"issue":issue}))
        }
        _ => return None,
    };
    Some(result)
}

fn project(db: &Connection, project_id: &str) -> Result<()> {
    one(
        db,
        "SELECT id FROM NovelProject WHERE id=?",
        &[json!(project_id)],
    )?;
    Ok(())
}

fn parse_json(value: &Value, field: &str, fallback: Value) -> Value {
    serde_json::from_str(value[field].as_str().unwrap_or("")).unwrap_or(fallback)
}

pub(crate) fn normalize_branch_mode(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim) {
        Some("free") => "free",
        _ => "follow_mainline",
    }
}

fn parse_branch_mode_input(body: &Value) -> Result<Option<&'static str>> {
    let Some(value) = body.get("branchMode") else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(Some("follow_mainline"));
    }
    match value.as_str().map(str::trim) {
        Some("follow_mainline") | Some("") => Ok(Some("follow_mainline")),
        Some("free") => Ok(Some("free")),
        _ => Err("分支模式无效，仅支持参照原著主线或自由分支。".into()),
    }
}

pub(crate) struct CreationSnapshot {
    pub start_chapter_id: Option<String>,
    pub start_chapter_number: Option<i64>,
    pub requirement: String,
    pub requirement_items: Value,
    pub branch_mode: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AutoFixMode {
    #[default]
    ErrorOnly,
    None,
    All,
}

impl AutoFixMode {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::ErrorOnly => "error_only",
            Self::None => "none",
            Self::All => "all",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreationWorkflowSettings {
    pub auto_fix_mode: AutoFixMode,
    pub batch_review: bool,
    pub batch_memory: bool,
    pub core_memory_first: bool,
    pub max_chapters_per_run: usize,
    pub target_draft_chars: usize,
    pub chapters_per_round: usize,
}

impl Default for CreationWorkflowSettings {
    fn default() -> Self {
        Self {
            auto_fix_mode: AutoFixMode::ErrorOnly,
            batch_review: true,
            batch_memory: true,
            core_memory_first: true,
            max_chapters_per_run: 30,
            target_draft_chars: 2000,
            chapters_per_round: 4,
        }
    }
}

impl CreationWorkflowSettings {
    pub(crate) fn patched(self, body: &Value) -> Result<Self> {
        fn field<T: DeserializeOwned>(body: &Value, name: &str, default: T) -> Result<T> {
            match body.get(name) {
                Some(value) => T::deserialize(value).map_err(|_| format!("字段格式无效：{name}")),
                None => Ok(default),
            }
        }

        let max_chapters_per_run = field(body, "maxChaptersPerRun", self.max_chapters_per_run)?;
        if !(1..=100).contains(&max_chapters_per_run) {
            return Err("单次续写章数上限须为 1 至 100 的整数。".into());
        }
        let target_draft_chars = field(body, "targetDraftChars", self.target_draft_chars)?;
        if !(1000..=6000).contains(&target_draft_chars) {
            return Err("正文目标字数须为 1000 至 6000 的整数。".into());
        }
        let chapters_per_round = field(body, "chaptersPerRound", self.chapters_per_round)?;
        if !(1..=10).contains(&chapters_per_round) {
            return Err("每轮章数须为 1 至 10 的整数。".into());
        }
        Ok(Self {
            chapters_per_round,
            auto_fix_mode: field(body, "autoFixMode", self.auto_fix_mode)?,
            batch_review: field(body, "batchReview", self.batch_review)?,
            batch_memory: field(body, "batchMemory", self.batch_memory)?,
            core_memory_first: field(body, "coreMemoryFirst", self.core_memory_first)?,
            max_chapters_per_run,
            target_draft_chars,
        })
    }
}

pub(crate) fn creation_workflow_settings(
    db: &Connection,
    project_id: &str,
) -> Result<CreationWorkflowSettings> {
    let row = creation_settings_row(db, project_id)?.unwrap_or(Value::Null);
    CreationWorkflowSettings::default().patched(&row)
}

pub(crate) fn creation_settings_row(db: &Connection, project_id: &str) -> Result<Option<Value>> {
    let mut row = query(
        db,
        "SELECT startChapterId,requirement,branchMode,updatedAt,autoFixMode,batchReview,batchMemory,
                coreMemoryFirst,maxChaptersPerRun,targetDraftChars,chaptersPerRound,requirementItemsJson,legacyRequirementMigrated FROM NativeCreationSettings WHERE projectId=?",
        &[json!(project_id)],
    )?
    .into_iter()
    .next();
    if let Some(row) = row.as_mut() {
        row["requirementItems"] = parse_json(row, "requirementItemsJson", json!([]));
        row.as_object_mut().unwrap().remove("requirementItemsJson");
        for field in ["batchReview", "batchMemory", "coreMemoryFirst", "legacyRequirementMigrated"] {
            row[field] = json!(row[field].as_i64() == Some(1));
        }
    }
    Ok(row)
}

pub(crate) fn persist_creation_settings(
    db: &Connection,
    project_id: &str,
    start_chapter_id: Option<&str>,
    requirement: &str,
    branch_mode: &str,
    workflow: CreationWorkflowSettings,
) -> Result<()> {
    execute(
        db,
        "INSERT INTO NativeCreationSettings(projectId,startChapterId,requirement,branchMode,updatedAt,
            autoFixMode,batchReview,batchMemory,coreMemoryFirst,maxChaptersPerRun,targetDraftChars,chaptersPerRound)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(projectId) DO UPDATE SET
            startChapterId=excluded.startChapterId,requirement=excluded.requirement,
            branchMode=excluded.branchMode,updatedAt=excluded.updatedAt,autoFixMode=excluded.autoFixMode,
            batchReview=excluded.batchReview,batchMemory=excluded.batchMemory,coreMemoryFirst=excluded.coreMemoryFirst,
            maxChaptersPerRun=excluded.maxChaptersPerRun,targetDraftChars=excluded.targetDraftChars,
            chaptersPerRound=excluded.chaptersPerRound",
        &[
            json!(project_id),
            json!(start_chapter_id),
            json!(requirement),
            json!(branch_mode),
            json!(now()),
            json!(workflow.auto_fix_mode.as_str()),
            json!(workflow.batch_review),
            json!(workflow.batch_memory),
            json!(workflow.core_memory_first),
            json!(workflow.max_chapters_per_run),
            json!(workflow.target_draft_chars),
            json!(workflow.chapters_per_round),
        ],
    )?;
    Ok(())
}

fn project_chapters(db: &Connection, project_id: &str) -> Result<Vec<Value>> {
    query(
        db,
        "SELECT id,rawTitle,normalizedIndex,sortOrder,splitMethod,flagsJson FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(project_id)],
    )
}

pub(crate) fn is_branch_start(
    chapters: &[Value],
    start_chapter_id: Option<&str>,
    start_chapter_number: Option<i64>,
) -> bool {
    if chapters.is_empty() {
        return false;
    }
    let last = chapters.last().unwrap();
    if let Some(start_id) = start_chapter_id {
        if let Some(pos) = chapters
            .iter()
            .position(|row| row["id"].as_str() == Some(start_id))
        {
            return pos + 1 < chapters.len();
        }
    }
    if let Some(start_num) = start_chapter_number.filter(|n| *n > 0) {
        let max_num = chapters
            .iter()
            .filter_map(|row| row["normalizedIndex"].as_i64())
            .max()
            .unwrap_or(0);
        if max_num > 0 && start_num < max_num {
            return true;
        }
    }
    let _ = last;
    false
}

fn is_monotonic_normalized(chapters: &[Value]) -> bool {
    let mut prev = 0i64;
    for row in chapters {
        let Some(num) = row["normalizedIndex"].as_i64().filter(|n| *n > 0) else {
            return false;
        };
        if num <= prev {
            return false;
        }
        prev = num;
    }
    true
}

pub(crate) fn effective_chapter_number(chapters: &[Value], pos: usize) -> Option<i64> {
    let row = chapters.get(pos)?;
    if is_monotonic_normalized(chapters) {
        row["normalizedIndex"].as_i64()
    } else {
        Some((pos + 1) as i64)
    }
}

pub(crate) fn ending_number(chapters: &[Value]) -> i64 {
    chapters.len().checked_sub(1)
        .and_then(|pos| effective_chapter_number(chapters, pos))
        .unwrap_or(0)
}

pub(crate) fn creation_snapshot(db: &Connection, project_id: &str) -> Result<CreationSnapshot> {
    let chapters = project_chapters(db, project_id)?;
    let settings = query(
        db,
        "SELECT requirement,requirementItemsJson FROM NativeCreationSettings WHERE projectId=?",
        &[json!(project_id)],
    )?;
    let requirement = settings.first()
        .and_then(|row| row["requirement"].as_str())
        .unwrap_or("").trim().to_owned();
    let last = chapters.len().checked_sub(1);
    Ok(CreationSnapshot {
        start_chapter_id: chapters.last().and_then(|c| c["id"].as_str()).map(str::to_owned),
        start_chapter_number: last.and_then(|pos| effective_chapter_number(&chapters, pos)),
        requirement,
        requirement_items: settings.first().map(|row| parse_json(row, "requirementItemsJson", json!([]))).unwrap_or(json!([])),
        branch_mode: "free".into(),
    })
}

fn get_creation_settings(db: &Connection, project_id: &str) -> Result<Value> {
    project(db, project_id)?;
    let chapters = project_chapters(db, project_id)?;
    let saved = creation_settings_row(db, project_id)?;
    let workflow =
        CreationWorkflowSettings::default().patched(saved.as_ref().unwrap_or(&Value::Null))?;
    let configured_id = saved
        .as_ref()
        .and_then(|row| row["startChapterId"].as_str())
        .filter(|s| !s.is_empty());
    let requirement = saved
        .as_ref()
        .and_then(|row| row["requirement"].as_str())
        .unwrap_or("");
    let branch_mode = normalize_branch_mode(
        saved
            .as_ref()
            .and_then(|row| row["branchMode"].as_str()),
    );
    let updated_at = saved
        .as_ref()
        .map(|row| row["updatedAt"].clone())
        .unwrap_or(Value::Null);
    let selected = configured_id
        .and_then(|cid| chapters.iter().find(|row| row["id"].as_str() == Some(cid)))
        .or_else(|| chapters.last());
    let missing = configured_id.is_some()
        && !chapters
            .iter()
            .any(|row| row["id"].as_str() == configured_id);
    let is_last = selected
        .zip(chapters.last())
        .is_none_or(|(s, last)| s["id"] == last["id"]);
    Ok(json!({
        "creation": {
            "startChapterId": selected.and_then(|row| row["id"].as_str()),
            "configuredStartChapterId": configured_id,
            "startChapterNumber": selected.and_then(|row| row["normalizedIndex"].as_i64()),
            "startChapterTitle": selected.map(crate::chapter_titles::original_title),
            "isDefaultLastChapter": configured_id.is_none() || is_last,
            "startChapterMissing": missing,
            "requirement": requirement,
            "requirementItems": saved.as_ref().map(|row| row["requirementItems"].clone()).unwrap_or(json!([])),
            "legacyRequirementMigrated": saved.as_ref().is_some_and(|row| row["legacyRequirementMigrated"] == true),
            "chaptersPerRound": workflow.chapters_per_round,
            "branchMode": branch_mode,
            "autoFixMode": workflow.auto_fix_mode.as_str(),
            "batchReview": workflow.batch_review,
            "batchMemory": workflow.batch_memory,
            "coreMemoryFirst": workflow.core_memory_first,
            "maxChaptersPerRun": workflow.max_chapters_per_run,
            "targetDraftChars": workflow.target_draft_chars,
            "updatedAt": updated_at,
        }
    }))
}

fn save_creation_settings(db: &mut Connection, project_id: &str, body: &Value) -> Result<Value> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    project(&tx, project_id)?;
    let existing = creation_settings_row(&tx, project_id)?;
    let workflow = CreationWorkflowSettings::default()
        .patched(existing.as_ref().unwrap_or(&Value::Null))?
        .patched(body)?;
    let start_chapter_id: Option<String> = if body.get("startChapterId").is_some() {
        if body["startChapterId"].is_null() {
            None
        } else {
            let value = body["startChapterId"]
                .as_str()
                .ok_or("创作起点格式无效。")?
                .trim();
            if value.is_empty() {
                None
            } else {
                one(
                    &tx,
                    "SELECT id FROM Chapter WHERE id=? AND projectId=?",
                    &[json!(value), json!(project_id)],
                )
                .map_err(|_| "所选创作起点章节不存在或不属于当前项目。".to_string())?;
                Some(value.to_string())
            }
        }
    } else {
        existing
            .as_ref()
            .and_then(|row| row["startChapterId"].as_str())
            .map(str::to_string)
    };
    let requirement: String = if body.get("requirement").is_some() {
        if body["requirement"].is_null() {
            String::new()
        } else {
            trimmed_text(body, "requirement")?.to_owned()
        }
    } else {
        existing
            .as_ref()
            .and_then(|row| row["requirement"].as_str())
            .unwrap_or("")
            .to_string()
    };
    let branch_mode = parse_branch_mode_input(body)?.unwrap_or_else(|| {
        normalize_branch_mode(
            existing
                .as_ref()
                .and_then(|row| row["branchMode"].as_str()),
        )
    });
    persist_creation_settings(
        &tx,
        project_id,
        start_chapter_id.as_deref(),
        &requirement,
        branch_mode,
        workflow,
    )?;
    persist_creation_items(&tx, project_id, body)?;
    let mut response = get_creation_settings(&tx, project_id)?;
    if let Some(edit) = body.get("plan") {
        let plan_id = edit["id"].as_str().ok_or("请选择要修改的方向。")?;
        let version = edit["version"].as_i64().ok_or("缺少方向版本。")?;
        let mut patch = edit.clone();
        patch["expectedVersion"] = json!(version);
        if body.get("requirement").is_some() {
            patch["creationRequirement"] = json!(requirement);
        }
        response["plan"] = update_plan_in_transaction(&tx, project_id, plan_id, &patch)?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(response)
}

fn plan_view(mut row: Value, draft_count: i64, first: i64, chapters: &[Value]) -> Value {
    row["outline"] = parse_json(&row, "outlineJson", json!([]));
    row["firstChapterNumber"] = json!(first);
    if let Some(items) = row["outline"].as_array_mut() {
        for item in items { item["chapterNumber"] = json!(first + item["index"].as_i64().unwrap_or(1) - 1); item["title"] = json!(crate::chapter_titles::display_title(&item["title"])); }
    }
    row["relatedThreads"] = parse_json(&row, "relatedThreadsJson", json!([]));
    row["draftCount"] = json!(draft_count);
    let start_id = row["startChapterId"].as_str().map(str::to_string);
    let start_num = row["startChapterNumber"].as_i64().filter(|n| *n > 0);
    let start_title = start_id
        .as_deref()
        .and_then(|cid| chapters.iter().find(|c| c["id"].as_str() == Some(cid)))
        .map(crate::chapter_titles::original_title);
    row["startChapterTitle"] = json!(start_title);
    row["creationRequirement"] = json!(row["creationRequirement"].as_str().unwrap_or(""));
    row["branchMode"] = json!(normalize_branch_mode(row["branchMode"].as_str()));
    row["refEndChapterNumber"] = row["refEndChapterNumber"]
        .as_i64()
        .filter(|n| *n > 0)
        .map(|n| json!(n))
        .unwrap_or(Value::Null);
    row["isBranch"] = json!(row["continuationScope"] != "project_end" && is_branch_start(chapters, start_id.as_deref(), start_num));
    row["requirementItems"] = parse_json(&row, "requirementItemsJson", json!([]));
    row["directionItems"] = parse_json(&row, "directionItemsJson", json!([]));
    row["arcProgress"] = parse_json(&row, "arcProgressJson", Value::Null);
    row["legacyMigrated"] = json!(row["legacyMigrated"] == 1);
    for field in ["outlineJson", "relatedThreadsJson", "requirementItemsJson", "directionItemsJson", "arcProgressJson"] {
        row.as_object_mut().unwrap().remove(field);
    }
    row
}

pub(crate) fn plan(db: &Connection, project_id: &str, plan_id: &str) -> Result<Value> {
    let mut row = one(
        db,
        "SELECT * FROM ContinuationPlan WHERE id=? AND projectId=?",
        &[json!(plan_id), json!(project_id)],
    )?;
    row["workId"] = crate::works::direction_work(db, plan_id)?;
    let count = query(
        db,
        "SELECT COUNT(*) AS count FROM DraftChapter WHERE planId=?",
        &[json!(plan_id)],
    )?[0]["count"]
        .as_i64()
        .unwrap_or(0);
    let chapters = project_chapters(db, project_id)?;
    Ok(plan_view(row, count, crate::chapter_titles::plan_first(db, plan_id)?, &chapters))
}

fn list_plans(db: &Connection, project_id: &str) -> Result<Vec<Value>> {
    project(db, project_id)?;
    let chapters = project_chapters(db, project_id)?;
    let counts=query(db,"SELECT planId,COUNT(*) AS count FROM DraftChapter WHERE projectId=? AND planId IS NOT NULL GROUP BY planId",
        &[json!(project_id)])?.into_iter().filter_map(|row|Some((row["planId"].as_str()?.to_string(),row["count"].as_i64()?)))
        .collect::<HashMap<_,_>>();
    Ok(query(db,"SELECT * FROM ContinuationPlan WHERE projectId=? ORDER BY CASE WHEN status='active' THEN 0 ELSE 1 END,createdAt DESC",
        &[json!(project_id)])?.into_iter().map(|mut row|{
            let count=counts.get(row["id"].as_str().unwrap_or("")).copied().unwrap_or(0);
            let first = crate::chapter_titles::plan_first(db, row["id"].as_str().unwrap_or(""))?;
            row["workId"] = crate::works::direction_work(db, row["id"].as_str().unwrap_or(""))?;
            Ok(plan_view(row,count,first,&chapters))
        }).collect::<Result<Vec<_>>>()?)
}

fn trimmed_text<'a>(body: &'a Value, field: &str) -> Result<&'a str> {
    body[field]
        .as_str()
        .map(str::trim)
        .ok_or_else(|| format!("字段格式无效：{field}"))
}

fn text(body: &Value, field: &str, max: usize) -> Result<String> {
    let value = trimmed_text(body, field)?;
    if value.encode_utf16().count() > max {
        return Err(format!("字段过长：{field}"));
    }
    Ok(value.into())
}

fn patched_flag(body: &Value, field: &str, default: bool) -> Result<bool> {
    body.get(field)
        .map(|value| value.as_bool().ok_or_else(|| format!("字段格式无效：{field}")))
        .transpose()
        .map(|value| value.unwrap_or(default))
}

fn item_strength(field: &str, kind: &str, strength: Option<&str>) -> Result<&'static str> {
    match (field, kind) {
        ("requirementItems", "must_preserve" | "redline")
        | ("directionItems", "must_write" | "closing_goal") => Ok("hard"),
        ("requirementItems", "source_reference" | "style_preference")
        | ("directionItems", "theme" | "starting_point" | "rough_arc") => Ok("reference"),
        (_, "custom") => match strength {
            Some("hard") => Ok("hard"),
            Some("reference") | None => Ok("reference"),
            _ => Err("条目强度无效。".into()),
        },
        _ => Err(format!("条目类型无效：{kind}")),
    }
}

fn patched_items(body: &Value, field: &str, default: &Value) -> Result<Value> {
    let Some(value) = body.get(field) else {
        return Ok(default.clone());
    };
    let rows = value.as_array().ok_or_else(|| format!("字段格式无效：{field}"))?;
    let mut ids = std::collections::HashSet::new();
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let id = trimmed_text(row, "id")?;
        let kind = trimmed_text(row, "kind")?;
        let content = trimmed_text(row, "content")?;
        if id.is_empty() || content.is_empty() || !ids.insert(id) {
            return Err("条目须有唯一编号及非空内容。".into());
        }
        let strength = row.get("strength")
            .map(|value| value.as_str().ok_or("条目强度无效。"))
            .transpose()?;
        let mut item = json!({"id":id,"kind":kind,"content":content,
            "strength":item_strength(field, kind, strength)?});
        if row.get("label").is_some_and(|value| !value.is_null()) {
            item["label"] = json!(trimmed_text(row, "label")?);
        }
        items.push(item);
    }
    Ok(json!(items))
}

pub(crate) fn persist_creation_items(db: &Connection, project_id: &str, body: &Value) -> Result<()> {
    let items = body.get("requirementItems")
        .map(|_| patched_items(body, "requirementItems", &Value::Null))
        .transpose()?;
    let migrated = body.get("legacyRequirementMigrated")
        .map(|_| patched_flag(body, "legacyRequirementMigrated", false))
        .transpose()?;
    execute(db, "UPDATE NativeCreationSettings SET requirementItemsJson=COALESCE(?,requirementItemsJson),
        legacyRequirementMigrated=COALESCE(?,legacyRequirementMigrated) WHERE projectId=?",
        &[json!(items.map(|items| items.to_string())), json!(migrated), json!(project_id)])?;
    Ok(())
}

pub(crate) fn save_plan_items(
    db: &Connection, plan_id: &str, body: &Value, requirements: &Value,
) -> Result<()> {
    let requirements = patched_items(body, "requirementItems", requirements)?;
    let directions = patched_items(body, "directionItems", &json!([]))?;
    let migrated = patched_flag(body, "legacyMigrated", false)?;
    execute(db, "UPDATE ContinuationPlan SET requirementItemsJson=?,directionItemsJson=?,legacyMigrated=? WHERE id=?",
        &[json!(requirements.to_string()), json!(directions.to_string()), json!(migrated), json!(plan_id)])?;
    Ok(())
}

pub(crate) fn initialize_arc_progress(db: &Connection, project: &str, plan: &str) -> Result<()> {
    rebuild_arc_progress(db, project, plan, None, false)
}

pub(crate) fn pending_goal(content: &str, kind: &Value) -> Value {
    let content = content.trim();
    let title = content.split_once(['：', ':'])
        .map(|(title, _)| title.trim())
        .filter(|title| (2..=36).contains(&title.chars().count()))
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let prefix = content.chars().take(32).collect::<String>();
            if prefix.len() < content.len() { format!("{prefix}…") } else { prefix }
        });
    let mut goal = json!({"title":title});
    if let Some(kind) = kind.as_str() {
        goal["kind"] = json!(kind);
    }
    if title != content {
        goal["note"] = json!(content);
    }
    goal
}

pub(crate) fn rebuild_arc_progress(
    db: &Connection, project: &str, plan: &str, before_index: Option<i64>, sync: bool,
) -> Result<()> {
    let guidance = crate::context::CreationGuidance::load(db, project, Some(plan))?;
    let mut progress = guidance.progress;
    if progress.is_object() && !sync {
        return Ok(());
    }
    if !progress.is_object() {
        let directions = guidance.directions.as_array().into_iter().flatten();
        let trajectory = directions.clone()
            .filter(|item| item["kind"] == "rough_arc")
            .filter_map(|item| item["content"].as_str()).collect::<Vec<_>>().join("\n");
        let pending = directions.filter(|item| item["strength"] == "hard")
            .map(|item| pending_goal(item["content"].as_str().unwrap_or(""), &item["kind"]))
            .collect::<Vec<_>>();
        let trajectory = if trajectory.is_empty() && !guidance.legacy_migrated {
            guidance.summary
        } else {
            trajectory
        };
        progress = json!({"roughTrajectory":trajectory, "pendingGoals":pending});
    }
    progress["completedNodes"] = json!(historical_nodes(db, project, plan, before_index)?);
    progress["updatedAt"] = json!(chrono::Utc::now().to_rfc3339());
    execute(db, "UPDATE ContinuationPlan SET arcProgressJson=?,updatedAt=? WHERE projectId=? AND id=?",
        &[json!(progress.to_string()),json!(now()),json!(project),json!(plan)])?;
    Ok(())
}

fn historical_nodes(db: &Connection, project: &str, plan: &str, before_index: Option<i64>) -> Result<Vec<Value>> {
    let mut drafts = crate::draft_tasks::scoped_drafts(db, project, plan, None, &Value::Null)?;
    drafts.retain(|draft| draft["index"].as_i64().is_some_and(|index| before_index.is_none_or(|end| index < end)));
    if drafts.is_empty() {
        return Ok(Vec::new());
    }
    let first = crate::chapter_titles::plan_first(db, plan)?;
    let mut drafts = drafts.into_iter().filter_map(|draft| {
        let index = draft["index"].as_i64()?;
        Some((first + index - 1, crate::chapter_titles::display_title(&draft["title"])))
    }).collect::<Vec<_>>();
    let summaries = query(db,
        "SELECT m.title,m.content,p.draftIndex,p.minIndex,p.maxIndex FROM MemoryEntry m
           LEFT JOIN (
              SELECT p.key,p.projectId,p.planId,d.\"index\" AS draftIndex,
                     json_extract(r.inputRangeJson,'$.payload.minIndex') AS minIndex,
                     json_extract(r.inputRangeJson,'$.payload.maxIndex') AS maxIndex,
                     ROW_NUMBER() OVER (PARTITION BY p.projectId,p.planId,p.key ORDER BY p.updatedAt DESC,p.rowid DESC) AS rank
              FROM MemoryProposal p JOIN DraftChapter d ON d.id=p.draftId
              LEFT JOIN AnalysisRun r ON r.id=p.runId
              WHERE p.projectId=?1 AND p.planId=?2 AND p.category='summary' AND p.state='accepted'
           ) p ON p.key=m.key AND p.projectId=m.projectId AND p.planId=m.planId AND p.rank=1
         WHERE m.projectId=?1 AND m.planId=?2 AND m.category='summary' AND m.isCurrent=1
         ORDER BY CASE WHEN m.key GLOB 'arc:[0-9]*' THEN CAST(substr(m.key,5) AS INTEGER) END,
                  m.key,m.createdAt,m.rowid",
        &[json!(project),json!(plan)])?;
    let mut nodes = Vec::new();
    for (offset, summary) in summaries.iter().enumerate() {
        let title = summary["title"].as_str().filter(|title| !title.trim().is_empty()).unwrap_or("卷摘要");
        let content = summary["content"].as_str().unwrap_or("");
        let anchor = summary["maxIndex"].as_i64().or_else(|| summary["draftIndex"].as_i64());
        if before_index.zip(anchor).is_some_and(|(end, anchor)| anchor >= end) {
            continue;
        }
        let span = anchor.map(|max| {
            let min = summary["minIndex"].as_i64().map_or(i64::MIN, |min| first + min - 1);
            (min, first + max - 1)
        }).or_else(|| chapter_span(title)).or_else(|| chapter_span(content));
        let mut chapters = Vec::new();
        if let Some((min, max)) = span {
            drafts.retain(|(number, _)| {
                if (min..=max).contains(number) {
                    chapters.push(*number);
                    false
                } else {
                    true
                }
            });
        } else {
            let count = drafts.len().div_ceil(summaries.len() - offset).min(6);
            chapters.extend(drafts.drain(..count).map(|(number, _)| number));
        }
        if !chapters.is_empty() {
            nodes.push(json!({"title":title,"chapterNumbers":chapters,"summary":content}));
        }
    }
    for group in drafts.chunks(6) {
        let numbers = group.iter().map(|(number, _)| *number).collect::<Vec<_>>();
        let titles = group.iter().map(|(number, title)| format!("第 {number} 章《{title}》"))
            .collect::<Vec<_>>().join("、");
        nodes.push(json!({"title":format!("第 {}–{} 章", numbers[0], numbers[numbers.len()-1]),
            "chapterNumbers":numbers,"summary":titles}));
    }
    nodes.sort_by_key(|node| node["chapterNumbers"][0].as_i64());
    Ok(nodes)
}

fn chapter_span(text: &str) -> Option<(i64, i64)> {
    let mut numbers = text.match_indices('第').filter_map(|(offset, _)| {
        let tail = &text[offset + '第'.len_utf8()..];
        let chapter = tail.split_once('章')?.0;
        let parts = chapter.split(['-', '–', '—', '至', '到', '~', '～']);
        parts.map(|part| part.trim().parse::<i64>().ok().filter(|n| *n > 0))
            .collect::<Option<Vec<_>>>()
    }).flatten();
    let first = numbers.next()?;
    Some(numbers.fold((first,first), |(min,max), n| (min.min(n),max.max(n))))
}

fn migration_preview(db: &Connection, project_id: &str, plan_id: &str) -> Result<Value> {
    let plan = one(db, "SELECT creationRequirement,summary FROM ContinuationPlan WHERE id=? AND projectId=?",
        &[json!(plan_id), json!(project_id)])?;
    let project = creation_settings_row(db, project_id)?.unwrap_or(Value::Null);
    let requirement = plan["creationRequirement"].as_str().filter(|s| !s.trim().is_empty())
        .or_else(|| project["requirement"].as_str()).unwrap_or("");
    let summary = plan["summary"].as_str().unwrap_or("");
    let requirement_kinds: &[(&str, &[&str])] = &[
        ("redline", &["红线", "禁止", "不要", "不可"]),
        ("must_preserve", &["必须保留", "保留", "维持"]),
        ("style_preference", &["文风", "口吻", "视角"]),
        ("source_reference", &["原著", "参照", "对照"]),
    ];
    let direction_kinds: &[(&str, &[&str])] = &[
        ("theme", &["主题"]),
        ("starting_point", &["起点"]),
        ("must_write", &["必写"]),
        ("closing_goal", &["收束", "结局", "接回"]),
    ];
    let split = |raw: &str, field: &str, kinds: &[(&str, &[&str])], fallback: &str| {
        raw.split(['\n', '；', ';', '。', '•', '●'])
            .map(|s| {
                let s = s.trim().trim_start_matches(['-', '*', '·', ' ']);
                let rest = s.trim_start_matches(|c: char| c.is_ascii_digit());
                if rest.len() < s.len() && rest.starts_with(['.', '、', ')', '）']) {
                    rest[rest.char_indices().nth(1).map_or(rest.len(), |(i, _)| i)..].trim()
                } else {
                    s
                }
            })
            .filter(|s| !s.is_empty())
            .enumerate()
            .map(|(i, content)| {
                let kind = kinds.iter().find(|(_, words)| words.iter().any(|word| content.contains(word)))
                    .map_or(fallback, |(kind, _)| *kind);
                json!({"id":format!("legacy-{field}-{}", i + 1), "kind":kind, "content":content,
                    "strength":item_strength(field, kind, None).expect("known migration kind")})
            }).collect::<Vec<_>>()
    };
    Ok(json!({
        "requirementCandidates":split(requirement, "requirementItems", requirement_kinds, "custom"),
        "directionCandidates":split(summary, "directionItems", direction_kinds, "rough_arc"),
        "legacyRequirement":requirement, "legacySummary":summary,
    }))
}

fn create_plan(db: &mut Connection, project_id: &str, body: &Value) -> Result<Value> {
    project(db, project_id)?;
    let directions = patched_items(body, "directionItems", &json!([]))?;
    let summary = if body["summary"].is_null() { String::new() } else { text(body, "summary", 10000)? };
    if summary.is_empty() && directions == json!([]) {
        return Err("请填写方向说明。".into());
    }
    let name = body["direction"].as_str().unwrap_or("").trim();
    if name.encode_utf16().count() > 300 {
        return Err("方向名称最多 300 字。".into());
    }
    let direction = if name.is_empty() {
        let fallback = if summary.is_empty() {
            directions[0]["label"].as_str().unwrap_or_else(|| directions[0]["content"].as_str().unwrap_or(""))
        } else { &summary };
        fallback
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(30)
            .collect::<String>()
    } else {
        name.into()
    };
    let related = if let Some(source_id) = body["sourcePlanId"].as_str() {
        let source = one(
            db,
            "SELECT relatedThreadsJson FROM ContinuationPlan WHERE id=? AND projectId=?",
            &[json!(source_id), json!(project_id)],
        )?;
        source["relatedThreadsJson"]
            .as_str()
            .unwrap_or("[]")
            .to_string()
    } else {
        "[]".into()
    };
    let selected = body["select"] == true;
    let plan_id = id();
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let snapshot = creation_snapshot(&tx, project_id)?;
    if selected {
        execute(&tx,"UPDATE ContinuationPlan SET status='draft',updatedAt=? WHERE projectId=? AND status='active'",
        &[json!(now()),json!(project_id)])?;
    }
    execute(&tx,"INSERT INTO ContinuationPlan(continuationScope,id,projectId,direction,summary,outlineJson,relatedThreadsJson,status,version,startChapterId,startChapterNumber,creationRequirement,branchMode,createdAt,updatedAt) VALUES('project_end',?,?,?,?,'[]',?,?,1,?,?,?,?,?,?)",
        &[json!(plan_id),json!(project_id),json!(direction),json!(summary),json!(related),
            json!(if selected{"active"}else{"draft"}),json!(snapshot.start_chapter_id),json!(snapshot.start_chapter_number),json!(snapshot.requirement),json!(snapshot.branch_mode),json!(now()),json!(now())])?;
    save_plan_items(&tx, &plan_id, body, &snapshot.requirement_items)?;
    if let Some(start_number) = snapshot.start_chapter_number.filter(|n| *n > 0) {
        crate::chapter_titles::save_plan(&tx, &plan_id, start_number + 1)?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    plan(db, project_id, &plan_id)
}

fn normalize_outline(raw: &Value) -> Result<Value> {
    let rows = if let Some(rows) = raw.as_array() {
        rows.clone()
    } else if let Some(text) = raw.as_str() {
        serde_json::from_str::<Value>(text)
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    } else {
        return Err("章纲格式无效。".into());
    };
    if rows.len() > 1000 {
        return Err("章纲条目过多。".into());
    }
    let mut clean = Vec::new();
    for item in rows {
        if item["title"].as_str().unwrap_or("").trim().is_empty() {
            continue;
        }
        let title = crate::chapter_titles::display_title(&item["title"]);
        if title.encode_utf16().count() > 200 {
            return Err("章纲标题过长。".into());
        }
        let summary = item["summary"].as_str().unwrap_or("").trim();
        if summary.encode_utf16().count() > 10000 {
            return Err("章纲内容过长。".into());
        }
        let strings = |field: &str| -> Vec<String> {
            item[field]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .take(100)
                .map(str::to_string)
                .collect()
        };
        let source_relation = match item["sourceRelation"].as_str().map(str::trim) {
            Some("follow") => Some("follow"),
            Some("adapt") => Some("adapt"),
            Some("original") => Some("original"),
            _ => None,
        };
        let original_ref = item["originalChapterRef"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(120).collect::<String>());
        let mut entry = json!({
            "index": clean.len() + 1,
            "title": title,
            "summary": summary,
            "beats": strings("beats"),
            "relatedThreads": strings("relatedThreads"),
        });
        if let Some(rel) = source_relation {
            entry["sourceRelation"] = json!(rel);
        }
        if let Some(oref) = original_ref {
            entry["originalChapterRef"] = json!(oref);
        }
        clean.push(entry);
    }
    Ok(json!(clean))
}

pub fn update_plan(
    db: &mut Connection,
    project_id: &str,
    plan_id: &str,
    body: &Value,
) -> Result<Value> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let result = update_plan_in_transaction(&tx, project_id, plan_id, body)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(result)
}

pub(crate) fn update_plan_in_transaction(
    db: &Connection,
    project_id: &str,
    plan_id: &str,
    body: &Value,
) -> Result<Value> {
    let current = plan(db, project_id, plan_id)?;
    if let Some(expected) = body["expectedVersion"].as_i64() {
        if current["version"] != expected {
            return Err("该方向已发生变化，请刷新后重新编辑。".into());
        }
    }
    let direction = if body.get("direction").is_some() {
        let value = text(body, "direction", 300)?;
        if value.is_empty() {
            return Err("方向说明不能为空。".into());
        }
        value
    } else {
        current["direction"].as_str().unwrap_or("").into()
    };
    let summary = if body.get("summary").is_some() {
        if body["summary"].is_null() {
            None
        } else {
            let value = text(body, "summary", 10000)?;
            if value.is_empty() {
                return Err("方向说明不能为空。".into());
            }
            Some(value)
        }
    } else {
        current["summary"].as_str().map(str::to_string)
    };
    let direction_changed = current["direction"] != direction;
    if direction_changed
        && (current["outline"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty())
            || current["draftCount"].as_i64().unwrap_or(0) > 0)
    {
        return Err("该方向已有章纲或草稿，请另存为新方向。".into());
    }
    let requirement = match body.get("creationRequirement") {
        Some(Value::Null) => "",
        Some(_) => trimmed_text(body, "creationRequirement")?,
        None => current["creationRequirement"].as_str().unwrap_or(""),
    };
    let outline = if let Some(raw) = body.get("outline") {
        let mut outline = normalize_outline(raw)?;
        if current["continuationScope"] == "project_end" {
            for item in outline.as_array_mut().into_iter().flatten() {
                if let Some(fields) = item.as_object_mut() {
                    fields.remove("sourceRelation");
                    fields.remove("originalChapterRef");
                }
            }
        }
        (outline != normalize_outline(&current["outline"])?).then_some(outline)
    } else {
        None
    };
    let related = if let Some(raw) = body.get("relatedThreads") {
        let value = if let Some(text) = raw.as_str() {
            serde_json::from_str::<Value>(text).unwrap_or(json!([]))
        } else {
            raw.clone()
        };
        let rows = value.as_array().ok_or("关联线索格式无效。")?;
        json!(rows
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .take(100)
            .collect::<Vec<_>>())
    } else {
        current["relatedThreads"].clone()
    };
    let selected = body["select"] == true;
    if selected {
        execute(db,"UPDATE ContinuationPlan SET status='draft',updatedAt=? WHERE projectId=? AND id<>? AND status='active'",
        &[json!(now()),json!(project_id),json!(plan_id)])?;
    }
    let status = if selected {
        "active"
    } else {
        current["status"].as_str().unwrap_or("draft")
    };
    let ref_end = if current["continuationScope"] == "project_end" {
        None
    } else if let Some(raw) = body.get("refEndChapterNumber") {
        if raw.is_null() {
            None
        } else {
            let n = raw.as_i64().filter(|n| *n > 0).ok_or("对照原著进度章号无效。")?;
            Some(n)
        }
    } else {
        current["refEndChapterNumber"].as_i64().filter(|n| *n > 0)
    };
    let requirements = patched_items(body, "requirementItems", &current["requirementItems"])?;
    let directions = patched_items(body, "directionItems", &current["directionItems"])?;
    let migrated = patched_flag(body, "legacyMigrated", current["legacyMigrated"] == true)?;
    let items_changed = requirements != current["requirementItems"] || directions != current["directionItems"];
    let material = items_changed || current["legacyMigrated"] != migrated || direction_changed
        || current["summary"] != json!(summary)
        || current["creationRequirement"] != requirement
        || outline.is_some()
        || related != current["relatedThreads"]
        || ref_end != current["refEndChapterNumber"].as_i64().filter(|n| *n > 0)
        || selected;
    if outline
        .as_ref()
        .and_then(Value::as_array)
        .is_some_and(|rows| !rows.is_empty())
    {
        crate::chapter_titles::save_plan(
            db,
            plan_id,
            current["firstChapterNumber"].as_i64().unwrap_or(1),
        )?;
    }
    if material {
        execute(
            db,
            "UPDATE ContinuationPlan SET direction=?,summary=?,creationRequirement=?,
                outlineJson=COALESCE(?,outlineJson),relatedThreadsJson=?,status=?,refEndChapterNumber=?,
                requirementItemsJson=?,directionItemsJson=?,legacyMigrated=?,
                version=version+1,updatedAt=? WHERE id=?",
            &[
                json!(direction), json!(summary), json!(requirement),
                json!(outline.map(|outline| outline.to_string())), json!(related.to_string()),
                json!(status), json!(ref_end), json!(requirements.to_string()), json!(directions.to_string()),
                json!(migrated), json!(now()), json!(plan_id),
            ],
        )?;
    }
    if items_changed || current["summary"] != json!(summary) || current["creationRequirement"] != requirement {
        invalidate_checks(db, project_id, plan_id)?;
    }
    plan(db, project_id, plan_id)
}

fn activate(db: &mut Connection, project_id: &str, plan_id: &str) -> Result<Value> {
    plan(db, project_id, plan_id)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    execute(&tx,"UPDATE ContinuationPlan SET status='draft',updatedAt=? WHERE projectId=? AND status='active' AND id<>?",
        &[json!(now()),json!(project_id),json!(plan_id)])?;
    execute(
        &tx,
        "UPDATE ContinuationPlan SET status='active',updatedAt=? WHERE id=?",
        &[json!(now()), json!(plan_id)],
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    plan(db, project_id, plan_id)
}

fn delete_plan(db: &mut Connection, project_id: &str, plan_id: &str) -> Result<Value> {
    plan(db, project_id, plan_id)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    execute(
        &tx,
        "DELETE FROM MemoryProposal WHERE projectId=? AND layer='creation' AND planId=?",
        &[json!(project_id), json!(plan_id)],
    )?;
    execute(
        &tx,
        "DELETE FROM MemoryEntry WHERE projectId=? AND layer='creation' AND planId=?",
        &[json!(project_id), json!(plan_id)],
    )?;
    execute(
        &tx,
        "DELETE FROM DraftChapter WHERE projectId=? AND planId=?",
        &[json!(project_id), json!(plan_id)],
    )?;
    execute(
        &tx,
        "DELETE FROM ContinuationPlan WHERE id=?",
        &[json!(plan_id)],
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(json!({"deleted":true}))
}

fn draft_view(db: &Connection, mut row: Value) -> Result<Value> {
    row["chapterNumber"] = json!(crate::chapter_titles::draft_number(db, &row)?);
    row["title"] = json!(crate::chapter_titles::display_title(&row["title"]));
    row["outlineItem"] = parse_json(&row, "outlineItemJson", Value::Null);
    row["continuityCheckedAt"] =
        parse_json(&row, "continuityCheckJson", json!({}))["checkedAt"].clone();
    for field in ["outlineItemJson", "continuityCheckJson"] {
        row.as_object_mut().unwrap().remove(field);
    }
    Ok(row)
}

fn draft(db: &Connection, project_id: &str, draft_id: &str) -> Result<Value> {
    let row = one(
        db,
        "SELECT * FROM DraftChapter WHERE id=? AND projectId=?",
        &[json!(draft_id), json!(project_id)],
    )?;
    draft_view(db, row)
}

fn list_drafts(db: &Connection, project_id: &str, plan_id: &str) -> Result<Vec<Value>> {
    plan(db, project_id, plan_id)?;
    Ok(query(
        db,
        "SELECT * FROM DraftChapter WHERE projectId=? AND planId=? ORDER BY \"index\"",
        &[json!(project_id), json!(plan_id)],
    )?
    .into_iter()
    .map(|row| draft_view(db, row))
    .collect::<Result<Vec<_>>>()?)
}

fn update_draft(
    db: &mut Connection,
    project_id: &str,
    draft_id: &str,
    body: &Value,
) -> Result<Value> {
    let current = draft(db, project_id, draft_id)?;
    if body.get("expectedVersion").is_some() && body["expectedVersion"] != current["version"] {
        return Err("正文已更新，请重新打开本章后编辑。".into());
    }
    let title = if body.get("title").is_some() {
        if body["title"].is_null() {
            None
        } else {
            let value = crate::chapter_titles::clean(&text(body, "title", 200)?);
            (!value.is_empty()).then_some(value)
        }
    } else {
        current["title"].as_str().map(str::to_string)
    };
    let content = if body.get("content").is_some() {
        let value = text(body, "content", 200000)?;
        if value.is_empty() {
            return Err("草稿正文不能为空。".into());
        }
        value
    } else {
        current["content"].as_str().unwrap_or("").into()
    };
    let changed = body.get("content").is_some();
    let tx = db.transaction().map_err(|e| e.to_string())?;
    execute(&tx,"UPDATE DraftChapter SET title=?,content=?,version=version+1,memoryUpdateStatus=?,updatedAt=? WHERE id=?",
        &[json!(title),json!(content),json!(if changed{"none"}else{current["memoryUpdateStatus"].as_str().unwrap_or("none")}),
            json!(now()),json!(draft_id)])?;
    if changed {
        invalidate_draft_checks(&tx, project_id, draft_id, current["planId"].as_str())?;
        execute(
            &tx,
            "DELETE FROM MemoryProposal WHERE draftId=? AND state='pending'",
            &[json!(draft_id)],
        )?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    draft(db, project_id, draft_id)
}

fn delete_draft(db: &Connection, project_id: &str, draft_id: &str) -> Result<Value> {
    let current = draft(db, project_id, draft_id)?;
    let tx = db.unchecked_transaction().map_err(|e| e.to_string())?;
    invalidate_draft_checks(&tx, project_id, draft_id, current["planId"].as_str())?;
    execute(
        &tx,
        "DELETE FROM DraftChapter WHERE id=?",
        &[json!(draft_id)],
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(json!({"deleted":true}))
}

fn issue_view(mut row: Value) -> Value {
    row["evidence"] = parse_json(&row, "evidenceJson", json!([]));
    row.as_object_mut().unwrap().remove("evidenceJson");
    row
}

fn issue(db: &Connection, project_id: &str, issue_id: &str) -> Result<Value> {
    let row = one(
        db,
        "SELECT * FROM ContinuityIssue WHERE id=? AND projectId=?",
        &[json!(issue_id), json!(project_id)],
    )?;
    Ok(issue_view(row))
}

fn list_issues(db: &Connection, project_id: &str, path: &str) -> Result<Vec<Value>> {
    project(db, project_id)?;
    let draft_id = path.split_once('?').and_then(|(_, q)| {
        url::form_urlencoded::parse(q.as_bytes())
            .find(|(key, _)| key == "draftId")
            .map(|(_, value)| value.into_owned())
    });
    Ok(query(db,"SELECT * FROM ContinuityIssue WHERE projectId=? AND (? IS NULL OR draftId=?) ORDER BY severity DESC,createdAt",
        &[json!(project_id),json!(draft_id),json!(draft_id)])?.into_iter().map(issue_view).collect())
}

fn update_issue(db: &Connection, project_id: &str, issue_id: &str, body: &Value) -> Result<Value> {
    issue(db, project_id, issue_id)?;
    let status = body["status"].as_str().ok_or("未知的问题状态。")?;
    if !["open", "accepted", "ignored", "resolved"].contains(&status) {
        return Err("未知的问题状态。".into());
    }
    execute(
        db,
        "UPDATE ContinuityIssue SET status=?,updatedAt=? WHERE id=?",
        &[json!(status), json!(now()), json!(issue_id)],
    )?;
    issue(db, project_id, issue_id)
}

pub(crate) fn invalidate_checks(db: &Connection, project: &str, plan: &str) -> Result<()> {
    execute(db, "DELETE FROM ContinuityIssue WHERE draftId IN (SELECT id FROM DraftChapter WHERE projectId=? AND planId=?)", &[json!(project),json!(plan)])?;
    execute(
        db,
        "UPDATE DraftChapter SET continuityCheckJson='{}' WHERE projectId=? AND planId=?",
        &[json!(project), json!(plan)],
    )?;
    Ok(())
}

fn invalidate_draft_checks(
    db: &Connection,
    project: &str,
    draft: &str,
    plan: Option<&str>,
) -> Result<()> {
    if let Some(plan) = plan {
        return invalidate_checks(db, project, plan);
    }
    // 恢复旧备份时可能有未关联方向的草稿，仍允许作者编辑或删除。
    execute(
        db,
        "DELETE FROM ContinuityIssue WHERE projectId=? AND draftId=?",
        &[json!(project), json!(draft)],
    )?;
    execute(
        db,
        "UPDATE DraftChapter SET continuityCheckJson='{}' WHERE projectId=? AND id=?",
        &[json!(project), json!(draft)],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_project() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::database::open(dir.path()).unwrap();
        execute(
            &db,
            "INSERT INTO NovelProject(id,name,updatedAt) VALUES('project','Test',?)",
            &[json!(now())],
        )
        .unwrap();
        (dir, db)
    }

    #[test]
    fn creation_and_plan_edits_commit_or_roll_back_together() {
        let (_dir, mut db) = test_project();
        let current = create_plan(&mut db, "project", &json!({"summary": "旧蓝图"})).unwrap();
        let edit = json!({
            "id": current["id"], "version": current["version"], "summary": "新蓝图"
        });
        let saved = save_creation_settings(
            &mut db,
            "project",
            &json!({"requirement": "保持视角", "plan": edit}),
        )
        .unwrap();
        assert_eq!(saved["plan"]["summary"], "新蓝图");
        assert_eq!(saved["plan"]["creationRequirement"], "保持视角");
        let stale = json!({"requirement": "过期修改", "maxChaptersPerRun": 9, "plan": edit});
        assert!(save_creation_settings(&mut db, "project", &stale).is_err());
        let actual = get_creation_settings(&db, "project").unwrap();
        assert_eq!(actual["creation"], saved["creation"]);
        assert_eq!(
            plan(&db, "project", current["id"].as_str().unwrap()).unwrap(),
            saved["plan"]
        );
    }

    #[test]
    fn creation_workflow_settings_support_validated_partial_updates() {
        let (_dir, mut db) = test_project();
        let original = get_creation_settings(&db, "project").unwrap();
        assert_eq!(original["creation"]["maxChaptersPerRun"], 30);
        assert_eq!(original["creation"]["targetDraftChars"], 2000);
        assert_eq!(original["creation"]["autoFixMode"], "error_only");
        for field in ["batchReview", "batchMemory", "coreMemoryFirst"] {
            assert_eq!(original["creation"][field], true);
        }

        let saved = save_creation_settings(
            &mut db,
            "project",
            &json!({
                "requirement": "keep this", "branchMode": "free", "autoFixMode": "all",
                "batchReview": false, "batchMemory": false, "coreMemoryFirst": false,
                "maxChaptersPerRun": 100, "targetDraftChars": 6000
            }),
        )
        .unwrap();
        let patched =
            save_creation_settings(&mut db, "project", &json!({"targetDraftChars": 1000})).unwrap();
        for field in [
            "autoFixMode",
            "requirement",
            "branchMode",
            "batchReview",
            "batchMemory",
            "coreMemoryFirst",
            "maxChaptersPerRun",
        ] {
            assert_eq!(patched["creation"][field], saved["creation"][field]);
        }
        assert_eq!(patched["creation"]["targetDraftChars"], 1000);
        assert_eq!(
            creation_workflow_settings(&db, "project").unwrap(),
            CreationWorkflowSettings {
                auto_fix_mode: AutoFixMode::All,
                batch_review: false,
                batch_memory: false,
                core_memory_first: false,
                max_chapters_per_run: 100,
                target_draft_chars: 1000,
                chapters_per_round: 4,
            }
        );

        for invalid in [
            json!({"autoFixMode": "warning"}),
            json!({"batchReview": 0}),
            json!({"maxChaptersPerRun": 0}),
            json!({"maxChaptersPerRun": 101}),
            json!({"targetDraftChars": 6001}),
            json!({"targetDraftChars": 999}),
            json!({"targetDraftChars": 1400.5}),
            json!({"coreMemoryFirst": null}),
        ] {
            assert!(save_creation_settings(&mut db, "project", &invalid).is_err());
        }
        assert_eq!(get_creation_settings(&db, "project").unwrap(), patched);
    }

    #[test]
    fn creation_workflow_settings_round_trip_through_project_backup() {
        let (dir, mut db) = test_project();
        save_creation_settings(
            &mut db,
            "project",
            &json!({"requirement": "keep this", "autoFixMode": "none", "batchReview": false,
                "batchMemory": false, "coreMemoryFirst": false, "maxChaptersPerRun": 12,
                "targetDraftChars": 2800}),
        )
        .unwrap();
        let exported = crate::api::dispatch(
            &mut db,
            dir.path(),
            &crate::api::ApiRequest {
                method: "GET".into(),
                path: "/api/projects/project/export".into(),
                body: Value::Null,
            },
        )
        .unwrap();
        let backup = serde_json::from_str(exported["text"].as_str().unwrap()).unwrap();
        let restored = crate::restore::restore(&mut db, dir.path(), &backup).unwrap();
        let restored_id = restored["project"]["id"].as_str().unwrap();
        assert_eq!(
            creation_workflow_settings(&db, restored_id).unwrap(),
            creation_workflow_settings(&db, "project").unwrap(),
        );
        assert_eq!(
            get_creation_settings(&db, restored_id).unwrap()["creation"]["requirement"],
            "keep this",
        );
    }

    #[test]
    fn blueprint_and_requirement_updates_keep_existing_outline_and_drafts() {
        let (_dir, mut db) = test_project();
        let original_outline =
            r#"[{"index":1,"title":"开篇","summary":"架起伏笔","legacyDetail":"保留"}]"#;
        execute(
            &db,
            "INSERT INTO ContinuationPlan(id,projectId,direction,summary,outlineJson,updatedAt)
             VALUES('plan','project','原方向','原蓝图',?,?)",
            &[json!(original_outline), json!(now())],
        )
        .unwrap();
        execute(
            &db,
            "INSERT INTO DraftChapter(id,projectId,planId,\"index\",title,content,updatedAt)
             VALUES('draft','project','plan',1,'开篇','原正文',?)",
            &[json!(now())],
        )
        .unwrap();

        let updated = update_plan(
            &mut db,
            "project",
            "plan",
            &json!({
                "expectedVersion": 1, "summary": " 新蓝图 ", "creationRequirement": " 新红线 "
            }),
        )
        .unwrap();
        assert_eq!(updated["version"], 2);
        assert_eq!(updated["summary"], "新蓝图");
        assert_eq!(updated["creationRequirement"], "新红线");
        assert_eq!(updated["draftCount"], 1);
        assert_eq!(
            one(
                &db,
                "SELECT outlineJson FROM ContinuationPlan WHERE id='plan'",
                &[]
            )
            .unwrap()["outlineJson"],
            original_outline
        );
        assert_eq!(
            one(
                &db,
                "SELECT content FROM DraftChapter WHERE id='draft'",
                &[]
            )
            .unwrap()["content"],
            "原正文"
        );
        assert!(update_plan(
            &mut db,
            "project",
            "plan",
            &json!({"expectedVersion": 1, "summary": "过期修改"})
        )
        .is_err());
        assert!(update_plan(&mut db, "project", "plan", &json!({"direction": "新方向"})).is_err());
        assert_eq!(
            update_plan(
                &mut db,
                "project",
                "plan",
                &json!({
                    "creationRequirement": null, "summary": null
                })
            )
            .unwrap()["creationRequirement"],
            ""
        );
    }
}
