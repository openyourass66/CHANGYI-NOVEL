use crate::{
    context,
    database::{execute, id, now, one, query, Result},
    model,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread,
};

static PROCESSING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
fn processing() -> &'static Mutex<HashSet<String>> {
    PROCESSING.get_or_init(|| Mutex::new(HashSet::new()))
}
pub fn is_processing(run_id: &str) -> bool {
    processing()
        .lock()
        .map(|set| set.contains(run_id))
        .unwrap_or(false)
}

pub(crate) fn process_managed(db: &mut Connection, root: &Path, run_id: &str) -> Result<()> {
    let run = one(db, "SELECT * FROM AnalysisRun WHERE id=?", &[json!(run_id)])?;
    if run["status"] == "failed" {
        let stored = stored_input(&run);
        let mut progress = progress_for(&run, stored["units"].as_array().map_or(0, Vec::len));
        let failed = progress["failedIds"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if let Some(done) = progress["doneIds"].as_array_mut() {
            done.retain(|id| !failed.contains(id));
        }
        progress["failedIds"] = json!([]);
        progress["errors"] = json!([]);
        progress["activeIds"] = json!([]);
        progress["currentUnitId"] = Value::Null;
        progress["currentLabel"] = Value::Null;
        save_progress(db, run_id, &progress)?;
    }
    processing()
        .lock()
        .map_err(|_| "任务锁不可用。")?
        .insert(run_id.into());
    let result = process(db, root, run_id);
    if let Ok(mut running) = processing().lock() {
        running.remove(run_id);
    }
    if let Err(error) = &result {
        execute(db, "UPDATE AnalysisRun SET status='failed',error=?,finishedAt=?,updatedAt=? WHERE id=? AND status!='canceled'",
            &[json!(error),json!(now()),json!(now()),json!(run_id)])?;
    }
    result
}

pub fn route(
    db: &mut Connection,
    root: &Path,
    method: &str,
    parts: &[&str],
    body: &Value,
) -> Option<Result<Value>> {
    if let ("POST", ["api", "analysis", run_id, action @ ("cancel" | "resume")]) = (method, parts) {
        if let Ok(run) = one(db, "SELECT * FROM AnalysisRun WHERE id=?", &[json!(run_id)]) {
            if let Some(workflow) = stored_input(&run)["payload"]["workflowId"].as_str() {
                return Some(
                    crate::automation::route(
                        db,
                        root,
                        "POST",
                        &["api", "workflows", workflow, action],
                        body,
                    )
                    .unwrap_or_else(|| Err("流程不存在。".into()))
                    .and_then(|_| status(db, run_id).map(|run| json!({"run":run}))),
                );
            }
        }
    }
    let result = match (method, parts) {
        ("GET", ["api", "projects", project_id, "analysis"]) => latest(db, project_id),
        ("POST", ["api", "projects", project_id, "analysis", "preview"]) => {
            preview(db, root, project_id, body)
        }
        ("POST", ["api", "projects", project_id, "analysis"]) => {
            if body["taskType"] == "chapter-extract"
                && crate::automation::settings(db, project_id)
                    .is_ok_and(|s| s["autoSynthesis"] == true)
            {
                let mut config = body.clone();
                config["kind"] = json!("understand");
                crate::automation::start(db, root, project_id, &config)
            } else {
                start(db, root, project_id, body)
            }
        }
        ("GET", ["api", "analysis", run_id]) => status(db, run_id).map(|run| json!({"run":run})),
        ("POST", ["api", "analysis", run_id, "cancel"]) => {
            cancel(db, run_id).map(|run| json!({"run":run}))
        }
        ("POST", ["api", "analysis", run_id, "resume"]) => {
            resume(db, root, run_id).map(|run| json!({"run":run}))
        }
        _ => return None,
    };
    Some(result)
}

fn latest(db: &Connection, project_id: &str) -> Result<Value> {
    one(
        db,
        "SELECT id FROM NovelProject WHERE id=?",
        &[json!(project_id)],
    )?;
    let recent=query(db,
        "SELECT id,taskType FROM AnalysisRun WHERE projectId=? AND taskType IN ('chapter-extract','range-understanding','targeted-understanding','book-synthesis','direction','outline','draft','continuity-check','continuity-fix','draft-memory') ORDER BY createdAt DESC",
        &[json!(project_id)])?;
    let mut task_runs = serde_json::Map::new();
    let mut newest = None;
    for row in recent {
        let Some(task) = row["taskType"].as_str() else {
            continue;
        };
        if task_runs.contains_key(task) {
            continue;
        }
        let run = status(db, row["id"].as_str().ok_or("任务编号无效。")?)?;
        if newest.is_none() {
            newest = Some(run.clone());
        }
        task_runs.insert(task.into(), run);
    }
    Ok(json!({"run":newest,"taskRuns":task_runs}))
}

struct PreparedUnits {
    units: Vec<Value>,
    chapters: usize,
    skipped: usize,
}

impl PreparedUnits {
    fn plain(units: Vec<Value>) -> Self {
        let chapters = units.len();
        Self {
            units,
            chapters,
            skipped: 0,
        }
    }
}

fn chapter_units(
    db: &Connection,
    project_id: &str,
    body: &Value,
    batch_size: usize,
    skip_analyzed: bool,
) -> Result<PreparedUnits> {
    one(
        db,
        "SELECT id FROM NovelProject WHERE id=?",
        &[json!(project_id)],
    )?;
    let chapters = query(
        db,
        "SELECT id,rawTitle,content,analysisStatus FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(project_id)],
    )?;
    let selected = body["chapterIds"].as_array().map(|rows| {
        rows.iter()
            .filter_map(Value::as_str)
            .collect::<HashSet<_>>()
    });
    if let Some(selected) = &selected {
        if selected.len() != body["chapterIds"].as_array().map_or(0, Vec::len)
            || selected
                .iter()
                .any(|id| !chapters.iter().any(|row| row["id"] == **id))
        {
            return Err("章节范围包含重复或不属于当前项目的章节。".into());
        }
    }
    let selected_rows = chapters
        .into_iter()
        .enumerate()
        .map(|(index, mut row)| {
            row["ordinal"] = json!(index + 1);
            row
        })
        .filter(|row| {
            selected
                .as_ref()
                .is_none_or(|set| set.contains(row["id"].as_str().unwrap_or("")))
        })
        .collect::<Vec<_>>();
    if selected_rows.is_empty() {
        return Err("没有可分析的章节。".into());
    }
    let mut skipped = 0usize;
    let eligible = selected_rows
        .into_iter()
        .filter(|row| {
            if skip_analyzed && row["analysisStatus"] == "done" {
                skipped += 1;
                false
            } else {
                true
            }
        })
        .collect::<Vec<_>>();
    if eligible.is_empty() {
        return Err("所选章节都已分析过；可在设置中关闭「跳过已分析章节」后重新分析。".into());
    }
    let chapters = eligible.len();
    // 按章节数与单批总字数（18000 字）双重封顶自适应分批，避免长章扎堆导致输入过大或输出截断。
    const MAX_BATCH_CHARS: usize = 18_000;
    let max_per_batch = batch_size.max(1);
    let mut batches: Vec<Vec<Value>> = Vec::new();
    let mut current_batch: Vec<Value> = Vec::new();
    let mut current_chars = 0usize;
    for row in eligible {
        let row_chars = row["content"]
            .as_str()
            .unwrap_or("")
            .encode_utf16()
            .count();
        if !current_batch.is_empty()
            && (current_batch.len() >= max_per_batch
                || current_chars.saturating_add(row_chars) > MAX_BATCH_CHARS)
        {
            batches.push(current_batch);
            current_batch = Vec::new();
            current_chars = 0;
        }
        current_chars = current_chars.saturating_add(row_chars);
        current_batch.push(row);
    }
    if !current_batch.is_empty() {
        batches.push(current_batch);
    }
    let units = batches
        .into_iter()
        .enumerate()
        .map(|(batch_index, chunk)| {
            let label = if chunk.len() == 1 {
                chunk[0]["rawTitle"].as_str().unwrap_or("").to_string()
            } else {
                let first = chunk[0]["ordinal"].as_u64().unwrap_or(0);
                let last = chunk[chunk.len() - 1]["ordinal"].as_u64().unwrap_or(0);
                if first + chunk.len() as u64 - 1 == last {
                    format!("第 {first}–{last} 章")
                } else {
                    format!("第 {first}–{last} 章等 {} 章", chunk.len())
                }
            };
            let chars: usize = chunk
                .iter()
                .map(|row| {
                    row["content"]
                        .as_str()
                        .unwrap_or("")
                        .encode_utf16()
                        .count()
                })
                .sum();
            json!({
                "id": format!("batch-{}", batch_index + 1),
                "label": label,
                "chapterId": Value::Null,
                "chapterIds": chunk.iter().map(|row| row["id"].clone()).collect::<Vec<_>>(),
                "chars": chars,
                "excerpt": chunk[0]["content"].as_str().unwrap_or("").chars().take(400).collect::<String>()
            })
        })
        .collect::<Vec<_>>();
    Ok(PreparedUnits {
        units,
        chapters,
        skipped,
    })
}

fn task_type(body: &Value) -> Result<&str> {
    let task = body["taskType"].as_str().unwrap_or("chapter-extract");
    if ![
        "chapter-extract",
        "range-understanding",
        "targeted-understanding",
        "book-synthesis",
        "direction",
        "outline",
        "draft",
        "continuity-check",
        "continuity-fix",
        "draft-memory",
    ]
    .contains(&task)
    {
        return Err("不支持的模型任务类型。".into());
    }
    Ok(task)
}

fn task_label(task: &str) -> &str {
    match task {
        "range-understanding" => "范围理解",
        "targeted-understanding" => "针对性理解",
        "book-synthesis" => "全书统合",
        "direction" => "生成续写方向",
        "outline" => "生成章纲",
        "draft" => "生成草稿",
        "continuity-check" => "检查连续性",
        "continuity-fix" => "修订连续性问题",
        "draft-memory" => "提取记忆变化",
        _ => "逐章抽取",
    }
}
fn unit_label(task: &str) -> &str {
    if matches!(task, "chapter-extract" | "range-understanding") {
        "批"
    } else if matches!(task, "draft" | "continuity-check" | "continuity-fix" | "draft-memory") {
        "章节"
    } else {
        "项"
    }
}
fn task_note(task: &str) -> &str {
    match task {
        "range-understanding" => {
            "仅理解选定章节范围，分批抽取人物、设定、悬念与术语并标注来源章节；不发送范围外章节，结果进入统一审阅。"
        }
        "targeted-understanding" => {
            "按人物、事件或创作要求从原著检索相关章节并按预算节选理解，产出带来源章节的原著记忆提案；不发送整本小说。"
        }
        "book-synthesis" => {
            "统合已有记忆与最近原文，产出全书概要、结局状态、未决线索和续写约束；结果标记为推断。"
        }
        "direction" => "依据已确认记忆与最近原文，提出 3 个候选续写方向，供作者择一。",
        "outline" => "依据选定方向与已确认记忆，生成接下来若干章的章纲。",
        "draft" => "依据已选定的方向和章纲逐章生成草稿，结合本方向此前正文的相关片段作为前情；正文须不少于 1800 字，不含空白。",
        "continuity-check" => "逐章核对草稿与记忆、原文及同方向其他续写章节是否自洽；相关片段将发送给模型，节选之外的内容不在检查范围内；重新检查会替换上一轮问题。",
        "continuity-fix" => "根据连续性检查指出的严重与警告级矛盾定向修订对应章节草稿，并在修订保存后自动复检该章。",
        "draft-memory" => {
            "从草稿提取新事实和变化，同时参考本方向此前正文避免重复；相关片段将发送给模型。无冲突记忆可按设置自动入库，人工修改的条目会保留并提示裁决。"
        }
        _ => "分批抽取：章节笔记、人物（含认知）、设定、悬念与术语，每条附原文出处；默认跳过已分析章节。",
    }
}

fn targeted_query(body: &Value) -> Result<String> {
    let raw = body["payload"]["query"]
        .as_str()
        .or_else(|| body["query"].as_str())
        .or_else(|| body["payload"]["target"].as_str())
        .or_else(|| body["target"].as_str())
        .unwrap_or("")
        .trim();
    if raw.is_empty() {
        return Err("请输入针对性理解的目标（人物、事件或创作要求）。".into());
    }
    if raw.encode_utf16().count() > 2000 {
        return Err("检索目标长度不能超过 2000 字。".into());
    }
    Ok(raw.to_string())
}

fn targeted_units(db: &Connection, project_id: &str, body: &Value) -> Result<PreparedUnits> {
    one(
        db,
        "SELECT id FROM NovelProject WHERE id=?",
        &[json!(project_id)],
    )?;
    let query_text = targeted_query(body)?;
    let chapters = query(
        db,
        "SELECT id,rawTitle,normalizedIndex,content,splitMethod,flagsJson FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(project_id)],
    )?;
    let selected = body["chapterIds"].as_array().map(|rows| {
        rows.iter()
            .filter_map(Value::as_str)
            .collect::<HashSet<_>>()
    });
    if let Some(selected) = &selected {
        if selected.len() != body["chapterIds"].as_array().map_or(0, Vec::len)
            || selected
                .iter()
                .any(|id| !chapters.iter().any(|row| row["id"] == **id))
        {
            return Err("章节范围包含重复或不属于当前项目的章节。".into());
        }
    }
    let pool: Vec<Value> = chapters
        .into_iter()
        .enumerate()
        .map(|(i, mut row)| {
            row["ordinal"] = json!(i + 1);
            row
        })
        .filter(|row| {
            selected
                .as_ref()
                .is_none_or(|set| set.contains(row["id"].as_str().unwrap_or("")))
        })
        .collect();
    if pool.is_empty() {
        return Err("没有可检索的原著章节。".into());
    }
    let matched = context::retrieve_targeted_chapters(&pool, &query_text, 8, 2400, 14000);
    if matched.is_empty() {
        return Err("在原著中未检索到与目标直接相关的章节，请尝试更换或补充关键词（如人物名、地点或事件）。".into());
    }
    let total_chars: usize = matched.iter().map(|m| m.chars).sum();
    let chapter_ids: Vec<Value> = matched.iter().map(|m| json!(m.chapter_id)).collect();
    let chapter_labels: Vec<Value> = matched
        .iter()
        .map(|m| json!(format!("第 {} 章 · {}", m.ordinal, m.title)))
        .collect();
    let excerpts: Vec<Value> = matched
        .iter()
        .map(|m| {
            json!({
                "chapterId": m.chapter_id,
                "ordinal": m.ordinal,
                "title": m.title,
                "excerpt": m.excerpt
            })
        })
        .collect();
    let sample = matched
        .first()
        .map(|m| m.excerpt.chars().take(400).collect::<String>())
        .unwrap_or_default();
    let unit = json!({
        "id": "targeted-1",
        "rawTitle": format!("针对性理解（命中 {} 章）", matched.len()),
        "label": format!("针对性理解（命中 {} 章）", matched.len()),
        "query": query_text,
        "chapterIds": chapter_ids,
        "chapterLabels": chapter_labels,
        "excerpts": excerpts,
        "chars": total_chars,
        "sample": sample,
        "content": ""
    });
    Ok(PreparedUnits {
        units: vec![unit],
        chapters: matched.len(),
        skipped: 0,
    })
}

fn task_units(
    db: &Connection,
    project_id: &str,
    body: &Value,
    task: &str,
) -> Result<PreparedUnits> {
    if matches!(task, "chapter-extract" | "range-understanding") {
        if task == "range-understanding"
            && body["chapterIds"]
                .as_array()
                .is_none_or(|rows| rows.is_empty())
        {
            return Err("请先选择要理解的章节范围。".into());
        }
        let settings = crate::automation::analysis_settings(db)?;
        let batch_size = settings["batchSize"].as_u64().unwrap_or(3).clamp(1, 8) as usize;
        let skip_analyzed = settings["skipAnalyzed"] == true;
        return chapter_units(db, project_id, body, batch_size, skip_analyzed);
    } else if task == "targeted-understanding" {
        return targeted_units(db, project_id, body);
    } else {
        one(
            db,
            "SELECT id FROM NovelProject WHERE id=?",
            &[json!(project_id)],
        )?;
        if task == "book-synthesis" {
            if query(
                db,
                "SELECT id FROM MemoryEntry WHERE projectId=? AND layer='original' AND isCurrent=1 LIMIT 1",
                &[json!(project_id)],
            )?
            .is_empty()
            {
                return Err("还没有记忆条目可供参考，请先运行「逐章抽取」。".into());
            }
        } else if query(
            db,
            "SELECT id FROM Chapter WHERE projectId=? LIMIT 1",
            &[json!(project_id)],
        )?
        .is_empty()
            && query(
                db,
                "SELECT id FROM MemoryEntry WHERE projectId=? AND isCurrent=1 LIMIT 1",
                &[json!(project_id)],
            )?
            .is_empty()
        {
            return Err("还没有可供参考的章节或记忆条目，请先导入原著。".into());
        }
        if task == "continuity-fix" {
            let payload = &body["payload"];
            let draft_id = payload["draftId"].as_str();
            let plan_id = if draft_id.is_some() {
                String::new()
            } else {
                resolve_plan_id(db, project_id, payload)?
            };
            let drafts = crate::draft_tasks::drafts_needing_fix(
                db, project_id, &plan_id, draft_id, payload,
            )?;
            if drafts.is_empty() {
                return Err("当前没有待修订的严重或警告级连续性问题。".into());
            }
            let units = drafts.into_iter().map(|row| { let number = crate::chapter_titles::draft_number(db, &row)?; Ok(json!({
                "id":format!("fix-{}",row["id"].as_str().unwrap_or("")),
                "rawTitle":format!("第 {} 章 · {}",number,crate::chapter_titles::display_title(&row["title"])),
                "content":row["content"],"index":row["index"],"planId":row["planId"],"outlineItemJson":row["outlineItemJson"]
            })) }).collect::<Result<Vec<_>>>()?;
            return Ok(PreparedUnits::plain(units));
        }
        if matches!(task, "continuity-check" | "draft-memory") {
            let payload = &body["payload"];
            let drafts = if let Some(draft_id) = payload["draftId"].as_str() {
                vec![one(
                    db,
                    "SELECT * FROM DraftChapter WHERE id=? AND projectId=?",
                    &[json!(draft_id), json!(project_id)],
                )?]
            } else {
                let plan_id = resolve_plan_id(db, project_id, payload)?;
                query(
                    db,
                    "SELECT * FROM DraftChapter WHERE projectId=? AND planId=? ORDER BY \"index\"",
                    &[json!(project_id), json!(plan_id)],
                )?
            };
            if drafts.is_empty() {
                return Err("这个方向还没有草稿，请先运行「生成草稿」。".into());
            }
            let prefix = if task == "continuity-check" {
                "check"
            } else {
                "memo"
            };
            let units = drafts.into_iter().map(|row| { let number = crate::chapter_titles::draft_number(db, &row)?; Ok(json!({
                "id":format!("{prefix}-{}",row["id"].as_str().unwrap_or("")),
                "rawTitle":format!("第 {} 章 · {}",number,crate::chapter_titles::display_title(&row["title"])),
                "content":row["content"],"index":row["index"],"planId":row["planId"],"outlineItemJson":row["outlineItemJson"]
            })) }).collect::<Result<Vec<_>>>()?;
            return Ok(PreparedUnits::plain(units));
        }
        if task == "draft" {
            let plan_id = resolve_plan_id(db, project_id, &body["payload"])?;
            let plan = one(
                db,
                "SELECT outlineJson FROM ContinuationPlan WHERE id=?",
                &[json!(plan_id)],
            )?;
            let outline: Value = serde_json::from_str(plan["outlineJson"].as_str().unwrap_or("[]"))
                .unwrap_or(json!([]));
            let items = outline
                .as_array()
                .filter(|rows| !rows.is_empty())
                .ok_or("这个方向还没有章纲，请先运行「生成章纲」。")?;
            let selected = body["payload"]["outlineIndex"].as_u64();
            let existing = query(
                db,
                "SELECT \"index\" FROM DraftChapter WHERE projectId=? AND planId=?",
                &[json!(project_id), json!(plan_id)],
            )?
            .into_iter()
            .filter_map(|row| row["index"].as_u64())
            .collect::<HashSet<_>>();
            let first_number = crate::chapter_titles::plan_first(db, &plan_id)?;
            crate::chapter_titles::save_plan(db, &plan_id, first_number)?;
            let units=items.iter().enumerate().filter_map(|(i,item)|{
                let index=item["index"].as_u64().unwrap_or((i+1) as u64);
                if selected.is_some_and(|value|value!=index) || (selected.is_none() && existing.contains(&index)){return None;}
                let title=crate::chapter_titles::display_title(&item["title"]);
                let number=first_number + index as i64 - 1;
                Some(json!({"id":format!("draft-{index}"),"rawTitle":format!("第 {number} 章 · {title}"),
                    "content":item["summary"],"index":index}))
            }).collect::<Vec<_>>();
            if units.is_empty() {
                return Err(if selected.is_some() {
                    "章纲里没有指定章节。"
                } else {
                    "章纲里的每一章都已经有草稿了。"
                }
                .into());
            }
            return Ok(PreparedUnits::plain(units));
        }
        if task == "outline" {
            let plan_id = resolve_plan_id(db, project_id, &body["payload"])?;
            let append_mode = body["payload"]["appendOutline"] == true;
            if !append_mode
                && !query(
                    db,
                    "SELECT id FROM DraftChapter WHERE planId=? LIMIT 1",
                    &[json!(plan_id)],
                )?
                .is_empty()
            {
                return Err("这个方向已有草稿，不能直接重生成章纲。请改用「追加下一篇章纲」，或先导出并删除现有草稿后重试。".into());
            }
        }
        let (unit_id, label) = match task {
            "direction" => ("directions", "续写方向"),
            "outline" => ("outline", "章纲"),
            _ => ("synthesis", "全书统合"),
        };
        Ok(PreparedUnits::plain(vec![
            json!({"id":unit_id,"rawTitle":label,"content":""}),
        ]))
    }
}

fn resolve_plan_id(db: &Connection, project_id: &str, payload: &Value) -> Result<String> {
    if let Some(plan_id) = payload["planId"].as_str() {
        one(
            db,
            "SELECT id FROM ContinuationPlan WHERE id=? AND projectId=?",
            &[json!(plan_id), json!(project_id)],
        )?;
        Ok(plan_id.into())
    } else {
        let rows=query(db,"SELECT id FROM ContinuationPlan WHERE projectId=? AND status='active' ORDER BY updatedAt DESC LIMIT 1",
            &[json!(project_id)])?;
        rows.first()
            .and_then(|row| row["id"].as_str())
            .map(str::to_string)
            .ok_or("请先选定一个续写方向。".into())
    }
}

fn analysis_profile_id(db: &Connection, body: &Value) -> Result<String> {
    if let Some(profile_id) = body["profileId"]
        .as_str()
        .filter(|value| !value.trim().is_empty())
    {
        return Ok(profile_id.to_string());
    }
    if let Some(profile_id) = crate::automation::analysis_settings(db)?["modelProfileId"].as_str() {
        return Ok(profile_id.to_string());
    }
    let rows = query(
        db,
        "SELECT id FROM ModelProfile ORDER BY isDefault DESC,updatedAt DESC LIMIT 1",
        &[],
    )?;
    rows.first()
        .and_then(|row| row["id"].as_str())
        .map(str::to_string)
        .ok_or("请选择模型档案。".into())
}

fn preview(db: &Connection, root: &Path, project_id: &str, body: &Value) -> Result<Value> {
    let task = task_type(body)?;
    let profile_id = analysis_profile_id(db, body)?;
    let profile = model::resolve(db, root, &profile_id)?;
    let prepared = task_units(db, project_id, body, task)?;
    let units = prepared.units.clone();
    let (total, sample) = if task == "targeted-understanding" {
        let total = units
            .first()
            .and_then(|row| row["chars"].as_u64())
            .unwrap_or(0) as usize;
        let sample = units
            .first()
            .and_then(|row| row["sample"].as_str())
            .unwrap_or("")
            .to_string();
        (total, sample)
    } else if !matches!(task, "chapter-extract" | "range-understanding") {
        let ctx = context::build(
            db,
            project_id,
            if task == "book-synthesis" {
                1
            } else if task == "draft" {
                3
            } else {
                2
            },
        )?;
        if task == "outline" {
            let plan_id = resolve_plan_id(db, project_id, &body["payload"])?;
            let plan = one(
                db,
                "SELECT direction,summary FROM ContinuationPlan WHERE id=?",
                &[json!(plan_id)],
            )?;
            let direction = plan["direction"].as_str().unwrap_or("");
            (
                ctx.total_chars + direction.encode_utf16().count(),
                format!("【已选定的续写方向】\n{direction}"),
            )
        } else if matches!(task, "draft" | "continuity-check" | "continuity-fix" | "draft-memory") {
            let budget = context::ContextBudget::for_task(task);
            let recent_n = context::ContextBudget::recent_chapter_count(task);
            let history_budget = context::ContextBudget::draft_history_budget(task);
            let auto_recheck =
                task == "continuity-fix" && body["payload"]["autoRecheck"].as_bool().unwrap_or(true);
            let mut total = 0;
            for unit in &units {
                let plan_id = if let Some(plan) = unit["planId"].as_str() {
                    plan.to_string()
                } else {
                    resolve_plan_id(db, project_id, &body["payload"])?
                };
                let scope = context::CreationScope::from_plan(db, project_id, &plan_id)?;
                let plan = one(
                    db,
                    "SELECT direction,summary FROM ContinuationPlan WHERE id=? AND projectId=?",
                    &[json!(plan_id), json!(project_id)],
                )?;
                let focus = format!(
                    "{}\n{}\n{}\n{}",
                    scope.requirement,
                    unit["rawTitle"],
                    unit["outlineItemJson"],
                    unit["content"]
                );
                let context = context::build_scoped_with_budget(
                    db, project_id, recent_n, &focus, &scope, budget,
                )?;
                let history = context::draft_history_with_budget(
                    db,
                    project_id,
                    &plan_id,
                    unit["index"].as_i64().unwrap_or(1),
                    matches!(task, "continuity-check" | "continuity-fix"),
                    &focus,
                    history_budget,
                )?;
                let content_chars = unit["content"]
                    .as_str()
                    .unwrap_or("")
                    .encode_utf16()
                    .count();
                let outline_chars = unit["outlineItemJson"]
                    .as_str()
                    .unwrap_or("")
                    .encode_utf16()
                    .count();
                let history_chars = history.text.encode_utf16().count();
                total += context.total_chars + history_chars + content_chars + outline_chars;
                if task == "draft" {
                    total += plan["direction"]
                        .as_str()
                        .unwrap_or("")
                        .encode_utf16()
                        .count()
                        + plan["summary"]
                            .as_str()
                            .unwrap_or("")
                            .encode_utf16()
                            .count();
                    // 批量写作时后章会接收本轮新生成的前章正文。
                    total += history_budget.saturating_sub(history_chars) / 2;
                } else if matches!(task, "continuity-check" | "draft-memory") {
                    // 仅按实际发送的 [M1] 精简格式估算，避免重复统计数据库原始 JSON。
                    total += context
                        .memories
                        .iter()
                        .map(|row| {
                            row["title"].as_str().unwrap_or("").encode_utf16().count()
                                + row["content"].as_str().unwrap_or("").encode_utf16().count()
                                + 24
                        })
                        .sum::<usize>();
                } else if task == "continuity-fix" {
                    // 估算待修正问题清单与证据片段开销。
                    total += 600;
                    if auto_recheck {
                        // 自动复检会再发一次 continuity-check 请求。
                        let check_budget = context::ContextBudget::continuity_check();
                        let check_ctx = context::build_scoped_with_budget(
                            db,
                            project_id,
                            context::ContextBudget::recent_chapter_count("continuity-check"),
                            &focus,
                            &scope,
                            check_budget,
                        )?;
                        let check_mem_chars: usize = check_ctx
                            .memories
                            .iter()
                            .map(|row| {
                                row["title"].as_str().unwrap_or("").encode_utf16().count()
                                    + row["content"].as_str().unwrap_or("").encode_utf16().count()
                                    + 24
                            })
                            .sum();
                        total += check_ctx.total_chars
                            + check_mem_chars
                            + history_chars
                            + content_chars
                            + outline_chars;
                    }
                }
            }
            (
                total,
                format!(
                    "{}\n{}",
                    units[0]["rawTitle"],
                    units[0]["content"].as_str().unwrap_or("")
                ),
            )
        } else {
            (ctx.total_chars, ctx.memory_sample)
        }
    } else {
        let total = units
            .iter()
            .map(|row| row["chars"].as_u64().unwrap_or(0) as usize)
            .sum();
        let sample = units
            .first()
            .and_then(|row| row["chapterIds"].as_array())
            .and_then(|ids| ids.first())
            .and_then(Value::as_str)
            .and_then(|id| {
                one(
                    db,
                    "SELECT content FROM Chapter WHERE id=? AND projectId=?",
                    &[json!(id), json!(project_id)],
                )
                .ok()
            })
            .and_then(|row| row["content"].as_str().map(str::to_string))
            .unwrap_or_default()
            .chars()
            .take(400)
            .collect::<String>();
        (total, sample)
    };
    let provider_label = match profile.provider.as_str() {
        "openai-compatible" => "OpenAI 兼容",
        "anthropic" => "Anthropic",
        "ollama" => "Ollama",
        "lmstudio" => "LM Studio",
        _ => &profile.provider,
    };
    let automation = crate::automation::settings(db, project_id)?;
    let auto_recheck =
        task == "continuity-fix" && body["payload"]["autoRecheck"].as_bool().unwrap_or(true);
    let note = if task == "chapter-extract" && automation["autoSynthesis"] == true {
        if automation["autoAccept"] == true {
            "本次授权包含逐章分析和随后自动执行的全书统合；所选章节原文、已有记忆、最近原文及本次产生的分析记忆将发送给此模型。整个流程完成后提醒一次。"
        } else {
            "本次授权包含逐章分析；若有待审阅记忆会先暂停，等待你审阅并采纳后再继续全书统合。所选章节原文、已有记忆、最近原文及本次产生的分析记忆将发送给此模型。"
        }
    } else if task == "continuity-fix" && !auto_recheck {
        "根据连续性检查指出的严重与警告级矛盾定向修订对应章节草稿（已关闭自动复检，修订完成后可统一点击「检查连续性」并发复检）。"
    } else {
        task_note(task)
    };
    let matched_chapters = if task == "targeted-understanding" {
        units
            .first()
            .and_then(|u| u["chapterLabels"].as_array().cloned())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let request_count = if auto_recheck {
        units.len() * 2
    } else {
        units.len().max(1)
    };
    let per_request_overhead = if matches!(task, "chapter-extract" | "range-understanding") {
        1000
    } else {
        700
    };
    let estimated_prompt_chars = total + request_count * per_request_overhead;
    let avg_prompt_chars = estimated_prompt_chars / request_count.max(1);
    Ok(
        json!({"preview":{"taskType":task,"taskLabel":task_label(task),"provider":profile.provider,
        "providerLabel":provider_label,"model":profile.model,"isLocal":profile.is_local,
        "unitCount":units.len(),"unitLabel":unit_label(task),"totalChars":total,
        "chapterCount":prepared.chapters,"skippedCount":prepared.skipped,
        "matchedChapters":matched_chapters,
        "requestCount":request_count,
        "avgPromptChars":avg_prompt_chars,
        "estimatedPromptChars":estimated_prompt_chars,
        "sampleText":sample,"note":note}}),
    )
}

fn seed(total: usize) -> Value {
    json!({"batchIndex":0,"batchTotal":total.div_ceil(4),"unitsDone":0,"unitsTotal":total,
        "produced":0,"errors":[],"doneIds":[],"failedIds":[],"activeIds":[],"currentUnitId":null,"currentLabel":null})
}

pub(crate) fn start(db: &Connection, root: &Path, project_id: &str, body: &Value) -> Result<Value> {
    let task = task_type(body)?;
    let profile_id = analysis_profile_id(db, body)?;
    let profile = model::resolve(db, root, &profile_id)?;
    if !profile.is_local && body["authorized"] != true {
        return Err("远端模型需要用户授权后才能发送原文。".into());
    }
    let prepared = task_units(db, project_id, body, task)?;
    if !query(
        db,
        "SELECT id FROM AnalysisRun WHERE projectId=? AND status IN ('pending','running') LIMIT 1",
        &[json!(project_id)],
    )?
    .is_empty()
    {
        return Err("该项目已有运行中的任务，请先完成或取消。".into());
    }
    let units = if matches!(task, "chapter-extract" | "range-understanding") {
        prepared.units.clone()
    } else if task == "targeted-understanding" {
        prepared.units.clone()
    } else {
        prepared
            .units
            .iter()
            .map(|row| json!({"id":row["id"],"label":row["rawTitle"],"chapterId":Value::Null}))
            .collect::<Vec<_>>()
    };
    let analysis = crate::automation::analysis_settings(db)?;
    let mut payload = if matches!(task, "chapter-extract" | "range-understanding") {
        json!({"chapterIds":body["chapterIds"],"skipAnalyzed":analysis["skipAnalyzed"],
            "batchSize":analysis["batchSize"],"concurrency":analysis["concurrency"]})
    } else if task == "targeted-understanding" {
        json!({"query": targeted_query(body)?, "chapterIds": body["chapterIds"]})
    } else {
        body["payload"]
            .as_object()
            .map(|_| body["payload"].clone())
            .unwrap_or(json!({}))
    };
    if matches!(
        task,
        "chapter-extract"
            | "range-understanding"
            | "targeted-understanding"
            | "book-synthesis"
            | "draft-memory"
    ) {
        payload["autoAccept"] = if body["workflowId"].is_null() {
            crate::automation::settings(db, project_id)?["autoAccept"].clone()
        } else {
            body["autoAccept"].clone()
        };
    }
    if !body["workflowId"].is_null() {
        payload["workflowId"] = body["workflowId"].clone();
    } else if crate::automation::active(db, project_id)? {
        return Err("自动流程正在运行，请先停止流程。".into());
    }
    let stored = json!({"payload":payload,"units":units});
    let run_id = id();
    let at = now();
    let prompt_version = match task {
        "chapter-extract" => "chapter-extract@2",
        "range-understanding" => "range-understanding@1",
        "targeted-understanding" => "targeted-understanding@1",
        "direction" => "direction@2",
        "outline" => "outline@3",
        "draft" => "draft@3",
        "continuity-check" => "continuity-check@3",
        "continuity-fix" => "continuity-fix@1",
        "draft-memory" => "draft-memory@2",
        _ => "book-synthesis@1",
    };
    execute(db,"INSERT INTO AnalysisRun(id,projectId,taskType,inputRangeJson,modelProfileId,promptVersion,status,usageJson,progressJson,authorizedAt,createdAt,updatedAt) VALUES(?,?,?,?,?,?,'pending','{}',?,?,?,?)",
        &[json!(run_id),json!(project_id),json!(task),json!(stored.to_string()),json!(profile_id),
            json!(prompt_version),json!(seed(units.len()).to_string()),
            if profile.is_local{Value::Null}else{json!(at)},json!(at),json!(at)])?;
    if body["workflowId"].is_null() {
        spawn(root.to_path_buf(), run_id.clone());
    }
    Ok(json!({"runId":run_id}))
}

fn spawn(root: PathBuf, run_id: String) {
    let Ok(mut running) = processing().lock() else {
        return;
    };
    if !running.insert(run_id.clone()) {
        return;
    }
    thread::spawn(move || {
        let result = (|| -> Result<()> {
            let mut db = crate::database::open(&root)?;
            process(&mut db, &root, &run_id)
        })();
        if let Err(error) = result {
            if let Ok(db) = crate::database::open(&root) {
                let _=execute(&db,"UPDATE AnalysisRun SET status='failed',error=?,finishedAt=?,updatedAt=? WHERE id=? AND status!='canceled'",
                    &[json!(error),json!(now()),json!(now()),json!(run_id)]);
            }
        }
        if let Ok(mut running) = processing().lock() {
            running.remove(&run_id);
        }
    });
}

fn parse(value: &Value, field: &str) -> Value {
    serde_json::from_str(value[field].as_str().unwrap_or("{}")).unwrap_or(json!({}))
}

fn stored_input(run: &Value) -> Value {
    let raw = parse(run, "inputRangeJson");
    if raw["units"].is_array() {
        return raw;
    }
    let ids = raw["chapterIds"].as_array().cloned().unwrap_or_default();
    let units = ids
        .iter()
        .filter_map(Value::as_str)
        .map(|id| json!({"id":id,"label":id,"chapterId":id}))
        .collect::<Vec<_>>();
    json!({"payload":{"chapterIds":ids},"units":units})
}

fn progress_for(run: &Value, total: usize) -> Value {
    let raw = parse(run, "progressJson");
    let mut progress = seed(total);
    if let Some(object) = raw.as_object() {
        for (key, value) in object {
            if progress.get(key).is_some() {
                progress[key] = value.clone();
            }
        }
    }
    for field in ["doneIds", "failedIds", "errors", "activeIds"] {
        if !progress[field].is_array() {
            progress[field] = json!([]);
        }
    }
    if !raw["produced"].is_number() && raw["proposals"].is_number() {
        progress["produced"] = raw["proposals"].clone();
    }
    progress["unitsTotal"] = json!(total);
    progress["batchTotal"] = json!(total.div_ceil(4));
    progress
}

pub(crate) fn status(db: &Connection, run_id: &str) -> Result<Value> {
    let run = one(db, "SELECT * FROM AnalysisRun WHERE id=?", &[json!(run_id)])?;
    let stored = stored_input(&run);
    let units = stored["units"].as_array().cloned().unwrap_or_default();
    let mut progress = progress_for(&run, units.len());
    let done = progress["doneIds"].as_array().cloned().unwrap_or_default();
    let failed = progress["failedIds"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    progress["unitsDone"] = json!(done.len());
    let chapter_rows = query(
        db,
        "SELECT id,rawTitle,analysisStatus FROM Chapter WHERE projectId=?",
        &[run["projectId"].clone()],
    )?;
    let chapters = chapter_rows
        .into_iter()
        .filter_map(|row| Some((row["id"].as_str()?.to_string(), row)))
        .collect::<HashMap<_, _>>();
    let live = run["status"] == "running"
        && processing()
            .lock()
            .map(|set| set.contains(run_id))
            .unwrap_or(false);
    let stalled = (run["status"] == "running" || run["status"] == "pending")
        && !processing()
            .lock()
            .map(|set| set.contains(run_id))
            .unwrap_or(false);
    if !live {
        progress["currentUnitId"] = Value::Null;
        progress["currentLabel"] = Value::Null;
        progress["activeIds"] = json!([]);
    }
    let active = progress["activeIds"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let unit_views=units.iter().enumerate().map(|(i,unit)|{
        let chapter_id=unit["chapterId"].as_str();
        let chapter=chapter_id.and_then(|id|chapters.get(id));
        let unit_id=unit["id"].as_str().unwrap_or("");
        let unit_status=if live && (progress["currentUnitId"]==unit_id || active.iter().any(|value|value==unit_id)) {"analyzing"}
            else if failed.iter().any(|value|value==unit_id) {"failed"}
            else if done.iter().any(|value|value==unit_id) {"done"}
            else {chapter.and_then(|row|row["analysisStatus"].as_str()).unwrap_or("pending")};
        json!({"id":unit["id"],"index":i+1,"label":chapter.map(|row|&row["rawTitle"]).unwrap_or(&unit["label"]),
            "chapterId":unit["chapterId"],"status":unit_status})
    }).collect::<Vec<_>>();
    let unit_label = if run["taskType"] == "chapter-extract" {
        if run["promptVersion"]
            .as_str()
            .is_some_and(|value| value.starts_with("chapter-extract@2"))
        {
            "批"
        } else {
            "章"
        }
    } else if run["taskType"] == "range-understanding" {
        "批"
    } else if run["taskType"] == "draft" {
        "章"
    } else {
        "项"
    };
    Ok(
        json!({"id":run["id"],"projectId":run["projectId"],"taskType":run["taskType"],
        "taskLabel":task_label(run["taskType"].as_str().unwrap_or("")),"unitLabel":unit_label,"status":if stalled{"stalled"}else{run["status"].as_str().unwrap_or("failed")},
        "progress":progress,"usage":parse(&run,"usageJson"),"error":run["error"],
        "promptVersion":run["promptVersion"],"authorizedAt":run["authorizedAt"],
        "createdAt":run["createdAt"],"startedAt":run["startedAt"],"finishedAt":run["finishedAt"],
        "payload":stored["payload"],"units":unit_views}),
    )
}

fn cancel(db: &Connection, run_id: &str) -> Result<Value> {
    let run = one(db, "SELECT * FROM AnalysisRun WHERE id=?", &[json!(run_id)])?;
    let mut progress = parse(&run, "progressJson");
    progress["activeIds"] = json!([]);
    progress["currentUnitId"] = Value::Null;
    progress["currentLabel"] = Value::Null;
    execute(db,"UPDATE Chapter SET analysisStatus='pending' WHERE projectId=? AND analysisStatus='analyzing'",
        &[run["projectId"].clone()])?;
    execute(
        db,
        "UPDATE AnalysisRun SET status='canceled',progressJson=?,canceledAt=?,finishedAt=?,updatedAt=? WHERE id=?",
        &[json!(progress.to_string()),json!(now()), json!(now()), json!(now()), json!(run_id)],
    )?;
    status(db, run_id)
}

fn resume(db: &Connection, root: &Path, run_id: &str) -> Result<Value> {
    let run = one(db, "SELECT * FROM AnalysisRun WHERE id=?", &[json!(run_id)])?;
    if processing()
        .lock()
        .map(|set| set.contains(run_id))
        .unwrap_or(false)
    {
        return status(db, run_id);
    }
    if run["status"] == "done" || run["status"] == "canceled" {
        return status(db, run_id);
    }
    if run["status"] == "failed" {
        let stored = stored_input(&run);
        let mut progress = progress_for(&run, stored["units"].as_array().map_or(0, Vec::len));
        let failed = progress["failedIds"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if failed.is_empty() {
            return Err("没有可安全重试的失败章节，请重新发起任务。".into());
        }
        if let Some(done) = progress["doneIds"].as_array_mut() {
            done.retain(|id| !failed.contains(id));
        }
        progress["failedIds"] = json!([]);
        progress["errors"] = json!([]);
        progress["activeIds"] = json!([]);
        progress["currentUnitId"] = Value::Null;
        progress["currentLabel"] = Value::Null;
        execute(db,"UPDATE AnalysisRun SET status='running',error=NULL,progressJson=?,updatedAt=? WHERE id=?",
            &[json!(progress.to_string()),json!(now()),json!(run_id)])?;
    }
    execute(db,"UPDATE Chapter SET analysisStatus='pending' WHERE projectId=? AND analysisStatus='analyzing'",
        &[run["projectId"].clone()])?;
    spawn(root.to_path_buf(), run_id.to_string());
    status(db, run_id)
}

fn save_progress(db: &Connection, run_id: &str, progress: &Value) -> Result<()> {
    execute(
        db,
        "UPDATE AnalysisRun SET progressJson=?,updatedAt=? WHERE id=?",
        &[json!(progress.to_string()), json!(now()), json!(run_id)],
    )?;
    Ok(())
}

pub(crate) fn process(db: &mut Connection, root: &Path, run_id: &str) -> Result<()> {
    let run = one(db, "SELECT * FROM AnalysisRun WHERE id=?", &[json!(run_id)])?;
    if run["status"] == "canceled" {
        return Ok(());
    }
    let profile_id = run["modelProfileId"].as_str().ok_or("模型档案不存在。")?;
    let profile = model::resolve(db, root, profile_id)?;
    let stored = stored_input(&run);
    if !profile.is_local && run["authorizedAt"].is_null() {
        return Err("模型档案已改为远端服务，请重新发起任务并授权。".into());
    }
    let units = stored["units"].as_array().cloned().unwrap_or_default();
    let mut progress = progress_for(&run, units.len());
    execute(db,"UPDATE Chapter SET analysisStatus='pending' WHERE projectId=? AND analysisStatus='analyzing'",
        &[run["projectId"].clone()])?;
    execute(db,"UPDATE AnalysisRun SET status='running',startedAt=COALESCE(startedAt,?),error=NULL,updatedAt=? WHERE id=?",
        &[json!(now()),json!(now()),json!(run_id)])?;
    let mut usage = parse(&run, "usageJson");
    let batch_mode = matches!(
        run["taskType"].as_str(),
        Some("chapter-extract" | "range-understanding")
    ) && run["promptVersion"]
        .as_str()
        .is_some_and(|value| {
            value.starts_with("chapter-extract@2") || value.starts_with("range-understanding@1")
        });
    let parallel_draft_mode = matches!(
        run["taskType"].as_str().unwrap_or(""),
        "continuity-check" | "draft-memory"
    ) && units.len() > 1;
    if batch_mode {
        let project_id = run["projectId"].as_str().ok_or("任务项目无效。")?;
        if process_chapter_batches(
            db,
            root,
            run_id,
            &profile,
            project_id,
            &stored["payload"],
            &units,
            &mut progress,
            &mut usage,
        )? {
            return Ok(());
        }
    } else if parallel_draft_mode {
        let project_id = run["projectId"].as_str().ok_or("任务项目无效。")?;
        let check = run["taskType"] == "continuity-check";
        if process_parallel_draft_tasks(
            db,
            root,
            run_id,
            &profile,
            project_id,
            &stored["payload"],
            &units,
            check,
            &mut progress,
            &mut usage,
        )? {
            return Ok(());
        }
    } else {
        let mut supplement_calls = 0usize;
        for (index, unit) in units.iter().enumerate() {
            let state = one(
                db,
                "SELECT status FROM AnalysisRun WHERE id=?",
                &[json!(run_id)],
            )?;
            if state["status"] == "canceled" {
                return Ok(());
            }
            let unit_id = unit["id"].as_str().ok_or("任务章节无效。")?;
            if progress["doneIds"]
                .as_array()
                .is_some_and(|items| items.iter().any(|value| value == unit_id))
            {
                continue;
            }
            let chapter = if run["taskType"] == "chapter-extract" {
                Some(one(
                    db,
                    "SELECT * FROM Chapter WHERE id=? AND projectId=?",
                    &[json!(unit_id), run["projectId"].clone()],
                )?)
            } else {
                None
            };
            progress["batchIndex"] = json!(index / 4 + 1);
            progress["currentUnitId"] = json!(unit_id);
            progress["currentLabel"] = unit["label"].clone();
            save_progress(db, run_id, &progress)?;
            if chapter.is_some() {
                execute(
                    db,
                    "UPDATE Chapter SET analysisStatus='analyzing' WHERE id=?",
                    &[json!(unit_id)],
                )?;
            }
            let project_id = run["projectId"].as_str().ok_or("任务项目无效。")?;
            let outcome = match run["taskType"].as_str().unwrap_or("") {
                "chapter-extract" => run_chapter(
                    db,
                    &profile,
                    run_id,
                    chapter.as_ref().ok_or("章节不存在。")?,
                ),
                "targeted-understanding" => {
                    run_targeted_understanding(db, &profile, run_id, project_id, unit)
                }
                "book-synthesis" => run_book(db, &profile, run_id, project_id),
                "direction" => {
                    run_direction(db, &profile, run_id, project_id, &mut supplement_calls)
                }
                "outline" => run_outline(
                    db,
                    &profile,
                    run_id,
                    project_id,
                    &stored["payload"],
                    &mut supplement_calls,
                ),
                "draft" => run_draft(
                    db,
                    &profile,
                    run_id,
                    project_id,
                    unit_id,
                    &stored["payload"],
                    &mut supplement_calls,
                ),
                "continuity-check" => {
                    crate::draft_tasks::run(db, &profile, run_id, project_id, unit_id, true)
                }
                "continuity-fix" => crate::draft_tasks::fix(
                    db,
                    &profile,
                    run_id,
                    project_id,
                    unit_id,
                    &stored["payload"],
                ),
                "draft-memory" => {
                    crate::draft_tasks::run(db, &profile, run_id, project_id, unit_id, false)
                }
                _ => Err("未知任务类型。".into()),
            };
            let state = one(
                db,
                "SELECT status FROM AnalysisRun WHERE id=?",
                &[json!(run_id)],
            )?;
            if state["status"] == "canceled" {
                let latest = crate::token_usage::run_usage(db, run_id)?;
                execute(
                    db,
                    "UPDATE AnalysisRun SET usageJson=?,updatedAt=? WHERE id=?",
                    &[json!(latest.to_string()), json!(now()), json!(run_id)],
                )?;
                return Ok(());
            }
            match outcome {
                Ok((produced, _)) => {
                    if stored["payload"]["autoAccept"] == true {
                        crate::automation::accept_run(db, run_id)?;
                    }
                    progress["produced"] =
                        json!(progress["produced"].as_u64().unwrap_or(0) + produced as u64);
                    if chapter.is_some() {
                        execute(
                            db,
                            "UPDATE Chapter SET analysisStatus='done' WHERE id=?",
                            &[json!(unit_id)],
                        )?;
                    }
                }
                Err(error) => {
                    progress["errors"]
                        .as_array_mut()
                        .ok_or("任务进度损坏。")?
                        .push(json!(format!(
                            "《{}》：{error}",
                            unit["label"].as_str().unwrap_or("")
                        )));
                    progress["failedIds"]
                        .as_array_mut()
                        .ok_or("任务进度损坏。")?
                        .push(json!(unit_id));
                    if chapter.is_some() {
                        execute(
                            db,
                            "UPDATE Chapter SET analysisStatus='failed' WHERE id=?",
                            &[json!(unit_id)],
                        )?;
                    }
                }
            }
            usage = crate::token_usage::run_usage(db, run_id)?;
            progress["doneIds"]
                .as_array_mut()
                .ok_or("任务进度损坏。")?
                .push(json!(unit_id));
            progress["unitsDone"] = json!(progress["doneIds"].as_array().map_or(0, Vec::len));
            progress["currentUnitId"] = Value::Null;
            progress["currentLabel"] = Value::Null;
            save_progress(db, run_id, &progress)?;
            execute(
                db,
                "UPDATE AnalysisRun SET usageJson=?,updatedAt=? WHERE id=?",
                &[json!(usage.to_string()), json!(now()), json!(run_id)],
            )?;
            if run["taskType"] == "draft"
                && !progress["failedIds"].as_array().is_none_or(Vec::is_empty)
            {
                break;
            }
        }
    }
    let failed = progress["failedIds"]
        .as_array()
        .is_some_and(|items| !items.is_empty());
    let error = progress["errors"]
        .as_array()
        .filter(|items| !items.is_empty())
        .map(|items| {
            items
                .iter()
                .take(8)
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        });
    execute(db,"UPDATE AnalysisRun SET status=?,progressJson=?,usageJson=?,error=?,finishedAt=?,updatedAt=? WHERE id=? AND status!='canceled'",
        &[json!(if failed{"failed"}else{"done"}),json!(progress.to_string()),json!(usage.to_string()),
            json!(error),json!(now()),json!(now()),json!(run_id)])?;
    Ok(())
}

fn chapter_batch_prompt(chapters: &[Value]) -> (String, String, u32) {
    let system = "你是一名严谨的小说文本分析师。唯一依据是章节原文。原文即正典，不得编造。只记录对后续续写有用的关键变化，宁缺毋滥；没有值得长期记忆的变化就留空数组。同一人物、设定、线索、术语使用固定名称作为 key。人物认知区分 known（已知）、misbelieved（误信）、unknown（未知）。只输出一个 JSON 对象，不要输出解释。".to_string();
    let mut prompt = format!("请分析以下 {} 章的原文。\n", chapters.len());
    for (index, chapter) in chapters.iter().enumerate() {
        prompt.push_str(&format!(
            "\n章节 {}：{}\n原文：\n———\n{}\n———\n",
            index + 1,
            chapter["rawTitle"].as_str().unwrap_or(""),
            chapter["content"].as_str().unwrap_or("")
        ));
    }
    prompt.push_str("\n请严格按以下结构输出 JSON，不要输出其他文字：\n{\"chapters\":[{\"summary\":string,\"excerpt\":string,\"characters\":[{\"name\":string,\"state\":string,\"knowledge\":[{\"infoItem\":string,\"relation\":\"known\"|\"misbelieved\"|\"unknown\"}]}],\"settings\":[{\"name\":string,\"detail\":string}],\"threads\":[{\"title\":string,\"detail\":string,\"state\":\"open\"|\"advanced\"|\"resolved\"|\"uncertain\"}],\"glossary\":[{\"term\":string,\"definition\":string}]}]}\n要求：\n1. chapters 数组必须与上面章节顺序一一对应、长度相等；不要输出 index 或其他字段。\n2. summary 概括本章对后续续写有用的关键进展，不超过 400 字；excerpt 必须从本章原文逐字连续复制（不得改写、省略或调整标点、换行），不超过 150 字，用作本章笔记出处；可以直接摘取 10–30 字的原句。\n3. characters 最多 4 个（state 不超过 120 字，knowledge 最多 3 条，infoItem 不超过 60 字）；settings、threads 各最多 2 条，每项 detail 不超过 100 字；glossary 最多 1 条，definition 不超过 80 字；没有就留空数组。\n4. 每条内容简洁具体，不超过 120 字；只写本章新增或发生变化的有效信息，不写流水账和无关描写；普通过场人物、临时物品、一次性招式不要记录。\n5. 除每章的 summary 和 excerpt 外，其他条目不要再附带 excerpt。");
    let max_tokens = (1800 * chapters.len() as u32 + 900).min(8192).max(2304);
    (system, prompt, max_tokens)
}

fn process_parallel_draft_tasks(
    db: &mut Connection,
    root: &Path,
    run_id: &str,
    profile: &model::Profile,
    project_id: &str,
    payload: &Value,
    units: &[Value],
    check: bool,
    progress: &mut Value,
    usage: &mut Value,
) -> Result<bool> {
    let settings = crate::automation::analysis_settings(db)?;
    let configured = payload["concurrency"]
        .as_u64()
        .unwrap_or_else(|| settings["concurrency"].as_u64().unwrap_or(2))
        .clamp(1, 4) as usize;
    // 本地模型通常单卡推理，默认串行避免显存争抢；云端模型按并发设置并行。
    let concurrency = if profile.is_local { 1 } else { configured };
    let auto_accept = payload["autoAccept"] == true;
    loop {
        let state = one(
            db,
            "SELECT status FROM AnalysisRun WHERE id=?",
            &[json!(run_id)],
        )?;
        if state["status"] == "canceled" {
            return Ok(true);
        }
        let done = progress["doneIds"].as_array().cloned().unwrap_or_default();
        let pending = units
            .iter()
            .enumerate()
            .filter(|(_, unit)| {
                !unit["id"]
                    .as_str()
                    .is_some_and(|unit_id| done.iter().any(|value| value == unit_id))
            })
            .take(concurrency)
            .map(|(index, unit)| (index, unit.clone()))
            .collect::<Vec<_>>();
        if pending.is_empty() {
            break;
        }
        progress["activeIds"] = json!(pending
            .iter()
            .map(|(_, unit)| unit["id"].clone())
            .collect::<Vec<_>>());
        progress["currentUnitId"] = pending
            .first()
            .map(|(_, unit)| unit["id"].clone())
            .unwrap_or(Value::Null);
        progress["currentLabel"] = pending
            .first()
            .map(|(_, unit)| unit["label"].clone())
            .unwrap_or(Value::Null);
        progress["batchIndex"] =
            json!(pending.first().map(|(index, _)| index / 4 + 1).unwrap_or(0));
        save_progress(db, run_id, progress)?;

        let mut outcomes: Vec<Option<Result<crate::draft_tasks::PreparedDraftTask>>> =
            pending.iter().map(|_| None).collect();
        thread::scope(|scope| {
            let mut handles = Vec::new();
            for (slot, (_, unit)) in pending.iter().enumerate() {
                let unit_id = unit["id"].as_str().unwrap_or("").to_string();
                let handle = scope.spawn(move || -> Result<crate::draft_tasks::PreparedDraftTask> {
                    let worker_db = crate::database::open_worker(root)?;
                    crate::draft_tasks::prepare_and_request(
                        &worker_db,
                        profile,
                        run_id,
                        project_id,
                        &unit_id,
                        check,
                    )
                });
                handles.push((slot, handle));
            }
            for (slot, handle) in handles {
                outcomes[slot] = Some(
                    handle
                        .join()
                        .unwrap_or_else(|_| Err("任务线程异常终止。".into())),
                );
            }
        });

        let state = one(
            db,
            "SELECT status FROM AnalysisRun WHERE id=?",
            &[json!(run_id)],
        )?;
        if state["status"] == "canceled" {
            *usage = crate::token_usage::run_usage(db, run_id)?;
            execute(
                db,
                "UPDATE AnalysisRun SET usageJson=?,updatedAt=? WHERE id=?",
                &[json!(usage.to_string()), json!(now()), json!(run_id)],
            )?;
            return Ok(true);
        }
        let mut accepted = false;
        for ((_, unit), outcome) in pending.into_iter().zip(outcomes) {
            let unit_id = unit["id"].as_str().unwrap_or("").to_string();
            let label = unit["label"].as_str().unwrap_or("").to_string();
            let result = match outcome.unwrap_or_else(|| Err("任务线程未返回结果。".into())) {
                Ok(prepared) => {
                    crate::draft_tasks::apply_result(db, run_id, project_id, prepared, check)
                }
                Err(error) => Err(error),
            };
            match result {
                Ok((produced, _)) => {
                    progress["produced"] =
                        json!(progress["produced"].as_u64().unwrap_or(0) + produced as u64);
                    accepted = true;
                }
                Err(error) => {
                    progress["errors"]
                        .as_array_mut()
                        .ok_or("任务进度损坏。")?
                        .push(json!(format!("《{label}》：{error}")));
                    progress["failedIds"]
                        .as_array_mut()
                        .ok_or("任务进度损坏。")?
                        .push(json!(unit_id.clone()));
                }
            }
            progress["doneIds"]
                .as_array_mut()
                .ok_or("任务进度损坏。")?
                .push(json!(unit_id));
            progress["unitsDone"] = json!(progress["doneIds"].as_array().map_or(0, Vec::len));
        }
        if auto_accept && accepted {
            crate::automation::accept_run(db, run_id)?;
        }
        progress["activeIds"] = json!([]);
        progress["currentUnitId"] = Value::Null;
        progress["currentLabel"] = Value::Null;
        *usage = crate::token_usage::run_usage(db, run_id)?;
        execute(
            db,
            "UPDATE AnalysisRun SET progressJson=?,usageJson=?,updatedAt=? WHERE id=?",
            &[
                json!(progress.to_string()),
                json!(usage.to_string()),
                json!(now()),
                json!(run_id),
            ],
        )?;
    }
    Ok(false)
}

fn process_chapter_batches(
    db: &mut Connection,
    root: &Path,
    run_id: &str,
    profile: &model::Profile,
    project_id: &str,
    payload: &Value,
    units: &[Value],
    progress: &mut Value,
    usage: &mut Value,
) -> Result<bool> {
    let settings = crate::automation::analysis_settings(db)?;
    let concurrency = payload["concurrency"]
        .as_u64()
        .unwrap_or_else(|| settings["concurrency"].as_u64().unwrap_or(2))
        .clamp(1, 4) as usize;
    let auto_accept = payload["autoAccept"] == true;
    loop {
        let state = one(
            db,
            "SELECT status FROM AnalysisRun WHERE id=?",
            &[json!(run_id)],
        )?;
        if state["status"] == "canceled" {
            return Ok(true);
        }
        let done = progress["doneIds"].as_array().cloned().unwrap_or_default();
        let pending = units
            .iter()
            .enumerate()
            .filter(|(_, unit)| {
                !unit["id"]
                    .as_str()
                    .is_some_and(|unit_id| done.iter().any(|value| value == unit_id))
            })
            .take(concurrency)
            .map(|(index, unit)| (index, unit.clone()))
            .collect::<Vec<_>>();
        if pending.is_empty() {
            break;
        }
        let mut jobs: Vec<(
            usize,
            Value,
            std::result::Result<Vec<Value>, String>,
        )> = Vec::new();
        for (index, unit) in &pending {
            let ids = unit["chapterIds"].as_array().cloned().unwrap_or_default();
            let loaded = ids
                .iter()
                .map(|chapter_id| {
                    one(
                        db,
                        "SELECT * FROM Chapter WHERE id=? AND projectId=?",
                        &[chapter_id.clone(), json!(project_id)],
                    )
                    .map_err(|error| error.to_string())
                })
                .collect::<std::result::Result<Vec<_>, String>>();
            jobs.push((*index, unit.clone(), loaded));
        }
        progress["activeIds"] = json!(pending
            .iter()
            .map(|(_, unit)| unit["id"].clone())
            .collect::<Vec<_>>());
        progress["currentUnitId"] = pending
            .first()
            .map(|(_, unit)| unit["id"].clone())
            .unwrap_or(Value::Null);
        progress["currentLabel"] = pending
            .first()
            .map(|(_, unit)| unit["label"].clone())
            .unwrap_or(Value::Null);
        progress["batchIndex"] =
            json!(pending.first().map(|(index, _)| index / 4 + 1).unwrap_or(0));
        save_progress(db, run_id, progress)?;
        for (_, _, loaded) in &jobs {
            if let Ok(chapters) = loaded {
                for chapter in chapters {
                    execute(
                        db,
                        "UPDATE Chapter SET analysisStatus='analyzing' WHERE id=?",
                        &[chapter["id"].clone()],
                    )?;
                }
            }
        }
        let mut outcomes: Vec<Option<Result<(Value, Value)>>> = jobs.iter().map(|_| None).collect();
        thread::scope(|scope| {
            let mut handles = Vec::new();
            for (slot, (_, _, loaded)) in jobs.iter().enumerate() {
                if let Ok(chapters) = loaded {
                    let chapters = chapters.clone();
                    let handle = scope.spawn(move || -> Result<(Value, Value)> {
                        let worker_db = crate::database::open_worker(root)?;
                        let (system, prompt, max_tokens) = chapter_batch_prompt(&chapters);
                        model::request_tracked(
                            &worker_db,
                            run_id,
                            profile,
                            &system,
                            &prompt,
                            max_tokens,
                            "chapter-extract-v2",
                        )
                    });
                    handles.push((slot, handle));
                }
            }
            for (slot, handle) in handles {
                outcomes[slot] = Some(
                    handle
                        .join()
                        .unwrap_or_else(|_| Err("分析线程异常终止。".into())),
                );
            }
        });
        let state = one(
            db,
            "SELECT status FROM AnalysisRun WHERE id=?",
            &[json!(run_id)],
        )?;
        if state["status"] == "canceled" {
            *usage = crate::token_usage::run_usage(db, run_id)?;
            execute(
                db,
                "UPDATE AnalysisRun SET usageJson=?,updatedAt=? WHERE id=?",
                &[json!(usage.to_string()), json!(now()), json!(run_id)],
            )?;
            return Ok(true);
        }
        let mut accepted = false;
        for ((_, unit, loaded), outcome) in jobs.into_iter().zip(outcomes) {
            let unit_id = unit["id"].as_str().unwrap_or("").to_string();
            let label = unit["label"].as_str().unwrap_or("").to_string();
            let (chapters, outcome) = match loaded {
                Ok(chapters) => (
                    chapters,
                    outcome.unwrap_or_else(|| Err("分析线程未返回结果。".into())),
                ),
                Err(error) => (Vec::new(), Err(error)),
            };
            let result = match outcome {
                Ok((output, _)) => apply_chapter_batch(db, run_id, &chapters, &output),
                Err(error) => Err(error),
            };
            match result {
                Ok(produced) => {
                    progress["produced"] =
                        json!(progress["produced"].as_u64().unwrap_or(0) + produced as u64);
                    for chapter in &chapters {
                        execute(
                            db,
                            "UPDATE Chapter SET analysisStatus='done' WHERE id=?",
                            &[chapter["id"].clone()],
                        )?;
                    }
                    accepted = true;
                }
                Err(error) => {
                    progress["errors"]
                        .as_array_mut()
                        .ok_or("任务进度损坏。")?
                        .push(json!(format!("《{label}》：{error}")));
                    progress["failedIds"]
                        .as_array_mut()
                        .ok_or("任务进度损坏。")?
                        .push(json!(unit_id.clone()));
                    for chapter in &chapters {
                        execute(
                            db,
                            "UPDATE Chapter SET analysisStatus='failed' WHERE id=?",
                            &[chapter["id"].clone()],
                        )?;
                    }
                }
            }
            progress["doneIds"]
                .as_array_mut()
                .ok_or("任务进度损坏。")?
                .push(json!(unit_id));
            progress["unitsDone"] = json!(progress["doneIds"].as_array().map_or(0, Vec::len));
        }
        *usage = crate::token_usage::run_usage(db, run_id)?;
        if accepted && auto_accept {
            crate::automation::accept_run(db, run_id)?;
        }
        progress["activeIds"] = json!([]);
        progress["currentUnitId"] = Value::Null;
        progress["currentLabel"] = Value::Null;
        save_progress(db, run_id, progress)?;
        execute(
            db,
            "UPDATE AnalysisRun SET usageJson=?,updatedAt=? WHERE id=?",
            &[json!(usage.to_string()), json!(now()), json!(run_id)],
        )?;
    }
    Ok(false)
}

fn apply_chapter_batch(
    db: &mut Connection,
    run_id: &str,
    chapters: &[Value],
    output: &Value,
) -> Result<usize> {
    let items = output["chapters"]
        .as_array()
        .ok_or("模型返回格式不正确。")?;
    if items.len() != chapters.len() {
        return Err("模型返回的章节数量与输入不一致。".into());
    }
    let mut ordered = Vec::with_capacity(chapters.len());
    for (chapter, item) in chapters.iter().zip(items.iter()) {
        item["summary"]
            .as_str()
            .filter(|value| !value.trim().is_empty())
            .ok_or("模型未生成章节笔记。")?;
        ordered.push((chapter, item));
    }
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut count = 0usize;
    let relation = |value: &str| match value {
        "known" => "已知",
        "misbelieved" => "误信",
        "unknown" => "未知",
        _ => "未知",
    };
    for (chapter, item) in ordered {
        let excerpts = item["excerpt"]
            .as_str()
            .map(str::trim)
            .filter(|excerpt| {
                !excerpt.is_empty()
                    && chapter["content"]
                        .as_str()
                        .unwrap_or("")
                        .contains(excerpt)
            })
            .map(|excerpt| vec![excerpt.to_string()])
            .unwrap_or_default();
        if proposal(
            &tx,
            run_id,
            chapter,
            "chapter-note",
            &format!("ch:{}", chapter["id"].as_str().unwrap_or("")),
            &format!("笔记：{}", chapter["rawTitle"].as_str().unwrap_or("")),
            item["summary"].as_str().unwrap_or(""),
            "confirmed",
            &excerpts,
        )? {
            count += 1;
        }
        for item in item["characters"].as_array().into_iter().flatten().take(8) {
            let Some(name) = item["name"]
                .as_str()
                .filter(|value| !value.trim().is_empty())
            else {
                continue;
            };
            let mut content = item["state"].as_str().unwrap_or("").trim().to_string();
            let knowledge = item["knowledge"].as_array().cloned().unwrap_or_default();
            if !knowledge.is_empty() {
                content.push_str("\n\n认知：\n");
                content.push_str(
                    &knowledge
                        .iter()
                        .filter_map(|row| {
                            Some(format!(
                                "- {}（{}）",
                                row["infoItem"].as_str()?,
                                relation(row["relation"].as_str().unwrap_or(""))
                            ))
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
            if content.trim().is_empty() {
                continue;
            }
            if proposal(
                &tx,
                run_id,
                chapter,
                "character",
                name,
                name,
                &content,
                "confirmed",
                &[],
            )? {
                count += 1;
            }
        }
        for item in item["settings"].as_array().into_iter().flatten().take(4) {
            if let (Some(name), Some(detail)) = (item["name"].as_str(), item["detail"].as_str()) {
                if proposal(
                    &tx,
                    run_id,
                    chapter,
                    "story-bible",
                    name,
                    name,
                    detail,
                    "confirmed",
                    &[],
                )? {
                    count += 1;
                }
            }
        }
        for item in item["threads"].as_array().into_iter().flatten().take(4) {
            if let (Some(title), Some(detail)) = (item["title"].as_str(), item["detail"].as_str()) {
                let status = match item["state"].as_str() {
                    Some("advanced") => "advanced",
                    Some("resolved") => "resolved",
                    Some("uncertain") => "uncertain",
                    _ => "open",
                };
                if proposal(
                    &tx,
                    run_id,
                    chapter,
                    "thread",
                    title,
                    title,
                    detail,
                    status,
                    &[],
                )? {
                    count += 1;
                }
            }
        }
        for item in item["glossary"].as_array().into_iter().flatten().take(2) {
            if let (Some(term), Some(definition)) =
                (item["term"].as_str(), item["definition"].as_str())
            {
                if proposal(
                    &tx,
                    run_id,
                    chapter,
                    "glossary",
                    term,
                    term,
                    definition,
                    "confirmed",
                    &[],
                )? {
                    count += 1;
                }
            }
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(count)
}

fn citation(chapter: &Value, excerpt: &str) -> Option<Value> {
    let content = chapter["content"].as_str()?;
    let byte_start = content.find(excerpt)?;
    let start = content[..byte_start].encode_utf16().count();
    Some(
        json!({"chapterId":chapter["id"],"excerpt":excerpt,"startOffset":start,
        "endOffset":start+excerpt.encode_utf16().count()}),
    )
}

fn proposal(
    db: &Connection,
    run_id: &str,
    chapter: &Value,
    category: &str,
    key: &str,
    title: &str,
    content: &str,
    status: &str,
    excerpts: &[String],
) -> Result<bool> {
    if content.trim().is_empty() {
        return Ok(false);
    }
    let project_id = chapter["projectId"].as_str().ok_or("章节项目无效。")?;
    let existing=query(db,"SELECT id,isUserEdited,content,status FROM MemoryEntry WHERE projectId=? AND layer='original' AND planId IS NULL AND category=? AND key=? AND isCurrent=1 ORDER BY updatedAt DESC LIMIT 1",
        &[json!(project_id),json!(category),json!(key)])?.into_iter().next();
    if existing.as_ref().is_some_and(|row| {
        row["content"].as_str().unwrap_or("").trim() == content.trim()
            && row["status"].as_str() == Some(status)
    }) {
        return Ok(false);
    }
    let pending = query(db,"SELECT id FROM MemoryProposal WHERE projectId=? AND layer='original' AND planId IS NULL AND category=? AND key=? AND state='pending' AND draftId IS NULL AND TRIM(content)=? AND status=? LIMIT 1",
        &[json!(project_id),json!(category),json!(key),json!(content.trim()),json!(status)])?;
    if !pending.is_empty() {
        return Ok(false);
    }
    let target = existing
        .as_ref()
        .map(|row| row["id"].clone())
        .unwrap_or(Value::Null);
    let kind = if existing
        .as_ref()
        .is_some_and(|row| row["isUserEdited"] == true)
    {
        "conflict"
    } else if existing.is_some() {
        "update"
    } else {
        "add"
    };
    let citations = excerpts
        .iter()
        .filter_map(|excerpt| citation(chapter, excerpt))
        .collect::<Vec<_>>();
    let source_chapters = chapter["id"]
        .as_str()
        .map(|cid| json!([cid]).to_string())
        .unwrap_or_else(|| "[]".into());
    execute(db,"INSERT INTO MemoryProposal(id,projectId,runId,chapterId,kind,category,key,title,content,status,citationsJson,layer,planId,sourceChaptersJson,targetEntryId,reason,state,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,?,?,'original',NULL,?,?,?,'pending',?,?)",
        &[json!(id()),json!(project_id),json!(run_id),chapter["id"].clone(),json!(kind),
            json!(category),json!(key),json!(title),json!(content),json!(status),json!(json!(citations).to_string()),
            json!(source_chapters),target,json!(if kind=="conflict"{Some("目标条目已人工修改，需人工裁决。")}else{None}),json!(now()),json!(now())])?;
    Ok(true)
}

fn run_chapter(
    db: &mut Connection,
    profile: &model::Profile,
    run_id: &str,
    chapter: &Value,
) -> Result<(usize, Value)> {
    let system="你是一名严谨的小说文本分析师。唯一依据是章节原文。原文即正典，不得编造。每项结论必须附有逐字出现的 excerpt。人物认知区分已知、误信、未知。";
    let prompt=format!("章节标题：{}\n请只输出 JSON：{{\"chapterNote\":{{\"summary\":string,\"excerpt\":string}},\"events\":[{{\"description\":string,\"excerpt\":string}}],\"characters\":[{{\"name\":string,\"state\":string,\"knowledge\":[{{\"infoItem\":string,\"relation\":\"known\"|\"misbelieved\"|\"unknown\",\"excerpt\":string}}],\"excerpt\":string}}],\"settings\":[{{\"name\":string,\"detail\":string,\"excerpt\":string}}],\"threads\":[{{\"title\":string,\"detail\":string,\"state\":\"open\"|\"advanced\"|\"resolved\"|\"uncertain\",\"excerpt\":string}}],\"glossary\":[{{\"term\":string,\"definition\":string,\"excerpt\":string}}]}}\n章节原文：\n———\n{}\n———",
        chapter["rawTitle"].as_str().unwrap_or(""),chapter["content"].as_str().unwrap_or(""));
    let (output, usage) = model::request_tracked(
        db,
        run_id,
        profile,
        system,
        &prompt,
        4096,
        "chapter-extract",
    )?;
    if one(
        db,
        "SELECT status FROM AnalysisRun WHERE id=?",
        &[json!(run_id)],
    )?["status"]
        == "canceled"
    {
        return Err("任务已取消。".into());
    }
    let note = &output["chapterNote"];
    let summary = note["summary"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("模型未生成章节笔记。")?;
    let excerpt = note["excerpt"]
        .as_str()
        .filter(|s| chapter["content"].as_str().unwrap_or("").contains(s))
        .ok_or("章节笔记缺少有效原文出处。")?;
    let events = output["events"].as_array().cloned().unwrap_or_default();
    let event_lines = events
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            Some(format!(
                "{}. {}（依据：{}）",
                i + 1,
                item["description"].as_str()?,
                item["excerpt"].as_str()?
            ))
        })
        .collect::<Vec<_>>();
    let mut note_content = summary.to_string();
    if !event_lines.is_empty() {
        note_content.push_str("\n\n");
        note_content.push_str(&event_lines.join("\n"));
    }
    let mut note_excerpts = vec![excerpt.to_string()];
    note_excerpts.extend(
        events
            .iter()
            .filter_map(|item| item["excerpt"].as_str().map(str::to_string)),
    );
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut count = 0usize;
    proposal(
        &tx,
        run_id,
        chapter,
        "chapter-note",
        &format!("ch:{}", chapter["id"].as_str().unwrap_or("")),
        &format!("笔记：{}", chapter["rawTitle"].as_str().unwrap_or("")),
        &note_content,
        "confirmed",
        &note_excerpts,
    )?;
    count += 1;
    let relation = |value: &str| match value {
        "known" => "已知",
        "misbelieved" => "误信",
        "unknown" => "未知",
        _ => "未知",
    };
    for item in output["characters"]
        .as_array()
        .into_iter()
        .flatten()
        .take(40)
    {
        let Some(name) = item["name"].as_str().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let mut content = item["state"].as_str().unwrap_or("").trim().to_string();
        let knowledge = item["knowledge"].as_array().cloned().unwrap_or_default();
        if !knowledge.is_empty() {
            content.push_str("\n\n认知：\n");
            content.push_str(
                &knowledge
                    .iter()
                    .filter_map(|row| {
                        Some(format!(
                            "- {}（{}）",
                            row["infoItem"].as_str()?,
                            relation(row["relation"].as_str().unwrap_or(""))
                        ))
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        if content.trim().is_empty() {
            continue;
        }
        let mut excerpts = item["excerpt"]
            .as_str()
            .map(|s| vec![s.to_string()])
            .unwrap_or_default();
        excerpts.extend(
            knowledge
                .iter()
                .filter_map(|row| row["excerpt"].as_str().map(str::to_string)),
        );
        proposal(
            &tx,
            run_id,
            chapter,
            "character",
            name,
            name,
            &content,
            "confirmed",
            &excerpts,
        )?;
        count += 1;
    }
    for item in output["settings"].as_array().into_iter().flatten().take(40) {
        if let (Some(name), Some(detail)) = (item["name"].as_str(), item["detail"].as_str()) {
            proposal(
                &tx,
                run_id,
                chapter,
                "story-bible",
                name,
                name,
                detail,
                "confirmed",
                &item["excerpt"]
                    .as_str()
                    .map(|s| vec![s.to_string()])
                    .unwrap_or_default(),
            )?;
            count += 1;
        }
    }
    for item in output["threads"].as_array().into_iter().flatten().take(40) {
        if let (Some(title), Some(detail)) = (item["title"].as_str(), item["detail"].as_str()) {
            let status = match item["state"].as_str() {
                Some("advanced") => "advanced",
                Some("resolved") => "resolved",
                Some("uncertain") => "uncertain",
                _ => "open",
            };
            proposal(
                &tx,
                run_id,
                chapter,
                "thread",
                title,
                title,
                detail,
                status,
                &item["excerpt"]
                    .as_str()
                    .map(|s| vec![s.to_string()])
                    .unwrap_or_default(),
            )?;
            count += 1;
        }
    }
    for item in output["glossary"].as_array().into_iter().flatten().take(40) {
        if let (Some(term), Some(definition)) = (item["term"].as_str(), item["definition"].as_str())
        {
            proposal(
                &tx,
                run_id,
                chapter,
                "glossary",
                term,
                term,
                definition,
                "confirmed",
                &item["excerpt"]
                    .as_str()
                    .map(|s| vec![s.to_string()])
                    .unwrap_or_default(),
            )?;
            count += 1;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok((count, usage))
}

fn run_targeted_understanding(
    db: &mut Connection,
    profile: &model::Profile,
    run_id: &str,
    project_id: &str,
    unit: &Value,
) -> Result<(usize, Value)> {
    let query_text = unit["query"].as_str().unwrap_or("").trim();
    let excerpts = unit["excerpts"]
        .as_array()
        .filter(|rows| !rows.is_empty())
        .ok_or("针对性理解缺少检索片段。")?;
    let mut blocks = Vec::new();
    let mut chapter_map = HashMap::new();
    for item in excerpts {
        let cid = item["chapterId"].as_str().unwrap_or("");
        let ordinal = item["ordinal"].as_u64().unwrap_or(0);
        let title = item["title"].as_str().unwrap_or("");
        let body = item["excerpt"].as_str().unwrap_or("");
        if let Ok(row) = one(
            db,
            "SELECT * FROM Chapter WHERE id=? AND projectId=?",
            &[json!(cid), json!(project_id)],
        ) {
            chapter_map.insert(cid.to_string(), row);
        }
        blocks.push(format!(
            "### [chapterId={cid}] 第 {ordinal} 章 · {title}\n{body}"
        ));
    }
    let system = "你是一名严谨的小说文本分析师，正在执行「针对性理解」。只依据提供的目标和节选原文提取与目标高度相关的原著事实（人物、设定、时间线、悬念、术语或概要），不得编造未出现的事实。每条必须标注来源 chapterId，如能引用原文片段请填写逐字 excerpt。";
    let prompt = format!(
        "【理解目标】\n{query_text}\n\n【检索命中的原著相关片段】\n{}\n\n请只返回 JSON：{{\"items\":[{{\"category\":\"character|story-bible|timeline|thread|glossary|summary\",\"key\":string,\"title\":string,\"content\":string,\"status\":\"confirmed|inferred|open|advanced|resolved|uncertain\",\"chapterId\":string,\"excerpt\":string}}]}}。最多 20 条，只提取与理解目标直接相关的信息，不重复无意义流水账。",
        blocks.join("\n\n")
    );
    let (output, usage) = model::request_tracked(
        db,
        run_id,
        profile,
        system,
        &prompt,
        4096,
        "targeted-understanding",
    )?;
    if one(
        db,
        "SELECT status FROM AnalysisRun WHERE id=?",
        &[json!(run_id)],
    )?["status"]
        == "canceled"
    {
        return Err("任务已取消。".into());
    }
    let items = output["items"]
        .as_array()
        .ok_or("针对性理解返回格式无效。")?;
    let fallback_chapter = excerpts
        .first()
        .and_then(|e| e["chapterId"].as_str())
        .and_then(|cid| chapter_map.get(cid));
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut count = 0usize;
    for item in items.iter().take(20) {
        let Some(category) = item["category"].as_str() else {
            continue;
        };
        let title = item["title"].as_str().unwrap_or("").trim();
        let content = item["content"].as_str().unwrap_or("").trim();
        if title.is_empty() || content.is_empty() {
            continue;
        }
        let key = item["key"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(title);
        let status = item["status"].as_str().unwrap_or(if category == "thread" {
            "open"
        } else {
            "confirmed"
        });
        let chapter = item["chapterId"]
            .as_str()
            .and_then(|cid| chapter_map.get(cid))
            .or(fallback_chapter);
        let Some(chapter) = chapter else {
            continue;
        };
        let excerpt_vec = item["excerpt"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| vec![s.to_string()])
            .unwrap_or_default();
        if proposal(
            &tx,
            run_id,
            chapter,
            category,
            key,
            title,
            content,
            status,
            &excerpt_vec,
        )? {
            count += 1;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok((count, usage))
}

fn run_book(
    db: &mut Connection,
    profile: &model::Profile,
    run_id: &str,
    project_id: &str,
) -> Result<(usize, Value)> {
    let ctx = context::build(db, project_id, 1)?;
    if ctx.memory_count == 0 {
        return Err("还没有记忆条目可供参考，请先运行「逐章抽取」。".into());
    }
    let system="你是一名严谨的小说编辑，负责在全书抽取结果之上做统合判断。唯一依据是章节标题、故事记忆与最近原文。不得引入之外的设定、人物或情节；严格区分明述与推断；结局状态只描述文本已到达的状态；拿不准的留作歧义。";
    let prompt=format!("{}\n\n请统合以上内容，只返回 JSON：{{\"overview\":string,\"endingState\":string,\"unresolved\":[{{\"title\":string,\"detail\":string}}],\"constraints\":[string],\"choices\":[string],\"ambiguities\":[string]}}\noverview 为全书概要；endingState 为当前结局状态；unresolved 为未决线索；constraints 为续写约束；choices 为开放选择；ambiguities 为实质歧义。本任务不产出原文出处，结果标记为推断，需经作者确认后才作数。",ctx.text);
    let (output, usage) =
        model::request_tracked(db, run_id, profile, system, &prompt, 4096, "book-synthesis")?;
    if one(
        db,
        "SELECT status FROM AnalysisRun WHERE id=?",
        &[json!(run_id)],
    )?["status"]
        == "canceled"
    {
        return Err("任务已取消。".into());
    }
    let overview = output["overview"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("模型未生成全书概要。")?;
    let ending = output["endingState"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("模型未生成结局状态。")?;
    let list = |field: &str| -> Vec<String> {
        output[field]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row.as_str().map(|s| format!("- {s}")))
            .take(40)
            .collect()
    };
    let unresolved = output["unresolved"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(format!(
                "- {}：{}",
                row["title"].as_str()?,
                row["detail"].as_str()?
            ))
        })
        .take(40)
        .collect::<Vec<_>>();
    let candidates = [
        ("synthesis:overview", "全书概要", overview.to_string()),
        ("synthesis:ending-state", "结局状态", ending.to_string()),
        ("synthesis:unresolved", "未决线索", unresolved.join("\n")),
        (
            "synthesis:constraints",
            "续写约束",
            list("constraints").join("\n"),
        ),
        ("synthesis:choices", "开放选择", list("choices").join("\n")),
        (
            "synthesis:ambiguities",
            "实质歧义",
            list("ambiguities").join("\n"),
        ),
    ];
    let all_chapter_ids: Vec<String> = query(
        db,
        "SELECT id FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(project_id)],
    )?
    .into_iter()
    .filter_map(|row| row["id"].as_str().map(str::to_string))
    .collect();
    let source_chapters = json!(all_chapter_ids).to_string();
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let mut count = 0;
    for (key, title, content) in candidates {
        if content.trim().is_empty() {
            continue;
        }
        let existing=query(&tx,"SELECT id,isUserEdited FROM MemoryEntry WHERE projectId=? AND layer='original' AND planId IS NULL AND category='summary' AND key=? AND isCurrent=1 ORDER BY updatedAt DESC LIMIT 1",
            &[json!(project_id),json!(key)])?.into_iter().next();
        let target = existing
            .as_ref()
            .map(|row| row["id"].clone())
            .unwrap_or(Value::Null);
        let kind = if existing
            .as_ref()
            .is_some_and(|row| row["isUserEdited"] == true)
        {
            "conflict"
        } else if existing.is_some() {
            "update"
        } else {
            "add"
        };
        execute(&tx,"INSERT INTO MemoryProposal(id,projectId,runId,kind,category,key,title,content,status,citationsJson,layer,planId,sourceChaptersJson,targetEntryId,reason,state,createdAt,updatedAt) VALUES(?,?,?,?,'summary',?,?,?,'inferred','[]','original',NULL,?,?,?,'pending',?,?)",
            &[json!(id()),json!(project_id),json!(run_id),json!(kind),json!(key),json!(title),json!(content),
                json!(source_chapters),target,json!(if kind=="conflict"{Some("目标条目已人工修改，需人工裁决。")}else{None}),json!(now()),json!(now())])?;
        count += 1;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok((count, usage))
}

/// 仅在用户显式开启「按需补充理解」且起点前记忆不足时，保守触发一次带预算的起点前针对性理解。
/// 额外请求记入同一 runId 的用量台账；结果先落为原著层提案，不自动改写人工已确认条目。
fn maybe_supplement_understanding(
    db: &mut Connection,
    profile: &model::Profile,
    run_id: &str,
    project_id: &str,
    scope: &context::CreationScope,
    focus: &str,
    ctx: &context::Context,
    supplement_calls: &mut usize,
) -> Result<Option<String>> {
    let settings = crate::automation::analysis_settings(db)?;
    if settings["onDemandUnderstanding"] != true {
        return Ok(None);
    }
    let max_calls = settings["onDemandMaxCalls"].as_u64().unwrap_or(1).clamp(1, 3) as usize;
    if *supplement_calls >= max_calls {
        return Ok(None);
    }
    // 保守触发条件：起点前可用记忆偏少（< 3 条）且存在起点前原著章节和明确检索目标。
    if ctx.memory_count >= 3 || ctx.before_chapter_count == 0 {
        return Ok(None);
    }
    let query_text = focus.trim();
    if query_text.is_empty() {
        return Ok(None);
    }
    if one(
        db,
        "SELECT status FROM AnalysisRun WHERE id=?",
        &[json!(run_id)],
    )?["status"]
        == "canceled"
    {
        return Err("任务已取消。".into());
    }
    let all_chapters = query(
        db,
        "SELECT id,rawTitle,normalizedIndex,content,splitMethod,flagsJson FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(project_id)],
    )?;
    let before_chapters: Vec<Value> = all_chapters
        .into_iter()
        .take(ctx.before_chapter_count)
        .enumerate()
        .map(|(i, mut row)| {
            row["ordinal"] = json!(i + 1);
            row
        })
        .collect();
    let max_chars = settings["onDemandMaxChars"]
        .as_u64()
        .unwrap_or(8000)
        .clamp(2000, 14000) as usize;
    let per_chapter = (max_chars / 2).clamp(1000, 2400);
    let matched = context::retrieve_targeted_chapters(
        &before_chapters,
        query_text,
        4,
        per_chapter,
        max_chars,
    );
    if matched.is_empty() {
        return Ok(None);
    }
    let excerpts: Vec<Value> = matched
        .iter()
        .map(|m| {
            json!({
                "chapterId": m.chapter_id,
                "ordinal": m.ordinal,
                "title": m.title,
                "excerpt": m.excerpt
            })
        })
        .collect();
    let unit = json!({
        "query": query_text.chars().take(600).collect::<String>(),
        "excerpts": excerpts,
    });
    *supplement_calls += 1;
    let _ = scope;
    let (produced, _) = run_targeted_understanding(db, profile, run_id, project_id, &unit)?;
    if produced == 0 {
        return Ok(None);
    }
    let new_proposals = query(
        db,
        "SELECT title,key,content FROM MemoryProposal WHERE runId=? AND layer='original' AND state='pending' ORDER BY createdAt DESC LIMIT 12",
        &[json!(run_id)],
    )?;
    if new_proposals.is_empty() {
        return Ok(None);
    }
    let lines: Vec<String> = new_proposals
        .iter()
        .map(|row| {
            let title = row["title"]
                .as_str()
                .or_else(|| row["key"].as_str())
                .unwrap_or("补充事实");
            format!("- {title}：{}", row["content"].as_str().unwrap_or(""))
        })
        .collect();
    Ok(Some(format!(
        "【按需补充检索到的起点前原著事实（已生成待审阅原著提案，未覆盖人工修改）】\n{}",
        lines.join("\n")
    )))
}

fn run_direction(
    db: &mut Connection,
    profile: &model::Profile,
    run_id: &str,
    project_id: &str,
    supplement_calls: &mut usize,
) -> Result<(usize, Value)> {
    let snap = crate::continuation::creation_snapshot(db, project_id)?;
    let scope = context::CreationScope {
        start_chapter_id: snap.start_chapter_id.clone(),
        start_chapter_number: snap.start_chapter_number,
        requirement: snap.requirement.clone(),
        plan_id: None,
        branch_mode: snap.branch_mode.clone(),
        ref_range: None,
    };
    let ctx = context::build_scoped(db, project_id, 2, &scope.requirement, &scope)?;
    if ctx.memory_count == 0 && ctx.before_chapter_count == 0 {
        return Err("还没有可供参考的章节或记忆条目。".into());
    }
    let supplement = maybe_supplement_understanding(
        db,
        profile,
        run_id,
        project_id,
        &scope,
        &scope.requirement,
        &ctx,
        supplement_calls,
    )?;
    let ctx_text = match supplement {
        Some(extra) => format!("{}\n\n{extra}", ctx.text),
        None => ctx.text.clone(),
    };
    let system = if ctx.is_middle_start && scope.is_follow_mainline() {
        "你是一名小说策划，负责在指定创作起点之上提出可选创作方向。起点及之前的原著剧情与记忆是不可推翻的硬事实；起点之后必须尽量参照原著主线剧情、核心事件与时间线推进，仅在与创作要求冲突处做合理微调，或在合适间隙穿插原创情节，不得无故另起炉灶或推翻原著整体主线。方向之间应有显著差异；只提出方向，不写正文或章纲，不替作者拍板。"
    } else if ctx.is_middle_start || !scope.requirement.is_empty() {
        "你是一名小说策划，负责在指定创作起点之上提出可选创作方向。起点及之前的原著剧情与记忆是已经发生的硬事实，不得推翻；若作者给出创作要求，在起点之后范围内必须优先遵循创作要求；起点之后的原著仅作参考，不再强制续写或继承，可按创作要求修改或改写。方向之间应有显著差异；只提出方向，不写正文或章纲，不替作者拍板。"
    } else {
        "你是一名小说策划，负责在既有故事之上提出可选续写方向。每个方向必须扎根于记忆与最近原文，不得凭空引入新设定。方向之间应有显著差异；只提出方向，不写正文或章纲，不替作者拍板。"
    };
    let prompt=format!("{}\n\n请提出 3 个差异明显的续写方向，只返回 JSON：{{\"candidates\":[{{\"direction\":string,\"summary\":string,\"relatedThreads\":[string]}}]}}。direction 用一句话命名；summary 说明核心冲突、人物选择与既有悬念关系；relatedThreads 使用已有记忆中的线索标题。",ctx_text);
    let (output, usage) =
        model::request_tracked(db, run_id, profile, system, &prompt, 8192, "direction")?;
    if one(
        db,
        "SELECT status FROM AnalysisRun WHERE id=?",
        &[json!(run_id)],
    )?["status"]
        == "canceled"
    {
        return Err("任务已取消。".into());
    }
    let candidates = output["candidates"]
        .as_array()
        .filter(|rows| !rows.is_empty() && rows.len() <= 4)
        .ok_or("模型未生成有效候选方向。")?;
    let mut clean = Vec::new();
    for item in candidates {
        let direction = item["direction"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 300)
            .ok_or("候选方向名称无效。")?;
        let summary = item["summary"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 1500)
            .ok_or("候选方向说明无效。")?;
        let related = item["relatedThreads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 120)
            .take(20)
            .collect::<Vec<_>>();
        clean.push((
            direction.to_string(),
            summary.to_string(),
            json!(related).to_string(),
        ));
    }
    let tx = db.transaction().map_err(|e| e.to_string())?;
    for (direction, summary, related) in &clean {
        let plan_id = id();
        execute(&tx,"INSERT INTO ContinuationPlan(continuationScope,id,projectId,direction,summary,outlineJson,relatedThreadsJson,status,version,startChapterId,startChapterNumber,creationRequirement,branchMode,createdAt,updatedAt) VALUES('project_end',?,?,?,?,'[]',?,'draft',1,?,?,?,?,?,?)",
            &[json!(plan_id),json!(project_id),json!(direction),json!(summary),json!(related),
                json!(snap.start_chapter_id),json!(snap.start_chapter_number),json!(snap.requirement),json!(snap.branch_mode),json!(now()),json!(now())])?;
        if let Some(start_num) = snap.start_chapter_number.filter(|n| *n > 0) {
            crate::chapter_titles::save_plan(&tx, &plan_id, start_num + 1)?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok((clean.len(), usage))
}

fn run_outline(
    db: &mut Connection,
    profile: &model::Profile,
    run_id: &str,
    project_id: &str,
    payload: &Value,
    supplement_calls: &mut usize,
) -> Result<(usize, Value)> {
    let plan_id = resolve_plan_id(db, project_id, payload)?;
    let plan = one(
        db,
        "SELECT * FROM ContinuationPlan WHERE id=? AND projectId=?",
        &[json!(plan_id), json!(project_id)],
    )?;
    let append_mode = payload["appendOutline"] == true;
    let has_drafts = !query(
        db,
        "SELECT id FROM DraftChapter WHERE planId=? LIMIT 1",
        &[json!(plan_id)],
    )?
    .is_empty();
    if !append_mode && has_drafts {
        return Err("这个方向已有草稿，不能直接重生成章纲。请改用「追加下一篇章纲」。".into());
    }
    let existing_outline: Vec<Value> = if append_mode {
        serde_json::from_str::<Value>(plan["outlineJson"].as_str().unwrap_or("[]"))
            .ok()
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let first_number = crate::chapter_titles::plan_first(db, &plan_id)?;
    crate::chapter_titles::save_plan(db, &plan_id, first_number)?;
    let automatic = payload["outlineMode"] == "auto";
    if !automatic
        && payload
            .get("outlineCount")
            .is_some_and(|value| !value.is_null() && value.as_u64().is_none())
    {
        return Err("章纲目标数量应为整数。".into());
    }
    let count = payload["outlineCount"].as_u64().unwrap_or(5);
    if !(1..=30).contains(&count) {
        return Err("章纲目标数量无效。".into());
    }
    let arc_instruction = payload["arcInstruction"]
        .as_str()
        .map(str::trim)
        .unwrap_or("");
    let mut scope = context::CreationScope::from_plan(db, project_id, &plan_id)?;
    let total_chapters = query(
        db,
        "SELECT id FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(project_id)],
    )?;
    let start_ordinal = scope
        .start_chapter_id
        .as_deref()
        .and_then(|cid| {
            total_chapters
                .iter()
                .position(|r| r["id"].as_str() == Some(cid))
                .map(|p| p + 1)
        })
        .or_else(|| {
            scope
                .start_chapter_number
                .filter(|n| *n > 0)
                .map(|n| n as usize)
        })
        .unwrap_or(total_chapters.len());
    let req_ref_start = payload["refStartChapter"]
        .as_u64()
        .filter(|n| *n > 0)
        .map(|n| n as usize);
    let req_ref_end = payload["refEndChapter"]
        .as_u64()
        .filter(|n| *n > 0)
        .map(|n| n as usize);
    let mut resolved_ref_end: Option<i64> = plan["refEndChapterNumber"].as_i64().filter(|n| *n > 0);
    if plan["continuationScope"] != "project_end" && start_ordinal < total_chapters.len() {
        let min_after = start_ordinal + 1;
        let max_after = total_chapters.len();
        if let (Some(rs), Some(re)) = (req_ref_start, req_ref_end) {
            let s = rs.max(min_after).min(max_after);
            let e = re.max(s).min(max_after);
            scope.ref_range = Some((s, e));
            resolved_ref_end = Some(resolved_ref_end.map_or(e as i64, |prev| prev.max(e as i64)));
        } else if let Some(rs) = req_ref_start {
            let s = rs.max(min_after).min(max_after);
            let e = (s + 14).min(max_after);
            scope.ref_range = Some((s, e));
            resolved_ref_end = Some(resolved_ref_end.map_or(e as i64, |prev| prev.max(e as i64)));
        } else if scope.is_follow_mainline() {
            let base = if append_mode {
                resolved_ref_end
                    .map(|n| (n as usize) + 1)
                    .unwrap_or(min_after)
            } else {
                min_after
            };
            let s = base.max(min_after).min(max_after);
            let e = (s + 14).min(max_after);
            scope.ref_range = Some((s, e));
            resolved_ref_end = Some(resolved_ref_end.map_or(e as i64, |prev| prev.max(e as i64)));
        }
    }
    let focus = format!(
        "{}\n{}\n{}\n{}\n{}",
        scope.requirement,
        plan["direction"],
        plan["summary"],
        plan["relatedThreadsJson"],
        arc_instruction
    );
    let ctx = context::build_scoped(db, project_id, 2, &focus, &scope)?;
    let supplement = maybe_supplement_understanding(
        db,
        profile,
        run_id,
        project_id,
        &scope,
        &focus,
        &ctx,
        supplement_calls,
    )?;
    let ctx_text = match supplement {
        Some(extra) => format!("{}\n\n{extra}", ctx.text),
        None => ctx.text.clone(),
    };
    let direction = plan["direction"].as_str().unwrap_or("");
    let summary = plan["summary"].as_str().unwrap_or("");
    let follow_mainline = ctx.is_middle_start && scope.is_follow_mainline();
    let system = if follow_mainline {
        "你是一名小说结构师，负责为已选定方向从指定起点排出接下来若干章的章纲。起点及之前的原著剧情与记忆是不可推翻的硬事实；起点之后必须尽量沿用原著主线剧情、核心事件与时间线骨架，仅在与创作要求冲突处做局部微调，或在合理间隙穿插原创情节，不得无故偏离原著主线。每章请标注 sourceRelation（\"follow\" 表示沿用原著主线、\"adapt\" 表示在原著事件上局部微调、\"original\" 表示间隙原创）以及 originalChapterRef（如 \"原著第144章\" 或 \"原著第144–145章\"，间隙原创可留空）。只排章纲，不写正文。title 只填写纯章名，不要包含“第几章”、序号或 Markdown 标记。仅当作者要求与起点及之前的原著硬事实存在明确冲突时，返回 conflicts 并令 chapters 为空。"
    } else if ctx.is_middle_start || !scope.requirement.is_empty() {
        "你是一名小说结构师，负责为已选定方向从指定起点排出接下来若干章的章纲。起点及之前的原著剧情与记忆是不可推翻的硬事实；起点之后的原著仅作参考，允许按创作要求修改、删除或改写，不视为冲突。严格服务于创作要求与方向，每章推进核心冲突；只排章纲，不写正文。title 只填写纯章名，不要包含“第几章”、序号或 Markdown 标记。仅当作者要求与起点及之前的原著硬事实存在明确冲突时，返回 conflicts 并令 chapters 为空。"
    } else {
        "你是一名小说结构师，负责为已选定方向排出接下来若干章的章纲。严格服务于方向，每章推进核心冲突；不得推翻既有事实。只排章纲，不写正文。title 只填写纯章名，不要包含“第几章”、序号或 Markdown 标记。若作者要求与既有事实存在明确冲突，返回 conflicts 并令 chapters 为空。"
    };
    let start_chapter_num = first_number + existing_outline.len() as i64;
    let length_instruction = if automatic {
        "请根据方向、故事记忆和本段剧情目标智能安排章数，通常 3–8 章，最多 30 章；以自然完成本段剧情为准，不凑章数，并在 notes 中说明篇幅安排理由".to_string()
    } else {
        format!("请为这个方向排出接下来 {count} 章的章纲")
    };
    let mut extra_sections = Vec::new();
    if append_mode && !existing_outline.is_empty() {
        let prev_lines = existing_outline
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                let num = first_number + idx as i64;
                let t = crate::chapter_titles::display_title(&item["title"]);
                let s = item["summary"].as_str().unwrap_or("").trim();
                let rel = match item["sourceRelation"].as_str() {
                    Some("follow") => "【沿用原著】",
                    Some("adapt") => "【微调原著】",
                    Some("original") => "【间隙原创】",
                    _ => "",
                };
                let oref = item["originalChapterRef"].as_str().unwrap_or("").trim();
                let tag = if !oref.is_empty() {
                    format!("{rel}（{oref}）")
                } else {
                    rel.to_string()
                };
                format!("- 第 {num} 章《{t}》{tag}：{s}")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let history = context::draft_history(
            db,
            project_id,
            &plan_id,
            (existing_outline.len() + 1) as i64,
            false,
            &focus,
        )?;
        extra_sections.push(format!(
            "【本分支已有章纲（请紧接其后继续排下一阶段，不要重复已排章节）】\n{prev_lines}\n\n【本分支最近已写正文节选】\n{}",
            history.text
        ));
    }
    if !arc_instruction.is_empty() {
        extra_sections.push(format!("【本篇追加要求】\n{arc_instruction}"));
    }
    let extra_block = if extra_sections.is_empty() {
        String::new()
    } else {
        format!("\n\n{}", extra_sections.join("\n\n"))
    };
    let json_schema_hint = if follow_mainline {
        r#"{"chapters":[{"title":string,"summary":string,"beats":[string],"relatedThreads":[string],"sourceRelation":"follow|adapt|original","originalChapterRef":string}],"notes":string,"conflicts":[string]}"#
    } else {
        r#"{"chapters":[{"title":string,"summary":string,"beats":[string],"relatedThreads":[string]}],"notes":string,"conflicts":[string]}"#
    };
    let prompt = format!(
        "{ctx_text}\n\n【已选定的续写方向】\n{direction}\n【方向说明与作者要求】\n{summary}\n方向说明与创作要求中的剧情目标、人物选择、节奏和禁用情节均需遵循；未来构思不能当作已经发生的故事事实。{extra_block}\n\n{length_instruction}（从第 {start_chapter_num} 章起排），只返回 JSON：{json_schema_hint}。仅当与起点及之前的既有硬事实明确冲突时，请在 conflicts 逐条指出，并令 chapters 为空。"
    );
    let (output, usage) =
        model::request_tracked(db, run_id, profile, system, &prompt, 8192, "outline")?;
    if one(
        db,
        "SELECT status FROM AnalysisRun WHERE id=?",
        &[json!(run_id)],
    )?["status"]
        == "canceled"
    {
        return Err("任务已取消。".into());
    }
    let conflicts = output["conflicts"].as_array().cloned().unwrap_or_default();
    if !conflicts.is_empty() {
        return Err(format!(
            "方向与已有故事事实可能冲突，尚未写入章纲：\n{}",
            conflicts
                .iter()
                .filter_map(Value::as_str)
                .map(|s| format!("• {s}"))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    let chapters = output["chapters"]
        .as_array()
        .filter(|rows| !rows.is_empty() && rows.len() <= 30)
        .ok_or("未生成有效章纲，请重试。")?;
    let mut clean = existing_outline;
    let added_count = chapters.len();
    for item in chapters {
        let title = item["title"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 120)
            .ok_or("章纲标题无效。")?;
        let summary = item["summary"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 1200)
            .ok_or("章纲内容无效。")?;
        let strings = |field: &str| max_strings(item, field, 20);
        let mut entry = json!({
            "index": clean.len() + 1,
            "title": title,
            "summary": summary,
            "beats": strings("beats"),
            "relatedThreads": strings("relatedThreads"),
        });
        if let Some(rel) = item["sourceRelation"]
            .as_str()
            .map(str::trim)
            .filter(|s| matches!(*s, "follow" | "adapt" | "original"))
        {
            entry["sourceRelation"] = json!(rel);
        }
        if let Some(oref) = item["originalChapterRef"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            entry["originalChapterRef"] = json!(oref.chars().take(120).collect::<String>());
        }
        clean.push(entry);
    }
    let mut patch = json!({"outline": clean, "expectedVersion": plan["version"]});
    if let Some(end_num) = resolved_ref_end {
        patch["refEndChapterNumber"] = json!(end_num);
    }
    crate::continuation::update_plan(db, project_id, &plan_id, &patch)?;
    Ok((added_count, usage))
}

fn max_strings(item: &Value, field: &str, limit: usize) -> Vec<String> {
    item[field]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .take(limit)
        .map(str::to_string)
        .collect()
}

fn run_draft(
    db: &mut Connection,
    profile: &model::Profile,
    run_id: &str,
    project_id: &str,
    unit_id: &str,
    payload: &Value,
    supplement_calls: &mut usize,
) -> Result<(usize, Value)> {
    let index = unit_id
        .strip_prefix("draft-")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|value| *value > 0)
        .ok_or("草稿任务编号无效。")?;
    let plan_id = resolve_plan_id(db, project_id, payload)?;
    let plan = one(
        db,
        "SELECT * FROM ContinuationPlan WHERE id=? AND projectId=?",
        &[json!(plan_id), json!(project_id)],
    )?;
    let outline: Value =
        serde_json::from_str(plan["outlineJson"].as_str().unwrap_or("[]")).unwrap_or(json!([]));
    let item = outline
        .as_array()
        .and_then(|items| items.iter().find(|item| item["index"] == index))
        .ok_or("章纲里没有这章。")?
        .clone();
    let before=query(db,"SELECT id,version FROM DraftChapter WHERE projectId=? AND planId=? AND \"index\"=? LIMIT 1",
        &[json!(project_id),json!(plan_id),json!(index)])?.into_iter().next();
    let scope = context::CreationScope::from_plan(db, project_id, &plan_id)?;
    let focus = format!(
        "{}\n{}\n{}\n{}",
        scope.requirement, plan["direction"], plan["summary"], item
    );
    let ctx = context::build_scoped(db, project_id, 3, &focus, &scope)?;
    let supplement = maybe_supplement_understanding(
        db,
        profile,
        run_id,
        project_id,
        &scope,
        &focus,
        &ctx,
        supplement_calls,
    )?;
    let ctx_text = match supplement {
        Some(extra) => format!("{}\n\n{extra}", ctx.text),
        None => ctx.text.clone(),
    };
    let history = context::draft_history_with_budget(
        db,
        project_id,
        &plan_id,
        index,
        false,
        &focus,
        context::ContextBudget::draft_history_budget("draft"),
    )?;
    let beats = max_strings(&item, "beats", 20)
        .into_iter()
        .map(|s| format!("- {s}"))
        .collect::<Vec<_>>()
        .join("\n");
    let related = max_strings(&item, "relatedThreads", 20).join("、");
    let previous_text = format!(
        "【本方向此前正文（按章序节选，未发生的章纲不是事实）】\n{}",
        history.text
    );
    let source_relation_line = match item["sourceRelation"].as_str() {
        Some("follow") => {
            let oref = item["originalChapterRef"].as_str().unwrap_or("").trim();
            if oref.is_empty() {
                "与原著关系：沿用原著主线\n".to_string()
            } else {
                format!("与原著关系：沿用原著主线（{oref}）\n")
            }
        }
        Some("adapt") => {
            let oref = item["originalChapterRef"].as_str().unwrap_or("").trim();
            if oref.is_empty() {
                "与原著关系：在原著主线上局部微调\n".to_string()
            } else {
                format!("与原著关系：在原著主线上局部微调（{oref}）\n")
            }
        }
        Some("original") => "与原著关系：间隙原创（需自然承前启后，不破坏原著后续主线衔接）\n".to_string(),
        _ => String::new(),
    };
    let system = if ctx.is_middle_start && scope.is_follow_mainline() {
        "你是一名小说续写者，负责按既定章纲写出这一章的正文。起点及之前的原著事实不可推翻；在起点之后范围内，请以原著后续主线骨架为基础，同时优先落实创作要求和本分支已生成正文与创作记忆；若本章标注为沿用或微调原著，请贴合对应原著事件推进并自然融入分支变化；若标注为间隙原创，请自然承前启后且不破坏原著后续主线衔接。只写本章，不提前写后章，不写总结或作者按；title 只填写纯章名，不含章号；content 不要重复章节标题或章号。"
    } else if ctx.is_middle_start || !scope.requirement.is_empty() {
        "你是一名小说续写者，负责按既定章纲写出这一章的正文。起点及之前的原著事实不可推翻；在起点之后范围内，优先遵循创作要求和本分支已生成正文与创作记忆，起点之后的原著仅作参考。只写本章，不提前写后章，不写总结或作者按；title 只填写纯章名，不含章号；content 不要重复章节标题或章号。"
    } else {
        "你是一名小说续写者，负责按既定章纲写出这一章的正文。严格承接已确认的故事事实，与前情保持连贯；只写本章，不提前写后章，不写总结或作者按；title 只填写纯章名，不含章号；content 不要重复章节标题或章号；遵循方向说明中的目标、节奏和禁用情节。"
    };
    let prompt=format!("{}\n\n【已选定的续写方向】\n{}\n【方向说明与作者要求】\n{}\n【本章章纲（第 {} 章）】\n标题：{}\n{}走向：{}\n关键节拍：\n{}\n承接线索：{}\n{}\n请写出本章正文，只返回 JSON：{{\"title\":string,\"content\":string}}。content 为不少于 1800 字（不含空白）的自然段正文，不含元信息或 Markdown 标记。",
        ctx_text,plan["direction"].as_str().unwrap_or(""),plan["summary"].as_str().unwrap_or(""),
        crate::chapter_titles::plan_first(db, &plan_id)? + index - 1,crate::chapter_titles::display_title(&item["title"]),source_relation_line,item["summary"].as_str().unwrap_or(""),beats,related,previous_text);
    let (output, usage) =
        model::request_tracked(db, run_id, profile, system, &prompt, 8192, "draft")?;
    if one(
        db,
        "SELECT status FROM AnalysisRun WHERE id=?",
        &[json!(run_id)],
    )?["status"]
        == "canceled"
    {
        return Err("任务已取消。".into());
    }
    let title = output["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 120)
        .ok_or("模型草稿标题无效。")?;
    let title = crate::chapter_titles::display_title(&json!(title));
    let content = output["content"]
        .as_str()
        .map(str::trim)
        .filter(|s| s.encode_utf16().count() >= 50 && s.encode_utf16().count() <= 200000)
        .ok_or("模型草稿正文过短或过长。")?;
    crate::model_schema::validate_draft(content)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    let current=query(&tx,"SELECT id,version FROM DraftChapter WHERE projectId=? AND planId=? AND \"index\"=? LIMIT 1",
        &[json!(project_id),json!(plan_id),json!(index)])?.into_iter().next();
    if current.as_ref().map(|row| (&row["id"], &row["version"]))
        != before.as_ref().map(|row| (&row["id"], &row["version"]))
    {
        return Err("草稿已被其他操作修改，请重新生成。".into());
    }
    let latest = context::draft_history(&tx, project_id, &plan_id, index, false, &focus)?;
    if latest.drafts != history.drafts {
        return Err("前文已修改，请重新生成。".into());
    }
    crate::continuation::invalidate_checks(&tx, project_id, &plan_id)?;
    let draft_id = if let Some(current) = current {
        let draft_id = current["id"].as_str().ok_or("草稿编号无效。")?.to_string();
        execute(&tx,"UPDATE DraftChapter SET title=?,content=?,outlineItemJson=?,version=version+1,memoryUpdateStatus='none',continuityCheckJson='{}',updatedAt=? WHERE id=?",
            &[json!(title),json!(content),json!(item.to_string()),json!(now()),json!(draft_id)])?;
        draft_id
    } else {
        let draft_id = id();
        execute(&tx,"INSERT INTO DraftChapter(id,projectId,planId,\"index\",title,content,outlineItemJson,version,continuityCheckJson,memoryUpdateStatus,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,1,'{}','none',?,?)",
            &[json!(draft_id),json!(project_id),json!(plan_id),json!(index),json!(title),json!(content),
                json!(item.to_string()),json!(now()),json!(now())])?;
        draft_id
    };
    execute(
        &tx,
        "DELETE FROM MemoryProposal WHERE draftId=? AND state='pending'",
        &[json!(draft_id)],
    )?;
    execute(
        &tx,
        "DELETE FROM ContinuityIssue WHERE draftId=?",
        &[json!(draft_id)],
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok((1, usage))
}
