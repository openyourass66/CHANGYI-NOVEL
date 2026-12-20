use crate::{
    analysis,
    database::{execute, id, now, one, query, Result},
    model,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread,
};

static RUNNING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
fn running() -> &'static Mutex<HashSet<String>> {
    RUNNING.get_or_init(|| Mutex::new(HashSet::new()))
}
pub(crate) fn live(id: &str) -> bool {
    running().lock().map(|r| r.contains(id)).unwrap_or(false)
}
fn decode(row: &Value, field: &str) -> Value {
    serde_json::from_str(row[field].as_str().unwrap_or("{}")).unwrap_or(json!({}))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rolling {
    length_mode: String,
    target_chapters: Option<usize>,
    max_chapters_per_run: usize,
    #[serde(rename = "chaptersPerRound", default = "default_chapters_per_round")]
    chapters_per_run: usize,
    #[serde(default)]
    pause_reason: Option<String>,
    #[serde(default)]
    conflict_details: Vec<Value>,
    auto_fix_mode: String,
    batch_review: bool,
    batch_memory: bool,
    core_memory_first: bool,
    target_draft_chars: usize,
    stage_note: Option<String>,
    round: usize,
    initial_drafts: usize,
    generated_in_run: usize,
    arc_status: Option<String>,
    stop_reason: Option<String>,
}

fn default_chapters_per_round() -> usize {
    crate::continuation::CreationWorkflowSettings::default().chapters_per_round
}

impl Rolling {
    fn from_request(db: &Connection, project: &str, body: &Value) -> Result<Self> {
        let settings = crate::continuation::creation_workflow_settings(db, project)?;
        let mode = match body.get("lengthMode").filter(|value| !value.is_null()) {
            Some(value) => value.as_str().ok_or("续写篇幅模式无效。")?,
            None if !body["outlineCount"].is_null() => "fixed",
            None => "auto_arc",
        };
        if !matches!(mode, "fixed" | "auto_arc") {
            return Err("续写篇幅模式无效。".into());
        }
        let number = |field: &str| -> Result<Option<usize>> {
            body.get(field)
                .filter(|value| !value.is_null())
                .map(|value| {
                    value
                        .as_u64()
                        .filter(|n| (1..=100).contains(n))
                        .map(|n| n as usize)
                        .ok_or_else(|| format!("{field} 必须为 1–100 的整数。"))
                })
                .transpose()
        };
        let chapters_per_run = number("chaptersPerRound")?.unwrap_or(settings.chapters_per_round);
        if !(1..=10).contains(&chapters_per_run) {
            return Err("每轮章数须为 1 至 10 的整数。".into());
        }
        let target = number("targetChapters")?;
        let outline_count = number("outlineCount")?;
        let auto_fix_mode = body
            .get("autoFixMode")
            .map(|v| v.as_str().ok_or("自动修订模式无效。"))
            .transpose()?
            .unwrap_or(settings.auto_fix_mode.as_str());
        if !matches!(auto_fix_mode, "error_only" | "none" | "all") {
            return Err("自动修订模式无效。".into());
        }
        let flag = |field: &str, default| -> Result<bool> {
            body.get(field)
                .map(|value| {
                    value
                        .as_bool()
                        .ok_or_else(|| format!("{field} 必须为布尔值。"))
                })
                .transpose()
                .map(|value| value.unwrap_or(default))
        };
        let stage_note = body
            .get("stageNote")
            .filter(|v| !v.is_null())
            .map(|v| v.as_str().map(str::trim).ok_or("阶段插话必须为文本。"))
            .transpose()?
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        Ok(Self {
            chapters_per_run,
            pause_reason: None,
            conflict_details: Vec::new(),
            length_mode: mode.into(),
            target_chapters: (mode == "fixed").then(|| target.or(outline_count).unwrap_or(5)),
            max_chapters_per_run: number("maxChaptersPerRun")?
                .unwrap_or(settings.max_chapters_per_run),
            auto_fix_mode: auto_fix_mode.into(),
            batch_review: flag("batchReview", settings.batch_review)?,
            batch_memory: flag("batchMemory", settings.batch_memory)?,
            core_memory_first: flag("coreMemoryFirst", settings.core_memory_first)?,
            target_draft_chars: settings.target_draft_chars,
            stage_note,
            round: 1,
            initial_drafts: 0,
            generated_in_run: 0,
            arc_status: None,
            stop_reason: None,
        })
    }

    fn limit(&self) -> usize {
        self.target_chapters.unwrap_or(self.max_chapters_per_run).min(self.max_chapters_per_run)
    }

    fn stop_reason(&self) -> Option<&'static str> {
        if self.target_chapters.is_some_and(|target| self.generated_in_run >= target) {
            Some("target_reached")
        } else if self.target_chapters.is_none() && self.arc_status.as_deref() == Some("concluding") {
            Some("concluded")
        } else {
            (self.generated_in_run >= self.max_chapters_per_run).then_some("safety_cap")
        }
    }

    fn round_steps(&self, plan_id: &str, min: i64, max: i64) -> Vec<Value> {
        let payload = json!({"planId":plan_id,"minIndex":min,"maxIndex":max,"round":self.round,"rolling":true,
            "coreMemoryFirst":self.core_memory_first,"targetDraftChars":self.target_draft_chars});
        let mut steps = vec![
            json!({"taskType":"draft","payload":payload}),
            json!({"taskType":"continuity-check","payload":payload}),
        ];
        steps[1]["payload"]["batchMode"] = json!(self.batch_review);
        if self.auto_fix_mode != "none" {
            steps.push(json!({"taskType":"continuity-fix","payload":payload}));
            let fix = steps.last_mut().unwrap();
            fix["payload"]["severityFilter"] = json!(self.auto_fix_mode);
            fix["payload"]["autoRecheck"] = json!(false);
        }
        steps.push(json!({"taskType":"draft-memory","payload":payload}));
        steps.last_mut().unwrap()["payload"]["batchMode"] = json!(self.batch_memory);
        steps
    }

    fn outline_step(&self, plan_id: &str, min: usize, max: usize) -> Value {
        json!({"taskType":"outline","payload":{"planId":plan_id,"append":true,"rolling":true,
            "outlineMode":if self.target_chapters.is_some(){"fixed"}else{"auto"},
            "minChapterCount":min,"maxChapterCount":max,"outlineCount":max,
            "stageNote":self.stage_note,"round":self.round,"coreMemoryFirst":self.core_memory_first}})
    }
}

fn draft_count(db: &Connection, project: &str, plan: &str) -> Result<usize> {
    db.query_row(
        "SELECT COUNT(*) FROM DraftChapter WHERE projectId=? AND planId=?",
        [project, plan],
        |row| row.get(0),
    )
    .map_err(|error| error.to_string())
}

fn pending_outline(plan: &Value, drafts: &HashSet<i64>) -> Vec<i64> {
    let outline = decode(plan, "outlineJson");
    let mut indices: Vec<_> = outline
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["index"].as_i64())
        .filter(|index| !drafts.contains(index))
        .collect();
    indices.sort_unstable();
    indices.dedup();
    indices
}

fn outstanding(db: &Connection, plan: &Value) -> Result<Vec<i64>> {
    let drafts = query(
        db,
        "SELECT \"index\" FROM DraftChapter WHERE planId=?",
        &[plan["id"].clone()],
    )?;
    Ok(pending_outline(
        plan,
        &drafts
            .into_iter()
            .filter_map(|row| row["index"].as_i64())
            .collect(),
    ))
}

fn new_round(db: &Connection, project: &str, plan: &str, rolling: &Rolling) -> Result<Vec<Value>> {
    let row = one(
        db,
        "SELECT * FROM ContinuationPlan WHERE id=? AND projectId=?",
        &[json!(plan), json!(project)],
    )?;
    let remaining = rolling.limit().saturating_sub(rolling.generated_in_run);
    if remaining == 0 {
        return Err("本次自动续写已达到章数限制。".into());
    }
    let max = remaining.min(rolling.chapters_per_run);
    let pending = outstanding(db, &row)?;
    if let Some(first) = pending.first() {
        return Ok(rolling.round_steps(plan, *first, pending[pending.len().min(max) - 1]));
    }
    Ok(vec![rolling.outline_step(plan, if rolling.target_chapters.is_some() { max } else { 1 }, max)])
}

fn request_budget(rolling: &Rolling, pending: usize, ceiling: bool) -> (usize, usize) {
    let fixed = rolling.target_chapters.is_some();
    let mut remaining = rolling.limit();
    let mut prepared = pending;
    let mut requests = 0;
    let mut rounds = 0;
    while remaining > 0 {
        let outline_needed = prepared == 0;
        let count = remaining.min(rolling.chapters_per_run);
        let count = if outline_needed {
            requests += 1;
            if fixed { count } else { 1 }
        } else {
            let count = count.min(prepared);
            prepared -= count;
            count
        };
        remaining -= count;
        rounds += 1;
        requests += count;
        let review_requests = if rolling.batch_review { if count > 6 { 2 } else { 1 } } else { count };
        requests += review_requests;
        requests += if rolling.batch_memory { 1 } else { count + 1 };
        if ceiling && rolling.auto_fix_mode != "none" {
            requests += count + review_requests;
        }
        if !fixed && !ceiling && outline_needed {
            break;
        }
    }
    (requests, rounds)
}

fn estimate(db: &Connection, root: &Path, project: &str, body: &Value) -> Result<Value> {
    if body.get("kind").is_some_and(|kind| kind != "continue") {
        return Err("仅支持预估自动续写。".into());
    }
    let plan_id = body["planId"].as_str().ok_or("请选择续写方向。")?;
    let plan = one(
        db,
        "SELECT * FROM ContinuationPlan WHERE id=? AND projectId=?",
        &[json!(plan_id), json!(project)],
    )?;
    let rolling = Rolling::from_request(db, project, body)?;
    let pending = outstanding(db, &plan)?.len();
    let (min, _) = request_budget(&rolling, pending, false);
    let (mut max, rounds) = request_budget(&rolling, pending, true);
    if rolling.target_chapters.is_none() {
        // Each round could enter full review and reveal a gap requiring another round.
        let initial = draft_count(db, project, plan_id)?;
        max += (1..=rolling.limit()).map(|added| (initial + added).div_ceil(4)).sum::<usize>();
    }
    let scope = crate::context::CreationScope::from_plan(db, project, plan_id)?;
    let compact = crate::context::build_draft_window(
        db,
        project,
        plan_id,
        1,
        &Value::Null,
        &scope,
        "",
        rolling.core_memory_first,
    )?
    .is_some();
    let chapter_budget = crate::context::draft_context_char_budget(compact);
    let mut request = rolling.outline_step(plan_id, 1, rolling.limit().min(rolling.chapters_per_run));
    request["profileId"] = body["profileId"].clone();
    let mut preview = analysis::preview(db, root, project, &request)?["preview"].clone();
    let total_chars = preview["totalChars"].as_u64().unwrap_or(0) as usize
        + chapter_budget * rolling.limit()
        + (max.saturating_sub(rolling.limit() + 1)) * chapter_budget;
    preview["unitCount"] = json!(rolling.limit());
    preview["chapterCount"] = json!(rolling.limit());
    preview["unitLabel"] = json!("章");
    preview["requestCount"] = json!(max);
    preview["totalChars"] = json!(total_chars);
    preview["estimatedPromptChars"] = json!(total_chars);
    preview["avgPromptChars"] = json!(total_chars.div_ceil(max.max(1)));
    preview["taskLabel"] = json!("分轮滚动自动续写");
    preview["note"] = json!(format!("本次授权涵盖章纲、正文、连续性审查与修订、记忆沉淀及全篇通查，预计 {min}–{max} 次请求，异常重试另计。发送内容包括创作红线、方向蓝图、相关原文和记忆以及续写正文。"));
    Ok(
        json!({"estimatedRequestsMin":min,"estimatedRequestsMax":max,
        "legacyRequestsEstimate":1+rolling.limit()*3,"estimatedRounds":rounds,
        "maxChaptersPerRun":rolling.max_chapters_per_run,"chaptersPerRound":rolling.chapters_per_run,"lengthMode":rolling.length_mode,
        "targetChapters":rolling.target_chapters,"contextCharsPerChapter":chapter_budget,"preview":preview}),
    )
}
pub fn active(db: &Connection, project: &str) -> Result<bool> {
    Ok(!query(
        db,
        "SELECT id FROM NativeWorkflow WHERE projectId=? AND status='running'",
        &[json!(project)],
    )?
    .is_empty())
}
pub fn settings(db: &Connection, project: &str) -> Result<Value> {
    one(
        db,
        "SELECT id FROM NovelProject WHERE id=?",
        &[json!(project)],
    )?;
    global_settings(db)
}
pub fn global_settings(db: &Connection) -> Result<Value> {
    let row = one(
        db,
        "SELECT autoAccept,autoSynthesis FROM NativeGlobalAutomation WHERE id=1",
        &[],
    )?;
    Ok(json!({"autoAccept":row["autoAccept"]==1,"autoSynthesis":row["autoSynthesis"]==1}))
}

pub fn analysis_settings(db: &Connection) -> Result<Value> {
    let row = one(
        db,
        "SELECT modelProfileId,batchSize,concurrency,skipAnalyzed,onDemandUnderstanding,onDemandMaxCalls,onDemandMaxChars FROM NativeAnalysisSettings WHERE id=1",
        &[],
    )?;
    let profile = row["modelProfileId"].as_str().map(str::to_string);
    let profile = profile.filter(|id| {
        query(db, "SELECT id FROM ModelProfile WHERE id=?", &[json!(id)])
            .map(|rows| !rows.is_empty())
            .unwrap_or(false)
    });
    Ok(json!({
        "modelProfileId":profile,
        "batchSize":row["batchSize"],
        "concurrency":row["concurrency"],
        "skipAnalyzed":row["skipAnalyzed"]==1,
        "onDemandUnderstanding":row["onDemandUnderstanding"]==1,
        "onDemandMaxCalls":row["onDemandMaxCalls"],
        "onDemandMaxChars":row["onDemandMaxChars"]
    }))
}

fn patch_analysis_settings(db: &Connection, body: &Value) -> Result<Value> {
    let mut value = analysis_settings(db)?;
    if let Some(v) = body.get("modelProfileId") {
        if v.is_null() {
            value["modelProfileId"] = Value::Null;
        } else {
            let id = v.as_str().map(str::trim).ok_or("分析模型配置无效。")?;
            if id.is_empty() {
                value["modelProfileId"] = Value::Null;
            } else {
                one(db, "SELECT id FROM ModelProfile WHERE id=?", &[json!(id)])
                    .map_err(|_| "模型档案不存在。".to_string())?;
                value["modelProfileId"] = json!(id);
            }
        }
    }
    if let Some(v) = body.get("batchSize") {
        let n = v.as_i64().ok_or("分析配置必须为整数。")?;
        if !(1..=8).contains(&n) {
            return Err("每批章节数需在 1 到 8 之间。".into());
        }
        value["batchSize"] = json!(n);
    }
    if let Some(v) = body.get("concurrency") {
        let n = v.as_i64().ok_or("分析配置必须为整数。")?;
        if !(1..=4).contains(&n) {
            return Err("并发请求数需在 1 到 4 之间。".into());
        }
        value["concurrency"] = json!(n);
    }
    if let Some(v) = body.get("skipAnalyzed") {
        if !v.is_boolean() {
            return Err("配置必须为开关值。".into());
        }
        value["skipAnalyzed"] = v.clone();
    }
    if let Some(v) = body.get("onDemandUnderstanding") {
        if !v.is_boolean() {
            return Err("按需补充理解必须为开关值。".into());
        }
        value["onDemandUnderstanding"] = v.clone();
    }
    if let Some(v) = body.get("onDemandMaxCalls") {
        let n = v.as_i64().ok_or("按需补充次数上限必须为整数。")?;
        if !(1..=3).contains(&n) {
            return Err("按需补充次数上限需在 1 到 3 之间。".into());
        }
        value["onDemandMaxCalls"] = json!(n);
    }
    if let Some(v) = body.get("onDemandMaxChars") {
        let n = v.as_i64().ok_or("按需补充字符预算必须为整数。")?;
        if !(2000..=14000).contains(&n) {
            return Err("按需补充字符预算需在 2000 到 14000 之间。".into());
        }
        value["onDemandMaxChars"] = json!(n);
    }
    execute(
        db,
        "UPDATE NativeAnalysisSettings SET modelProfileId=?,batchSize=?,concurrency=?,skipAnalyzed=?,onDemandUnderstanding=?,onDemandMaxCalls=?,onDemandMaxChars=? WHERE id=1",
        &[
            value["modelProfileId"].clone(),
            value["batchSize"].clone(),
            value["concurrency"].clone(),
            json!(if value["skipAnalyzed"] == true { 1 } else { 0 }),
            json!(if value["onDemandUnderstanding"] == true { 1 } else { 0 }),
            value["onDemandMaxCalls"].clone(),
            value["onDemandMaxChars"].clone(),
        ],
    )?;
    Ok(value)
}

pub fn accept_run(db: &mut Connection, run: &str) -> Result<()> {
    for row in query(
        db,
        "SELECT id FROM MemoryProposal WHERE runId=? AND state='pending' ORDER BY createdAt,id",
        &[json!(run)],
    )? {
        crate::proposals::accept(db, row["id"].as_str().ok_or("提案编号无效。")?)?;
    }
    Ok(())
}
fn fingerprint(db: &Connection, root: &Path, profile: &str) -> Result<Value> {
    let p = model::resolve(db, root, profile)?;
    Ok(json!({"provider":p.provider,"model":p.model,"baseUrl":p.base_url,"isLocal":p.is_local}))
}
pub fn route(
    db: &mut Connection,
    root: &Path,
    method: &str,
    parts: &[&str],
    body: &Value,
) -> Option<Result<Value>> {
    Some(match (method, parts) {
        ("GET", ["api", "settings", "automation"]) => global_settings(db),
        ("GET", ["api", "projects", project, "automation"]) => settings(db, project),
        ("GET", ["api", "settings", "analysis"]) => analysis_settings(db),
        ("PATCH", ["api", "settings", "analysis"]) => patch_analysis_settings(db, body),
        ("PATCH", ["api", "settings", "automation"]) => (|| {
            let mut value = global_settings(db)?;
            for field in ["autoAccept", "autoSynthesis"] {
                if let Some(v) = body.get(field) {
                    if !v.is_boolean() {
                        return Err("配置必须为开关值。".into());
                    }
                    value[field] = v.clone();
                }
            }
            if body.get("sound").is_some() {
                return Err("声音提醒使用固定规则，无需配置。".into());
            }
            execute(
                db,
                "UPDATE NativeGlobalAutomation SET autoAccept=?,autoSynthesis=? WHERE id=1",
                &[value["autoAccept"].clone(), value["autoSynthesis"].clone()],
            )?;
            Ok(value)
        })(),
        ("GET", ["api", "workflows"]) => list(db),
        ("POST", ["api", "projects", project, "workflows"]) => start(db, root, project, body),
        ("POST", ["api", "projects", project, "workflows", "estimate"]) => {
            estimate(db, root, project, body)
        }
        ("POST", ["api", "workflows", workflow, "ack"]) => {
            if let Some(run) = workflow.strip_prefix("run-") {
                execute(db,"INSERT OR IGNORE INTO NativeTaskNotice(runId,status) SELECT id,status FROM AnalysisRun WHERE id=?", &[json!(run)]).map(|_|json!({"ok":true}))
            } else {
                execute(
                    db,
                    "UPDATE NativeWorkflow SET notified=1 WHERE id=?",
                    &[json!(workflow)],
                )
                .map(|_| json!({"ok":true}))
            }
        }
        ("POST", ["api", "workflows", workflow, "cancel"]) => cancel(db, workflow),
        ("POST", ["api", "workflows", workflow, "pause"]) => interrupt(db, workflow, "paused"),
        ("POST", ["api", "workflows", workflow, "resume"]) => (|| {
            let row = one(
                db,
                "SELECT * FROM NativeWorkflow WHERE id=?",
                &[json!(workflow)],
            )?;
            if row["status"] == "done" || row["status"] == "canceled" {
                return Err("该流程已经结束。".into());
            }
            let config = decode(&row, "configJson");
            if config["rolling"]["stopReason"] == "safety_cap" {
                return Err("本次续写已达到章数上限，请从当前进度发起新一轮流程。".into());
            }
            if live(workflow) {
                return if row["status"] == "running" {
                    Ok(json!({"ok":true}))
                } else {
                    Err("当前模型请求正在停止，请稍后继续。".into())
                };
            }
            if fingerprint(
                db,
                root,
                config["profileId"].as_str().ok_or("模型不存在。")?,
            )? != config["profile"]
            {
                return Err("模型配置已改变，请重新启动并授权。".into());
            }
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|e| e.to_string())?;
            let current = one(
                &tx,
                "SELECT projectId,status,runId FROM NativeWorkflow WHERE id=?",
                &[json!(workflow)],
            )?;
            if current["status"] == "done" || current["status"] == "canceled" {
                return Err("该流程已经结束。".into());
            }
            if !query(&tx,"SELECT id FROM AnalysisRun WHERE projectId=? AND id IS NOT ? AND status IN ('pending','running') LIMIT 1",
                &[current["projectId"].clone(),current["runId"].clone()])?.is_empty() {
                return Err("请先完成或取消当前任务。".into());
            }
            if current["status"] == "paused" {
                execute(&tx,"UPDATE AnalysisRun SET status='pending',canceledAt=NULL,finishedAt=NULL WHERE id=? AND status='canceled'", &[current["runId"].clone()])?;
            }
            execute(&tx,"UPDATE NativeWorkflow SET status='running',error=NULL,notified=0,updatedAt=? WHERE id=? AND status NOT IN ('done','canceled')", &[json!(now()),json!(workflow)])?;
            tx.commit().map_err(|e| e.to_string())?;
            spawn(root.to_path_buf(), workflow.to_string());
            Ok(json!({"ok":true}))
        })(),
        _ => return None,
    })
}
fn list(db: &Connection) -> Result<Value> {
    let snapshot = db.unchecked_transaction().map_err(|e| e.to_string())?;
    let result = list_snapshot(&snapshot)?;
    snapshot.commit().map_err(|e| e.to_string())?;
    Ok(result)
}
fn list_snapshot(db: &Connection) -> Result<Value> {
    let mut rows = query(db,"SELECT w.*,p.name AS projectName,k.id AS workId FROM NativeWorkflow w JOIN NovelProject p ON p.id=w.projectId LEFT JOIN NativeWorkflowWork a ON a.workflowId=w.id LEFT JOIN NativeWork k ON k.id=a.workId AND k.deletedAt IS NULL ORDER BY w.createdAt DESC", &[])?;
    for row in &mut rows {
        let steps = decode(row, "stepsJson");
        row["steps"] = steps.clone();
        let config = decode(row, "configJson");
        row["planId"] = config["planId"].clone();
        let rolling = &config["rolling"];
        for field in [
            "round",
            "lengthMode",
            "targetChapters",
            "maxChaptersPerRun",
            "generatedInRun",
            "arcStatus",
            "stopReason",
            "chaptersPerRound",
            "pauseReason",
            "conflictDetails",
        ] {
            row[field] = rolling[field].clone();
        }
        if rolling.is_object() && row["chaptersPerRound"].is_null() {
            row["chaptersPerRound"] = json!(default_chapters_per_round());
        }
        if let (Some(project), Some(plan), Some(initial)) = (
            row["projectId"].as_str(),
            row["planId"].as_str(),
            rolling["initialDrafts"].as_u64(),
        ) {
            if rolling["stopReason"] != "safety_cap" && matches!(
                row["status"].as_str(),
                Some("running" | "paused" | "failed")
            ) {
                row["generatedInRun"] =
                    json!(draft_count(db, project, plan)?.saturating_sub(initial as usize));
            }
        }
        let index = row["step"].as_u64().unwrap_or(0) as usize;
        row["currentTask"] = steps
            .as_array()
            .and_then(|items| items.get(index).or_else(|| items.last()))
            .map(|step| step["taskType"].clone())
            .unwrap_or(Value::Null);
        let runs = query(db, "SELECT id,taskType FROM AnalysisRun WHERE projectId=? AND json_extract(inputRangeJson,'$.payload.workflowId')=? ORDER BY createdAt DESC,rowid DESC",
            &[row["projectId"].clone(),row["id"].clone()])?;
        let mut task_runs = serde_json::Map::new();
        for run in runs {
            if let Some(task) = run["taskType"].as_str() {
                if !task_runs.contains_key(task) {
                    task_runs.insert(
                        task.to_string(),
                        analysis::status(db, run["id"].as_str().ok_or("任务不存在。")?)?,
                    );
                }
            }
        }
        row["taskRuns"] = Value::Object(task_runs);
        row["plan"] = if let (Some(project), Some(plan)) =
            (row["projectId"].as_str(), row["planId"].as_str())
        {
            if query(
                db,
                "SELECT id FROM ContinuationPlan WHERE id=? AND projectId=?",
                &[json!(plan), json!(project)],
            )?
            .is_empty()
            {
                Value::Null
            } else {
                crate::continuation::plan(db, project, plan)?
            }
        } else {
            Value::Null
        };
        row["sound"] = json!(true);
        if row["status"] == "running" && !live(row["id"].as_str().unwrap_or("")) {
            row["status"] = json!("stalled");
        }
        row["run"] = if let Some(id) = row["runId"].as_str() {
            analysis::status(db, id)?
        } else {
            Value::Null
        };
        row.as_object_mut().unwrap().remove("configJson");
    }
    let standalone = query(db,"SELECT r.id,r.projectId,p.name AS projectName FROM AnalysisRun r JOIN NovelProject p ON p.id=r.projectId WHERE NOT EXISTS (SELECT 1 FROM NativeWorkflow w WHERE w.id=json_extract(r.inputRangeJson,'$.payload.workflowId')) AND NOT EXISTS (SELECT 1 FROM NativeTaskNotice n WHERE n.runId=r.id AND n.status=r.status) ORDER BY r.createdAt DESC LIMIT 30", &[])?;
    for row in standalone {
        let run = analysis::status(db, row["id"].as_str().ok_or("任务不存在。")?)?;
        rows.push(json!({"id":format!("run-{}",row["id"].as_str().unwrap_or("")),"projectId":row["projectId"],"projectName":row["projectName"],"kind":"single","status":run["status"],"currentTask":run["taskType"],"run":run,"notified":0,"sound":true,
            "round":null,"lengthMode":null,"targetChapters":null,"maxChaptersPerRun":null,"generatedInRun":null,"arcStatus":null,"stopReason":null,"chaptersPerRound":null,"pauseReason":null,"conflictDetails":null}));
    }
    Ok(json!({"workflows":rows}))
}
pub fn start(db: &mut Connection, root: &Path, project: &str, body: &Value) -> Result<Value> {
    if active(db, project)? {
        return Err("该项目已有自动流程，请先完成或停止。".into());
    }
    if !query(
        db,
        "SELECT id FROM AnalysisRun WHERE projectId=? AND status IN ('pending','running')",
        &[json!(project)],
    )?
    .is_empty()
    {
        return Err("请先完成或取消当前任务。".into());
    }
    let profile_id = body["profileId"].as_str().ok_or("请选择模型。")?;
    let profile = fingerprint(db, root, profile_id)?;
    if profile["isLocal"] != true && body["authorized"] != true {
        return Err("请先授权本次完整自动流程。".into());
    }
    let kind = body["kind"].as_str().unwrap_or("understand");
    let mut steps = vec![];
    let mut rolling_config = Value::Null;
    if kind == "understand" {
        steps.push(json!({"taskType":"chapter-extract","chapterIds":body["chapterIds"]}));
        if settings(db, project)?["autoSynthesis"] == true {
            steps.push(json!({"taskType":"book-synthesis"}));
        }
    } else if kind == "continue" {
        let plan_id = body["planId"].as_str().ok_or("请选择续写方向。")?;
        let plan = one(
            db,
            "SELECT * FROM ContinuationPlan WHERE id=? AND projectId=?",
            &[json!(plan_id), json!(project)],
        )?;
        if !query(db,
            "SELECT id FROM NativeWorkflow WHERE projectId=? AND status='paused'
                AND json_extract(configJson,'$.planId')=?
                AND json_extract(configJson,'$.rolling.stopReason') IS NOT 'safety_cap' LIMIT 1",
            &[json!(project), json!(plan_id)])?.is_empty() {
            return Err("本方向有已暂停的自动流程，请先恢复或取消。".into());
        }
        if query(
            db,
            "SELECT id FROM Chapter WHERE projectId=? LIMIT 1",
            &[json!(project)],
        )?
        .is_empty()
            && query(
                db,
                "SELECT id FROM MemoryEntry WHERE projectId=? AND isCurrent=1 LIMIT 1",
                &[json!(project)],
            )?
            .is_empty()
        {
            return Err("请先导入原著或积累故事记忆。".into());
        }
        let outline: Value =
            serde_json::from_str(plan["outlineJson"].as_str().unwrap_or("[]")).unwrap_or(json!([]));
        // Explicit legacy automatic outlines select the previous single-pass workflow.
        let legacy_auto = body["outlineMode"] == "auto"
            && body["outlineCount"].is_null()
            && [
                "lengthMode",
                "targetChapters",
                "maxChaptersPerRun",
                "chaptersPerRound",
                "autoFixMode",
                "batchReview",
                "batchMemory",
                "coreMemoryFirst",
                "stageNote",
            ]
            .iter()
            .all(|key| body.get(key).is_none());
        if !legacy_auto {
            let mut rolling = Rolling::from_request(db, project, body)?;
            rolling.initial_drafts = draft_count(db, project, plan_id)?;
            let previous: i64 = db.query_row(
                "SELECT COALESCE(MAX(round),0) FROM (
                    SELECT CAST(json_extract(configJson,'$.rolling.round') AS INTEGER) AS round
                    FROM NativeWorkflow WHERE projectId=?1 AND json_extract(configJson,'$.planId')=?2
                    UNION ALL
                    SELECT CAST(json_extract(arcProgressJson,'$.lastRound') AS INTEGER)
                    FROM ContinuationPlan WHERE projectId=?1 AND id=?2
                    UNION ALL
                    SELECT CAST(substr(key,5) AS INTEGER)
                    FROM MemoryEntry WHERE projectId=?1 AND planId=?2 AND category='summary' AND key GLOB 'arc:[0-9]*'
                )",
                [project, plan_id], |row| row.get(0),
            ).map_err(|e| e.to_string())?;
            rolling.round = (previous.max(0) as usize) + 1;
            steps = new_round(db, project, plan_id, &rolling)?;
            rolling_config = json!(rolling);
        } else {
            if outline.as_array().is_none_or(Vec::is_empty) {
                steps.push(
                    json!({"taskType":"outline","payload":{"planId":plan_id,"outlineMode":"auto"}}),
                );
            }
            if outline.as_array().is_none_or(Vec::is_empty) || !outstanding(db, &plan)?.is_empty() {
                steps.push(json!({"taskType":"draft","payload":{"planId":plan_id}}));
            }
            for task in ["continuity-check", "continuity-fix", "draft-memory"] {
                steps.push(json!({"taskType":task,"payload":{"planId":plan_id,"batchMode":false}}));
            }
        }
    } else {
        return Err("流程类型无效。".into());
    }
    let workflow = id();
    let config = json!({"profileId":profile_id,"authorized":body["authorized"],"profile":profile,"autoAccept":settings(db,project)?["autoAccept"],"planId":body["planId"],"rolling":rolling_config});
    let tx = db.transaction().map_err(|e| e.to_string())?;
    execute(&tx,"INSERT INTO NativeWorkflow(id,projectId,kind,stepsJson,configJson,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?)", &[json!(workflow),json!(project),json!(kind),json!(json!(steps).to_string()),json!(config.to_string()),json!(now()),json!(now())])?;
    let mut first = steps[0].clone();
    first["profileId"] = json!(profile_id);
    first["authorized"] = body["authorized"].clone();
    first["workflowId"] = json!(workflow);
    first["autoAccept"] = config["autoAccept"].clone();
    let result = analysis::start(&tx, root, project, &first)?;
    execute(
        &tx,
        "UPDATE NativeWorkflow SET runId=? WHERE id=?",
        &[result["runId"].clone(), json!(workflow)],
    )?;
    if kind == "continue" {
        execute(&tx,"UPDATE ContinuationPlan SET status=CASE WHEN id=? THEN 'active' WHEN status='active' THEN 'draft' ELSE status END WHERE projectId=?", &[body["planId"].clone(),json!(project)])?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    spawn(root.to_path_buf(), workflow.clone());
    Ok(json!({"workflowId":workflow,"runId":result["runId"]}))
}
fn cancel(db: &mut Connection, workflow: &str) -> Result<Value> {
    interrupt(db, workflow, "canceled")
}
fn interrupt(db: &mut Connection, workflow: &str, status: &str) -> Result<Value> {
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let row = one(
        &tx,
        "SELECT * FROM NativeWorkflow WHERE id=?",
        &[json!(workflow)],
    )?;
    if row["status"] == "done" || row["status"] == "canceled" {
        return Ok(json!({"ok":true}));
    }
    let mut config = decode(&row, "configJson");
    if let (Some(project), Some(plan), Some(initial)) = (
        row["projectId"].as_str(),
        config["planId"].as_str(),
        config["rolling"]["initialDrafts"].as_u64(),
    ) {
        if status == "canceled" {
            config["rolling"]["generatedInRun"] =
                json!(draft_count(&tx, project, plan)?.saturating_sub(initial as usize));
        }
    }
    execute(
        &tx,
        "UPDATE NativeWorkflow SET status=?,configJson=?,updatedAt=? WHERE id=?",
        &[
            json!(status),
            json!(config.to_string()),
            json!(now()),
            json!(workflow),
        ],
    )?;
    execute(&tx,"UPDATE AnalysisRun SET status='canceled',canceledAt=?,finishedAt=?,updatedAt=? WHERE id=? AND status IN ('pending','running','failed')", &[json!(now()),json!(now()),json!(now()),row["runId"].clone()])?;
    execute(&tx,"UPDATE Chapter SET analysisStatus='pending' WHERE projectId=? AND analysisStatus='analyzing'", &[row["projectId"].clone()])?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(json!({"ok":true}))
}
fn spawn(root: PathBuf, workflow: String) {
    if !running()
        .lock()
        .map(|mut r| r.insert(workflow.clone()))
        .unwrap_or(false)
    {
        return;
    }
    thread::spawn(move || {
        let result = (|| {
            let mut db = crate::database::open(&root)?;
            process(&mut db, &root, &workflow)
        })();
        if let Err(error) = result {
            if let Ok(db) = crate::database::open(&root) {
                let _ = execute(&db,"UPDATE NativeWorkflow SET status='failed',error=?,updatedAt=? WHERE id=? AND status='running'", &[json!(error),json!(now()),json!(workflow)]);
            }
        }
        if let Ok(mut r) = running().lock() {
            r.remove(&workflow);
        }
    });
}
fn process(db: &mut Connection, root: &Path, workflow: &str) -> Result<()> {
    loop {
        let row = one(
            db,
            "SELECT * FROM NativeWorkflow WHERE id=?",
            &[json!(workflow)],
        )?;
        if row["status"] != "running" {
            return Ok(());
        }
        let config = decode(&row, "configJson");
        let profile_id = config["profileId"].as_str().ok_or("模型不存在。")?;
        if fingerprint(db, root, profile_id)? != config["profile"] {
            return Err("模型配置已改变，请重新发起流程并授权。".into());
        }
        let steps = decode(&row, "stepsJson");
        let index = row["step"].as_u64().unwrap_or(0) as usize;
        let Some(step) = steps.as_array().and_then(|s| s.get(index)) else {
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(|e| e.to_string())?;
            let current = one(
                &tx,
                "SELECT * FROM NativeWorkflow WHERE id=?",
                &[json!(workflow)],
            )?;
            if current["status"] != "running" {
                return Ok(());
            }
            let finished = now();
            let mut config = config;
            let mut through_index = None;
            let mut status = "done";
            if !config["rolling"].is_null() {
                let last = steps.as_array().and_then(|items| items.last()).ok_or("本轮缺少流程步骤。")?;
                through_index = Some(last["payload"]["maxIndex"].as_i64().ok_or("本轮缺少结束章序。")?);
                let mut rolling: Rolling =
                    serde_json::from_value(config["rolling"].clone()).map_err(|e| e.to_string())?;
                let project = row["projectId"].as_str().ok_or("项目不存在。")?;
                let plan = config["planId"].as_str().ok_or("续写方向不存在。")?;
                let generated =
                    draft_count(&tx, project, plan)?.saturating_sub(rolling.initial_drafts);
                if generated <= rolling.generated_in_run {
                    return Err("本轮没有新增正文，请检查当前方向的章纲。".into());
                }
                if rolling.target_chapters.is_none() && last["taskType"] == "draft-memory" {
                    let guidance = crate::context::CreationGuidance::load(&tx, project, Some(plan))?;
                    if guidance.progress["lastRound"] == rolling.round
                        && guidance.progress["pendingGoals"].as_array().is_some_and(Vec::is_empty)
                    {
                        crate::works::archive(&tx, &current, finished, through_index)?;
                        let mut steps = steps.as_array().cloned().ok_or("流程步骤无效。")?;
                        steps.push(json!({"taskType":"full-arc-check","payload":{
                            "planId":plan,"maxIndex":through_index,"fullArc":true,"rolling":true}}));
                        execute(&tx, "UPDATE NativeWorkflow SET stepsJson=?,updatedAt=? WHERE id=?",
                            &[json!(json!(steps).to_string()),json!(finished),json!(workflow)])?;
                        tx.commit().map_err(|e| e.to_string())?;
                        continue;
                    }
                }
                if last["taskType"] != "full-arc-check" || config["rolling"]["fullArcRunId"].is_null() {
                    rolling.arc_status = Some("continuing".into());
                }
                rolling.generated_in_run = generated;
                rolling.stop_reason = rolling.stop_reason().map(str::to_owned);
                if rolling.stop_reason.is_none() {
                    crate::works::archive(&tx, &current, finished, through_index)?;
                    rolling.round += 1;
                    rolling.arc_status = None;
                    let mut steps = steps.as_array().cloned().ok_or("流程步骤无效。")?;
                    steps.extend(new_round(&tx, project, plan, &rolling)?);
                    config["rolling"] = json!(rolling);
                    execute(
                        &tx,
                        "UPDATE NativeWorkflow SET stepsJson=?,configJson=?,updatedAt=? WHERE id=?",
                        &[
                            json!(json!(steps).to_string()),
                            json!(config.to_string()),
                            json!(finished),
                            json!(workflow),
                        ],
                    )?;
                    tx.commit().map_err(|e| e.to_string())?;
                    continue;
                }
                if rolling.stop_reason.as_deref() == Some("concluded") {
                    let review = config["rolling"]["fullArcRunId"].as_str().ok_or("全篇通查尚未通过。")?;
                    let drafts = crate::draft_tasks::scoped_drafts(&tx, project, plan, None, &Value::Null)?;
                    crate::draft_tasks::ensure_checked(&drafts, Some(review))?;
                    through_index = None;
                    execute(&tx, "UPDATE ContinuationPlan SET status='done',updatedAt=? WHERE id=? AND projectId=?",
                        &[json!(finished),json!(plan),json!(project)])?;
                } else if rolling.stop_reason.as_deref() == Some("safety_cap") {
                    if last["taskType"] == "draft-memory" {
                        crate::works::archive(&tx, &current, finished, through_index)?;
                    }
                    // Keep the direction open for another run.
                    status = "paused";
                }
                config["rolling"] = json!(rolling);
            }
            if current["kind"] == "continue" && status == "done" {
                crate::works::archive(&tx, &current, finished, through_index)?;
            }
            execute(
                &tx,
                "UPDATE NativeWorkflow SET status=?,configJson=?,updatedAt=? WHERE id=?",
                &[json!(status), json!(config.to_string()), json!(finished), json!(workflow)],
            )?;
            tx.commit().map_err(|e| e.to_string())?;
            return Ok(());
        };
        let run_id = if let Some(run) = row["runId"].as_str() {
            run.to_string()
        } else {
            if step["taskType"] == "continuity-fix" {
                let project_id = row["projectId"].as_str().ok_or("项目不存在。")?;
                let plan_id = step["payload"]["planId"].as_str().unwrap_or("");
                let needing = crate::draft_tasks::drafts_needing_fix(
                    db,
                    project_id,
                    plan_id,
                    None,
                    &step["payload"],
                )?;
                if needing.is_empty() {
                    execute(
                        db,
                        "UPDATE NativeWorkflow SET step=step+1,runId=NULL,updatedAt=? WHERE id=? AND status='running'",
                        &[json!(now()), json!(workflow)],
                    )?;
                    continue;
                }
            }
            let tx = db.transaction().map_err(|e| e.to_string())?;
            // Recheck cancellation while holding the write transaction.
            if one(
                &tx,
                "SELECT status FROM NativeWorkflow WHERE id=?",
                &[json!(workflow)],
            )?["status"]
                != "running"
            {
                return Ok(());
            }
            let mut body = step.clone();
            body["profileId"] = json!(profile_id);
            body["authorized"] = config["authorized"].clone();
            body["workflowId"] = json!(workflow);
            body["autoAccept"] = config["autoAccept"].clone();
            let result = analysis::start(
                &tx,
                root,
                row["projectId"].as_str().ok_or("项目不存在。")?,
                &body,
            )?;
            let run = result["runId"]
                .as_str()
                .ok_or("任务创建失败。")?
                .to_string();
            execute(
                &tx,
                "UPDATE NativeWorkflow SET runId=?,updatedAt=? WHERE id=?",
                &[json!(run), json!(now()), json!(workflow)],
            )?;
            tx.commit().map_err(|e| e.to_string())?;
            run
        };
        let state = one(
            db,
            "SELECT status FROM AnalysisRun WHERE id=?",
            &[json!(run_id)],
        )?;
        if state["status"] != "done" {
            analysis::process_managed(db, root, &run_id)?;
        }
        let state = one(
            db,
            "SELECT status,error FROM AnalysisRun WHERE id=?",
            &[json!(run_id)],
        )?;
        if state["status"] == "canceled" {
            execute(db,"UPDATE NativeWorkflow SET status='canceled',updatedAt=? WHERE id=? AND status='running'",
                &[json!(now()),json!(workflow)])?;
            return Ok(());
        }
        if state["status"] != "done" {
            return Err(state["error"]
                .as_str()
                .unwrap_or("任务失败，请继续未完成部分。")
                .into());
        }
        if step["taskType"] == "chapter-extract"
            && config["autoAccept"] != true
            && steps.as_array().is_some_and(|s| s.len() > index + 1)
        {
            let pending = query(db,"SELECT id FROM MemoryProposal WHERE runId=? AND state IN ('pending','conflicted') LIMIT 1", &[json!(run_id)])?;
            if !pending.is_empty() {
                return Err("请先审阅并采纳本次分析记忆，再继续全书统合。".into());
            }
        }
        if step["taskType"] == "outline" && !config["rolling"].is_null() {
            let progress = analysis::status(db, &run_id)?["progress"].clone();
            let min = progress["minIndex"]
                .as_i64()
                .ok_or("本轮章纲缺少起始章序。")?;
            let max = progress["maxIndex"]
                .as_i64()
                .ok_or("本轮章纲缺少结束章序。")?;
            let mut config = config;
            let mut rolling: Rolling =
                serde_json::from_value(config["rolling"].clone()).map_err(|e| e.to_string())?;
            let plan = config["planId"].as_str().ok_or("续写方向不存在。")?;
            rolling.arc_status = Some("continuing".to_owned());
            let mut steps = steps.as_array().cloned().ok_or("流程步骤无效。")?;
            steps.extend(rolling.round_steps(plan, min, max));
            config["rolling"] = json!(rolling);
            execute(db,"UPDATE NativeWorkflow SET step=step+1,runId=NULL,stepsJson=?,configJson=?,updatedAt=? WHERE id=? AND status='running'",
                &[json!(json!(steps).to_string()),json!(config.to_string()),json!(now()),json!(workflow)])?;
        } else if !config["rolling"].is_null() && matches!(step["taskType"].as_str(), Some("continuity-check" | "continuity-fix" | "full-arc-check")) {
            advance_review(db, &row, &run_id, step, steps.clone(), config)?;
        } else {
            execute(db,"UPDATE NativeWorkflow SET step=step+1,runId=NULL,updatedAt=? WHERE id=? AND status='running'", &[json!(now()),json!(workflow)])?;
        }
    }
}

fn conflict_details(db: &Connection, project: &str, plan: &str, payload: &Value) -> Result<Vec<Value>> {
    let min = payload["minIndex"].as_i64();
    let max = payload["maxIndex"].as_i64();
    let rows = query(db, "SELECT i.id AS issueId,i.category,i.description,i.evidenceJson,
            d.id,d.planId,d.title,d.\"index\"
        FROM ContinuityIssue i JOIN DraftChapter d ON d.id=i.draftId
        WHERE d.projectId=? AND d.planId=? AND i.severity='error' AND i.status IN ('open','accepted')
          AND (? IS NULL OR d.\"index\">=?) AND (? IS NULL OR d.\"index\"<=?)
        ORDER BY d.\"index\",i.createdAt,i.id",
        &[json!(project),json!(plan),json!(min),json!(min),json!(max),json!(max)])?;
    rows.into_iter().map(|row| {
        let evidence = decode(&row, "evidenceJson");
        let target = evidence.as_array().and_then(|parts| parts.iter().skip(1).find_map(|part| {
            part["draftId"].as_str().or_else(|| part["entryId"].as_str()).map(str::to_owned)
        }));
        Ok(json!({"draftId":row["id"],"chapterNumber":crate::chapter_titles::draft_number(db, &row)?,
            "chapterTitle":crate::chapter_titles::display_title(&row["title"]),
            "issueId":row["issueId"],"category":row["category"],"description":row["description"],
            "excerpt":evidence[0]["excerpt"],"targetRef":target}))
    }).collect()
}

fn advance_review(db: &mut Connection, row: &Value, run: &str, step: &Value, mut steps: Value, mut config: Value) -> Result<()> {
    let project = row["projectId"].as_str().ok_or("项目不存在。")?;
    let plan = config["planId"].as_str().ok_or("续写方向不存在。")?;
    let index = row["step"].as_u64().unwrap_or(0) as usize;
    let payload = &step["payload"];
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|e| e.to_string())?;
    if one(&tx, "SELECT status FROM NativeWorkflow WHERE id=?", &[row["id"].clone()])?["status"] != "running" {
        return Ok(());
    }
    let mut next = index + 1;
    let mut status = "running";
    match step["taskType"].as_str() {
        Some("continuity-fix") => {
            let run = one(&tx, "SELECT inputRangeJson FROM AnalysisRun WHERE id=?", &[json!(run)])?;
            let input = decode(&run, "inputRangeJson");
            let ids = input["units"].as_array().into_iter().flatten()
                .filter_map(|unit| unit["id"].as_str()?.strip_prefix("fix-")).collect::<Vec<_>>();
            let mut recheck = json!({"taskType":"continuity-check","payload":payload});
            recheck["payload"]["recheck"] = json!(true);
            recheck["payload"]["batchMode"] = config["rolling"]["batchReview"].clone();
            recheck["payload"]["draftIds"] = json!(ids);
            steps.as_array_mut().ok_or("流程步骤无效。")?.insert(next, recheck);
        }
        Some("continuity-check") => {
            let errors = conflict_details(&tx, project, plan, payload)?;
            let fix_follows = steps[next]["taskType"] == "continuity-fix" && payload["recheck"] != true;
            if !errors.is_empty() && !fix_follows {
                status = "paused";
                next = index;
                config["rolling"]["pauseReason"] = json!("unresolved_conflict");
                config["rolling"]["conflictDetails"] = json!(errors);
                // An author edit can invalidate checks for the entire round before resuming.
                steps[index]["payload"].as_object_mut().ok_or("流程步骤无效。")?.remove("draftIds");
            } else {
                config["rolling"]["pauseReason"] = Value::Null;
                config["rolling"]["conflictDetails"] = json!([]);
            }
        }
        Some("full-arc-check") => {
            let drafts = crate::draft_tasks::scoped_drafts(&tx, project, plan, None, &Value::Null)?;
            crate::draft_tasks::ensure_checked(&drafts, Some(run))?;
            let errors = conflict_details(&tx, project, plan, &Value::Null)?;
            let gaps = errors.iter().map(|issue| json!({
                "title":issue["description"],"kind":"continuity",
                "note":format!("第 {} 章《{}》：{}", issue["chapterNumber"],issue["chapterTitle"],issue["excerpt"])
            })).collect::<Vec<_>>();
            crate::draft_tasks::append_arc_goals(&tx, project, plan, &gaps)?;
            let guidance = crate::context::CreationGuidance::load(&tx, project, Some(plan))?;
            if guidance.progress["pendingGoals"].as_array().is_some_and(Vec::is_empty) {
                config["rolling"]["arcStatus"] = json!("concluding");
                config["rolling"]["fullArcRunId"] = json!(run);
            }
        }
        _ => return Err("核查步骤无效。".into()),
    }
    execute(&tx, "UPDATE NativeWorkflow SET status=?,step=?,runId=NULL,stepsJson=?,configJson=?,updatedAt=? WHERE id=?",
        &[json!(status),json!(next),json!(steps.to_string()),json!(config.to_string()),json!(now()),row["id"].clone()])?;
    tx.commit().map_err(|e| e.to_string())
}
