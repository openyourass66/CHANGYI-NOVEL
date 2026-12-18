use crate::{
    context,
    database::{execute, id, now, one, query, Result},
    model, proposals,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::HashMap;

fn strings(value: &Value, field: &str, limit: usize) -> Vec<String> {
    value[field]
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

pub struct PreparedDraftTask {
    draft_id: String,
    draft: Value,
    focus: String,
    history: context::DraftContext,
    refs: HashMap<String, Value>,
    output: Value,
    usage: Value,
}

pub fn run(
    db: &mut Connection,
    profile: &model::Profile,
    run_id: &str,
    project_id: &str,
    unit_id: &str,
    check: bool,
) -> Result<(usize, Value)> {
    let prepared = prepare_and_request(db, profile, run_id, project_id, unit_id, check)?;
    apply_result(db, run_id, project_id, prepared, check)
}

pub fn prepare_and_request(
    db: &Connection,
    profile: &model::Profile,
    run_id: &str,
    project_id: &str,
    unit_id: &str,
    check: bool,
) -> Result<PreparedDraftTask> {
    let prefix = if check { "check-" } else { "memo-" };
    let draft_id = unit_id.strip_prefix(prefix).ok_or("草稿任务编号无效。")?;
    let draft = one(
        db,
        "SELECT * FROM DraftChapter WHERE id=? AND projectId=?",
        &[json!(draft_id), json!(project_id)],
    )?;
    let plan_id = draft["planId"].as_str().ok_or("草稿方向无效。")?;
    let scope = context::CreationScope::from_plan(db, project_id, plan_id)?;
    let focus = format!(
        "{}\n{}\n{}\n{}",
        scope.requirement, draft["title"], draft["outlineItemJson"], draft["content"]
    );
    let task = if check {
        "continuity-check"
    } else {
        "draft-memory"
    };
    let budget = context::ContextBudget::for_task(task);
    let ctx = context::build_scoped_with_budget(
        db,
        project_id,
        context::ContextBudget::recent_chapter_count(task),
        &focus,
        &scope,
        budget,
    )?;
    let history = context::draft_history_with_budget(
        db,
        project_id,
        plan_id,
        draft["index"].as_i64().ok_or("草稿章序无效。")?,
        check,
        &focus,
        context::ContextBudget::draft_history_budget(task),
    )?;
    let mut refs = HashMap::new();
    let mut lines = Vec::new();
    for row in &ctx.memories {
        let reference = format!("M{}", lines.len() + 1);
        let compact_content = row["content"]
            .as_str()
            .unwrap_or("")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        lines.push(format!(
            "[{reference}] {}｜{}（{}）：{compact_content}",
            row["category"].as_str().unwrap_or(""),
            row["title"]
                .as_str()
                .or_else(|| row["key"].as_str())
                .unwrap_or("（无标题）"),
            row["status"].as_str().unwrap_or(""),
        ));
        refs.insert(reference, row["id"].clone());
    }
    let system = if check {
        if ctx.is_middle_start || !scope.requirement.is_empty() {
            "你是一名小说编辑，核对续写草稿与起点及之前的原著硬事实、创作要求及本分支已生成正文是否自洽。起点之后的原著仅作参考，草稿偏离起点后原著不视为冲突。只报告明确的事实冲突或内部矛盾，不提风格建议。每个问题必须给出逐字出现的草稿片段，相关记忆使用 M1、M2 等编号引用，同方向其他续写正文使用 D1、D2 等编号及逐字片段引用；注意章序和合理状态变化，节选未覆盖的内容不能判定为已核对。没有把握就不报告。"
        } else {
            "你是一名小说编辑，核对续写草稿与既有事实是否自洽。只报告明确的事实冲突或内部矛盾，不提风格建议。每个问题必须给出逐字出现的草稿片段，相关记忆使用 M1、M2 等编号引用。也核对同方向其他续写正文，使用 D1、D2 等编号及逐字片段引用；注意章序和合理状态变化，后章变化不能直接视为前章矛盾。节选未覆盖的内容不能判定为已核对。没有把握就不报告。"
        }
    } else {
        "你是一名小说编辑，从续写草稿提取相对已有记忆的新事实或变化。唯一依据是草稿与既有记忆，不得编造；已存在的同一条目沿用其标题作为 key；一条一事。参考此前续写正文，不重复已发生且未变化的事实。"
    };
    let format = if check {
        r#"{"issues":[{"category":"时间|因果|设定|人物认知|视角|顺序|其他","severity":"info|warning|error","description":string,"draftExcerpts":[string],"memoryRefs":[string],"draftRefs":[{"ref":"D1","excerpt":string}]}]}"#
    } else {
        r#"{"items":[{"category":"chapter-note|character|story-bible|timeline|thread|glossary","key":string,"title":string,"content":string,"state":"open|advanced|resolved|uncertain"}]}"#
    };
    let prompt=format!("{}\n\n【可引用的记忆编号】\n{}\n\n【同方向其他续写正文（带章序，可能节选）】\n{}\n\n【本章章纲】\n{}\n\n【续写草稿：第 {} 章《{}》】\n{}\n\n只返回 JSON：{}。{}",
        ctx.text,lines.join("\n"),history.text,draft["outlineItemJson"].as_str().unwrap_or("{}"),
        crate::chapter_titles::draft_number(db, &draft)?,crate::chapter_titles::display_title(&draft["title"]),draft["content"].as_str().unwrap_or(""),
        format,if check{"最多 12 个问题，未发现冲突时 issues 为空数组。"}else{"最多 20 条。非悬念条目将标为推断，作者确认后才写入记忆。没有变化时 items 为空数组。"});
    let (output, usage) = model::request_tracked(
        db,
        run_id,
        profile,
        system,
        &prompt,
        4096,
        task,
    )?;
    Ok(PreparedDraftTask {
        draft_id: draft_id.to_string(),
        draft,
        focus,
        history,
        refs,
        output,
        usage,
    })
}

pub fn apply_result(
    db: &mut Connection,
    run_id: &str,
    project_id: &str,
    prepared: PreparedDraftTask,
    check: bool,
) -> Result<(usize, Value)> {
    let PreparedDraftTask {
        draft_id,
        draft,
        focus,
        history,
        refs,
        output,
        usage,
    } = prepared;
    let draft_id = draft_id.as_str();
    let plan_id = draft["planId"].as_str().ok_or("草稿方向无效。")?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    if one(
        &tx,
        "SELECT status FROM AnalysisRun WHERE id=?",
        &[json!(run_id)],
    )?["status"]
        == "canceled"
    {
        return Err("任务已取消。".into());
    }
    let current = one(
        &tx,
        "SELECT version,content FROM DraftChapter WHERE id=? AND projectId=?",
        &[json!(draft_id), json!(project_id)],
    )?;
    if current["version"] != draft["version"] || current["content"] != draft["content"] {
        return Err("草稿已修改，请重新运行。".into());
    }
    // 模型请求期间其他正文也可能被作者编辑，旧快照不能写成有效检查。
    let latest = context::draft_history(
        &tx,
        project_id,
        draft["planId"].as_str().unwrap_or(""),
        draft["index"].as_i64().unwrap_or(0),
        check,
        &focus,
    )?;
    if latest.drafts != history.drafts {
        return Err("同方向正文已修改，请重新运行。".into());
    }
    let count = if check {
        let issues = output["issues"]
            .as_array()
            .filter(|rows| rows.len() <= 12)
            .ok_or("连续性检查结果格式无效。")?;
        let mut clean = Vec::new();
        for item in issues {
            let category = item["category"]
                .as_str()
                .filter(|s| {
                    ["时间", "因果", "设定", "人物认知", "视角", "顺序", "其他"].contains(s)
                })
                .ok_or("连续性问题分类无效。")?;
            let severity = item["severity"]
                .as_str()
                .filter(|s| ["info", "warning", "error"].contains(s))
                .ok_or("连续性问题等级无效。")?;
            let description = item["description"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 600)
                .ok_or("连续性问题描述无效。")?;
            let mut evidence = Vec::new();
            for excerpt in strings(item, "draftExcerpts", 4) {
                if let Some(reference) = draft_evidence(&draft, &excerpt) {
                    evidence.push(reference);
                }
            }
            // 每个问题必须有本章逐字证据，拒绝虚构片段。
            if evidence.is_empty() {
                continue;
            }
            for reference in item["draftRefs"].as_array().into_iter().flatten() {
                let number = reference["ref"].as_str().unwrap_or("").to_uppercase();
                if let Some(row) = number
                    .strip_prefix('D')
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|n| history.drafts.get(n))
                {
                    if let Some(reference) =
                        draft_evidence(row, reference["excerpt"].as_str().unwrap_or(""))
                    {
                        evidence.push(reference);
                    }
                }
            }
            for reference in strings(item, "memoryRefs", 6) {
                if let Some(entry_id) = refs.get(&reference.to_uppercase()) {
                    evidence.push(json!({"kind":"memory","entryId":entry_id}));
                }
            }
            clean.push((
                category.to_string(),
                severity.to_string(),
                description.to_string(),
                json!(evidence),
            ));
        }
        execute(
            &tx,
            "DELETE FROM ContinuityIssue WHERE draftId=?",
            &[json!(draft_id)],
        )?;
        for (category, severity, description, evidence) in &clean {
            execute(&tx,"INSERT INTO ContinuityIssue(id,projectId,draftId,category,severity,description,evidenceJson,status,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,'open',?,?)",
                &[json!(id()),json!(project_id),json!(draft_id),json!(category),json!(severity),json!(description),
                    json!(evidence.to_string()),json!(now()),json!(now())])?;
        }
        let checked = json!({"checkedAt":chrono::Utc::now().to_rfc3339(),"runId":run_id,
            "promptVersion":"continuity-check@3","issueCount":clean.len()});
        execute(
            &tx,
            "UPDATE DraftChapter SET continuityCheckJson=?,updatedAt=? WHERE id=?",
            &[json!(checked.to_string()), json!(now()), json!(draft_id)],
        )?;
        clean.len()
    } else {
        let items = output["items"]
            .as_array()
            .filter(|rows| rows.len() <= 20)
            .ok_or("草稿记忆结果格式无效。")?;
        let mut clean = Vec::new();
        for item in items {
            let category = item["category"]
                .as_str()
                .filter(|s| {
                    [
                        "chapter-note",
                        "character",
                        "story-bible",
                        "timeline",
                        "thread",
                        "glossary",
                    ]
                    .contains(s)
                })
                .ok_or("草稿记忆分类无效。")?;
            let content = item["content"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.encode_utf16().count() <= 2000)
                .ok_or("草稿记忆内容无效。")?;
            let key = if category == "chapter-note" {
                Some(format!("draft:{draft_id}"))
            } else {
                item["key"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            let title = if category == "chapter-note" {
                Some(format!(
                    "草稿笔记：第 {} 章 · {}",
                    crate::chapter_titles::draft_number(&tx, &draft)?,
                    crate::chapter_titles::display_title(&draft["title"])
                ))
            } else {
                item["title"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            if key.as_ref().is_some_and(|s| s.encode_utf16().count() > 120)
                || title
                    .as_ref()
                    .is_some_and(|s| s.encode_utf16().count() > 200)
            {
                return Err("草稿记忆标题或键过长。".into());
            }
            let state = if category == "thread" {
                match item["state"].as_str() {
                    Some("advanced") => "advanced",
                    Some("resolved") => "resolved",
                    Some("uncertain") => "uncertain",
                    _ => "open",
                }
            } else {
                "inferred"
            };
            clean.push((
                category.to_string(),
                key,
                title,
                content.to_string(),
                state.to_string(),
            ));
        }
        execute(
            &tx,
            "DELETE FROM MemoryProposal WHERE draftId=? AND state='pending'",
            &[json!(draft_id)],
        )?;
        for (category, key, title, content, state) in &clean {
            let existing = if let Some(key) = key {
                query(&tx,"SELECT id,isUserEdited FROM MemoryEntry WHERE projectId=? AND layer='creation' AND planId=? AND category=? AND key=? AND isCurrent=1 ORDER BY updatedAt DESC LIMIT 1",
                    &[json!(project_id),json!(plan_id),json!(category),json!(key)])?.into_iter().next()
            } else {
                None
            };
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
            let target = existing
                .as_ref()
                .map(|row| row["id"].clone())
                .unwrap_or(Value::Null);
            execute(&tx,"INSERT INTO MemoryProposal(id,projectId,runId,draftId,kind,category,key,title,content,status,citationsJson,layer,planId,sourceChaptersJson,targetEntryId,reason,state,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,?,'[]','creation',?,'[]',?,?,'pending',?,?)",
                &[json!(id()),json!(project_id),json!(run_id),json!(draft_id),json!(kind),json!(category),
                    json!(key),json!(title),json!(content),json!(state),json!(plan_id),target,
                    json!(if kind=="conflict"{Some("目标条目已人工修改，需人工裁决。")}else{None}),json!(now()),json!(now())])?;
        }
        proposals::reconcile_draft(&tx, Some(draft_id))?;
        clean.len()
    };
    tx.commit().map_err(|e| e.to_string())?;
    Ok((count, usage))
}

fn draft_evidence(row: &Value, excerpt: &str) -> Option<Value> {
    if excerpt.is_empty() {
        return None;
    }
    let content = row["content"].as_str()?;
    let offset = content.find(excerpt)?;
    let start = content[..offset].encode_utf16().count();
    Some(
        json!({"kind":"draft","draftId":row["id"],"excerpt":excerpt,"startOffset":start,"endOffset":start+excerpt.encode_utf16().count()}),
    )
}

fn issue_ids_from(payload: &Value) -> Vec<String> {
    payload["issueIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn target_issues_for_draft(
    db: &Connection,
    project_id: &str,
    draft_id: &str,
    issue_ids: &[String],
) -> Result<Vec<Value>> {
    let rows = query(
        db,
        "SELECT * FROM ContinuityIssue WHERE projectId=? AND draftId=? AND status IN ('open','accepted') ORDER BY CASE severity WHEN 'error' THEN 0 WHEN 'warning' THEN 1 ELSE 2 END, createdAt ASC",
        &[json!(project_id), json!(draft_id)],
    )?;
    if !issue_ids.is_empty() {
        return Ok(rows
            .into_iter()
            .filter(|row| {
                row["id"]
                    .as_str()
                    .is_some_and(|id| issue_ids.iter().any(|wanted| wanted == id))
            })
            .collect());
    }
    Ok(rows
        .into_iter()
        .filter(|row| matches!(row["severity"].as_str(), Some("error" | "warning")))
        .collect())
}

pub fn drafts_needing_fix(
    db: &Connection,
    project_id: &str,
    plan_id: &str,
    draft_id: Option<&str>,
    payload: &Value,
) -> Result<Vec<Value>> {
    let drafts = if let Some(draft_id) = draft_id {
        vec![one(
            db,
            "SELECT * FROM DraftChapter WHERE id=? AND projectId=?",
            &[json!(draft_id), json!(project_id)],
        )?]
    } else {
        query(
            db,
            "SELECT * FROM DraftChapter WHERE projectId=? AND planId=? ORDER BY \"index\"",
            &[json!(project_id), json!(plan_id)],
        )?
    };
    let issue_ids = issue_ids_from(payload);
    let mut needing = Vec::new();
    for draft in drafts {
        let Some(id) = draft["id"].as_str() else {
            continue;
        };
        if !target_issues_for_draft(db, project_id, id, &issue_ids)?.is_empty() {
            needing.push(draft);
        }
    }
    Ok(needing)
}

pub fn fix(
    db: &mut Connection,
    profile: &model::Profile,
    run_id: &str,
    project_id: &str,
    unit_id: &str,
    payload: &Value,
) -> Result<(usize, Value)> {
    let draft_id = unit_id.strip_prefix("fix-").ok_or("草稿修订编号无效。")?;
    let draft = one(
        db,
        "SELECT * FROM DraftChapter WHERE id=? AND projectId=?",
        &[json!(draft_id), json!(project_id)],
    )?;
    let issue_ids = issue_ids_from(payload);
    let issues = target_issues_for_draft(db, project_id, draft_id, &issue_ids)?;
    if issues.is_empty() {
        return Ok((0, json!({})));
    }
    let plan_id = draft["planId"].as_str().ok_or("草稿方向无效。")?;
    let scope = context::CreationScope::from_plan(db, project_id, plan_id)?;

    let mut issue_lines = Vec::new();
    for (idx, issue) in issues.iter().enumerate() {
        let sev = match issue["severity"].as_str() {
            Some("error") => "严重",
            Some("warning") => "警告",
            _ => "提示",
        };
        let mut block = format!(
            "{}. [{}｜{}] {}",
            idx + 1,
            sev,
            issue["category"].as_str().unwrap_or("其他"),
            issue["description"].as_str().unwrap_or("")
        );
        let evidence: Vec<Value> =
            serde_json::from_str(issue["evidenceJson"].as_str().unwrap_or("[]"))
                .unwrap_or_default();
        for ev in evidence {
            if let Some(excerpt) = ev["excerpt"].as_str().filter(|s| !s.trim().is_empty()) {
                block.push_str(&format!("\n   - 证据片段：{}", excerpt.trim()));
            }
            if let Some(entry_id) = ev["entryId"].as_str() {
                if let Ok(mem) = one(
                    db,
                    "SELECT title,content FROM MemoryEntry WHERE id=? AND projectId=?",
                    &[json!(entry_id), json!(project_id)],
                ) {
                    block.push_str(&format!(
                        "\n   - 记忆依据（{}）：{}",
                        mem["title"].as_str().unwrap_or("记忆"),
                        mem["content"].as_str().unwrap_or("")
                    ));
                }
            }
        }
        issue_lines.push(block);
    }

    let issue_focus = issue_lines.join("\n");
    let focus = format!(
        "{}\n{}\n{}\n{}\n{}",
        issue_focus, scope.requirement, draft["title"], draft["outlineItemJson"], draft["content"]
    );
    let ctx = context::build_scoped_with_budget(
        db,
        project_id,
        context::ContextBudget::recent_chapter_count("continuity-fix"),
        &focus,
        &scope,
        context::ContextBudget::continuity_fix(),
    )?;
    let history = context::draft_history_with_budget(
        db,
        project_id,
        plan_id,
        draft["index"].as_i64().ok_or("草稿章序无效。")?,
        true,
        &focus,
        context::ContextBudget::draft_history_budget("continuity-fix"),
    )?;

    let extra_instruction = payload["instruction"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("\n\n【作者补充修订意见】\n{s}"))
        .unwrap_or_default();

    let system = if ctx.is_middle_start || !scope.requirement.is_empty() {
        "你是一名小说编辑，负责根据连续性检查指出的具体矛盾，定向修订当前续写草稿。必须严格遵守起点及之前的原著硬事实、创作要求、故事记忆以及同方向其他已生成章节的正文。保留本章原有的核心剧情推进、章纲节拍、叙事文风与完整篇幅（不少于 1800 字，不要删减成梗概），只修正存在矛盾的细节、时间线、因果或人物认知。只返回 JSON：{\"title\": string, \"content\": string}。"
    } else {
        "你是一名小说编辑，负责根据连续性检查指出的具体矛盾，定向修订当前续写草稿。必须严格遵守既有故事记忆与同方向其他已生成章节的正文。保留本章原有的核心剧情推进、章纲节拍、叙事文风与完整篇幅（不少于 1800 字，不要删减成梗概），只修正存在矛盾的细节、时间线、因果或人物认知。只返回 JSON：{\"title\": string, \"content\": string}。"
    };

    let number = crate::chapter_titles::draft_number(db, &draft)?;
    let current_title = crate::chapter_titles::display_title(&draft["title"]);
    let prompt = format!(
        "{}\n\n【同方向其他续写正文（带章序，可能节选）】\n{}\n\n【本章章纲】\n{}\n\n【待修正的连续性问题】\n{}{}\n\n【当前草稿：第 {} 章《{}》】\n{}\n\n请修订上述所有矛盾并输出完整的新版正文，只返回 JSON：{{\"title\": string, \"content\": string}}。",
        ctx.text,
        history.text,
        draft["outlineItemJson"].as_str().unwrap_or("{}"),
        issue_lines.join("\n"),
        extra_instruction,
        number,
        current_title,
        draft["content"].as_str().unwrap_or("")
    );

    let (output, fix_usage) = model::request_tracked(
        db,
        run_id,
        profile,
        system,
        &prompt,
        8192,
        "continuity-fix",
    )?;

    let new_content = output["content"]
        .as_str()
        .map(str::trim)
        .filter(|s| s.chars().count() >= 100)
        .ok_or("修订后的正文为空或过短，已保留原草稿。")?;
    let new_title = output["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| draft["title"].as_str().map(str::to_string));

    let tx = db.transaction().map_err(|e| e.to_string())?;
    if one(
        &tx,
        "SELECT status FROM AnalysisRun WHERE id=?",
        &[json!(run_id)],
    )?["status"]
        == "canceled"
    {
        return Err("任务已取消。".into());
    }
    let current = one(
        &tx,
        "SELECT version,content FROM DraftChapter WHERE id=? AND projectId=?",
        &[json!(draft_id), json!(project_id)],
    )?;
    if current["version"] != draft["version"] || current["content"] != draft["content"] {
        return Err("草稿已修改，请重新运行。".into());
    }
    execute(
        &tx,
        "UPDATE DraftChapter SET title=?,content=?,version=version+1,updatedAt=? WHERE id=?",
        &[json!(new_title), json!(new_content), json!(now()), json!(draft_id)],
    )?;
    tx.commit().map_err(|e| e.to_string())?;

    // 默认在修订保存后立即复检该章；批量修订时可通过 autoRecheck=false 关闭自动复检，修完后再统一并发复检。
    if payload["autoRecheck"].as_bool().unwrap_or(true) {
        let _ = run(db, profile, run_id, project_id, &format!("check-{draft_id}"), true)?;
    }
    Ok((1, fix_usage))
}
