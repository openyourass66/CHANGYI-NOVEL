use crate::{
    context,
    database::{execute, id, now, one, query, Result},
    model, proposals,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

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

pub(crate) fn scoped_drafts(
    db: &Connection,
    project_id: &str,
    plan_id: &str,
    draft_id: Option<&str>,
    payload: &Value,
) -> Result<Vec<Value>> {
    if let Some(draft_id) = draft_id {
        return Ok(vec![one(
            db,
            "SELECT * FROM DraftChapter WHERE id=? AND projectId=?",
            &[json!(draft_id), json!(project_id)],
        )?]);
    }
    let min = payload["minIndex"].as_i64();
    let max = payload["maxIndex"].as_i64();
    query(db,
        "SELECT * FROM DraftChapter WHERE projectId=? AND planId=? AND (? IS NULL OR \"index\">=?) AND (? IS NULL OR \"index\"<=?) ORDER BY \"index\"",
        &[json!(project_id), json!(plan_id), json!(min), json!(min), json!(max), json!(max)])
}

fn plan_version(db: &Connection, project: &str, plan: &str) -> Result<Value> {
    Ok(one(db, "SELECT version FROM ContinuationPlan WHERE projectId=? AND id=?",
        &[json!(project), json!(plan)])?["version"].clone())
}

fn task_drafts(
    db: &Connection,
    project_id: &str,
    plan_id: &str,
    draft_id: Option<&str>,
    payload: &Value,
    check: bool,
) -> Result<Vec<Value>> {
    if check && payload["fullArc"] == true {
        if let Some(draft_id) = draft_id {
            let draft = one(
                db,
                "SELECT planId FROM DraftChapter WHERE id=? AND projectId=?",
                &[json!(draft_id), json!(project_id)],
            )?;
            let plan_id = draft["planId"].as_str().ok_or("草稿方向无效。")?;
            return scoped_drafts(db, project_id, plan_id, None, &Value::Null);
        }
        return scoped_drafts(db, project_id, plan_id, None, &Value::Null);
    }
    let mut drafts = scoped_drafts(db, project_id, plan_id, draft_id, payload)?;
    if let Some(ids) = payload["draftIds"].as_array() {
        drafts.retain(|draft| ids.contains(&draft["id"]));
    }
    Ok(drafts)
}

fn batch_count(drafts: usize, check: bool, payload: &Value) -> usize {
    if check && payload["arcReview"] == true {
        drafts.div_ceil(4)
    } else if check && drafts > 6 {
        2
    } else {
        1
    }
}

fn batch_excerpt_limit(target: bool, count: usize, targets: usize) -> usize {
    if target {
        (16000 / targets).min(3200)
    } else {
        (5500 / (count - targets)).min(1600)
    }
}

pub fn planned_units(
    db: &Connection,
    project_id: &str,
    plan_id: &str,
    draft_id: Option<&str>,
    payload: &Value,
    check: bool,
) -> Result<Vec<Value>> {
    let drafts = task_drafts(db, project_id, plan_id, draft_id, payload, check)?;
    if drafts.is_empty() {
        return Ok(Vec::new());
    }
    let prefix = if check { "check" } else { "memo" };
    let batch = (check && payload["fullArc"] == true)
        || payload["batchMode"]
            .as_bool()
            .unwrap_or(check && drafts.len() > 1);
    if batch {
        let plan = drafts[0]["planId"].as_str().ok_or("草稿方向无效。")?;
        let count = batch_count(drafts.len(), check, payload);
        let label = if check && payload["fullArc"] == true {
            "全篇通查"
        } else if check {
            "批量连续性检查"
        } else {
            "提取本轮卷摘要与记忆"
        };
        return Ok((0..count).map(|part| {
            let start = part * drafts.len() / count;
            let end = (part + 1) * drafts.len() / count;
            let draft_chars = drafts.iter().enumerate().map(|(i, row)| {
                let limit = batch_excerpt_limit((start..end).contains(&i), drafts.len(), end - start);
                row["content"].as_str().unwrap_or("").encode_utf16().count().min(limit)
            }).sum::<usize>();
            json!({
                "id":format!("{prefix}-batch-{}", part + 1),
                "planId":plan,
                "rawTitle": if count == 1 { label.to_string() } else { format!("{label}（{}/{count}）", part + 1) },
                "content":"",
                "batchChapterCount":end-start,
                "batchDraftChars":draft_chars,
            })
        }).collect());
    }
    let mut units = drafts.into_iter().map(|row| {
        let number = crate::chapter_titles::draft_number(db, &row)?;
        let title = crate::chapter_titles::display_title(&row["title"]);
        let id = row["id"].as_str().ok_or("草稿编号无效。")?;
        Ok(json!({"id":format!("{prefix}-{id}"),"rawTitle":format!("第 {number} 章 · {title}"),
            "content":row["content"],"planId":row["planId"],"index":row["index"],"outlineItemJson":row["outlineItemJson"]}))
    }).collect::<Result<Vec<_>>>()?;
    if !check && payload["rolling"] == true {
        units.push(json!({"id":"memo-batch-1","rawTitle":"提取本轮卷摘要与篇章进度",
            "planId":units[0]["planId"],"content":"","batchChapterCount":units.len()}));
    }
    Ok(units)
}

pub fn run_batch(
    db: &mut Connection,
    profile: &model::Profile,
    run_id: &str,
    project_id: &str,
    unit_id: &str,
    payload: &Value,
    check: bool,
) -> Result<(usize, Value)> {
    let prefix = if check { "check-batch-" } else { "memo-batch-" };
    let part = unit_id
        .strip_prefix(prefix)
        .and_then(|n| n.parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1))
        .ok_or("批量草稿任务编号无效。")?;
    let draft_id = payload["draftId"].as_str();
    let fallback_plan = if payload["planId"].is_null() && draft_id.is_none() {
        one(db, "SELECT id FROM ContinuationPlan WHERE projectId=? AND status='active' ORDER BY updatedAt DESC LIMIT 1", &[json!(project_id)])?["id"].clone()
    } else {
        Value::Null
    };
    let plan = payload["planId"]
        .as_str()
        .or(fallback_plan.as_str())
        .unwrap_or("");
    let drafts = task_drafts(db, project_id, plan, draft_id, payload, check)?;
    let scoped_check = check && payload["draftIds"].is_array();
    let comparison = if check && payload["rolling"] == true && payload["fullArc"] != true {
        scoped_drafts(db, project_id, plan, None, &Value::Null)?
    } else {
        Vec::new()
    };
    let plan_id = drafts
        .first()
        .and_then(|row| row["planId"].as_str())
        .ok_or("这个方向还没有草稿。")?;
    let count = batch_count(drafts.len(), check, payload);
    if part >= count {
        return Err("批量草稿任务编号无效。".into());
    }
    let start = part * drafts.len() / count;
    let end = (part + 1) * drafts.len() / count;
    let anchor = drafts.last().ok_or("这个方向还没有草稿。")?;
    if !check && payload["rolling"] == true && payload["batchMode"] == false {
        let guidance = context::CreationGuidance::load(db, project_id, Some(plan_id))?;
        if guidance.progress["lastRound"] == round_number(anchor, payload)? {
            return Ok((0, json!({})));
        }
    }
    if check {
        let saved = drafts[start..end]
            .iter()
            .map(|draft| {
                let result: Value =
                    serde_json::from_str(draft["continuityCheckJson"].as_str()?).ok()?;
                (result["runId"] == run_id && result["draftVersion"] == draft["version"])
                    .then(|| result["issueCount"].as_u64().unwrap_or(0) as usize)
            })
            .sum::<Option<usize>>();
        if let Some(count) = saved {
            return Ok((count, json!({})));
        }
    } else if let Some(count) =
        saved_round_memory(db, run_id, project_id, plan_id, anchor, payload)?
    {
        return Ok((count, json!({})));
    }
    let version = plan_version(db, project_id, plan_id)?;
    let scope = context::CreationScope::from_plan(db, project_id, plan_id)?;
    let arc_review = payload["arcReview"] == true;
    let rolling = payload["rolling"] == true;
    if rolling && !check {
        ensure_checked(&drafts, None)?;
    }
    let focus = drafts[start..end]
        .iter()
        .map(|row| {
            let outline = context::excerpt(row["outlineItemJson"].as_str().unwrap_or(""), "", 300);
            let content = context::excerpt(row["content"].as_str().unwrap_or(""), &outline, 400);
            format!(
                "{}\n{outline}\n{content}",
                row["title"].as_str().unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let task = if arc_review {
        "full-arc-check"
    } else if check {
        "continuity-check"
    } else {
        "draft-memory"
    };
    let mut budget = context::ContextBudget::for_task(task);
    budget.recent_chapters = 0;
    budget.earlier_excerpts_total = 0;
    budget.after_seq_total = 0;
    budget.after_free_total = 0;
    // Use the original starting chapter to retrieve related memories. Its text stays local.
    let ctx = context::build_scoped_with_budget(db, project_id, 1, &focus, &scope, budget)?;
    let (memory_lines, refs) = memory_references(&ctx.memories);
    let first = crate::chapter_titles::plan_first(db, plan_id)?;
    let mut blocks = Vec::new();
    for (i, draft) in drafts.iter().enumerate() {
        let target = (start..end).contains(&i);
        let limit = batch_excerpt_limit(target, drafts.len(), end - start);
        let number = first + draft["index"].as_i64().ok_or("草稿章序无效。")? - 1;
        let title = crate::chapter_titles::display_title(&draft["title"]);
        let content = draft["content"].as_str().unwrap_or("");
        let text = if target && (rolling || arc_review) {
            content.to_owned()
        } else {
            context::excerpt(content, &focus, limit)
        };
        let role = if target {
            "当前批次"
        } else {
            "对照章节"
        };
        blocks.push(format!(
            "[D{}]  第 {number} 章《{title}》（{role}）\n{text}",
            i + 1
        ));
    }
    let mut references = drafts.clone();
    if let (Some(first_target), Some(last_target)) =
        (drafts[start]["index"].as_i64(), drafts[end - 1]["index"].as_i64())
    {
        let others = |draft: &&Value| !drafts.iter().any(|target| target["id"] == draft["id"]);
        let before = comparison.iter().filter(others)
            .filter(|draft| draft["index"].as_i64().is_some_and(|index| index < first_target))
            .rev().take(2);
        let after = comparison.iter().filter(others)
            .filter(|draft| draft["index"].as_i64().is_some_and(|index| index > last_target))
            .take(2);
        for draft in before.chain(after) {
            references.push(draft.clone());
            blocks.push(format!("[D{}] 第 {} 章《{}》（对照章节）\n{}", references.len(),
                crate::chapter_titles::draft_number(db, draft)?,
                crate::chapter_titles::display_title(&draft["title"]),
                context::excerpt(draft["content"].as_str().unwrap_or(""), &focus, 1800)));
        }
    }
    let (system, instructions, format) = if check {
        let instructions = if payload["fullArc"] == true {
            "通查全篇主线因果、时间线、伏笔回收、人物关系和认知进度，核对必写情节、收束目标和本篇应回收伏笔。正文中已发生的违反硬要求按 error 报告。"
        } else {
            "仅核对时间线、因果、人物认知、设定规则和创作红线等明确硬伤。任何已发生的正文违反硬要求，均按 error 报告。参考条目和补充说明用于理解背景。尚可在后续章节完成的阶段目标交给篇章进度。"
        };
        (
            "你是一名小说编辑，只报告可用逐字证据证明的连续性问题。起点之后的原著仅供参考。请区分合理状态变化与事实矛盾，节选不完整时不要猜测。",
            format!("{instructions}只为标为当前批次的章节报告问题。draftRef 填写该章的 D 编号，draftExcerpts 必须逐字出现在该章；可用 memoryRefs 和 draftRefs 引用其他证据。最多 24 条，无问题时返回空数组。"),
            r#"{"issues":[{"draftRef":"D1","category":"时间|因果|设定|人物认知|视角|顺序|其他","severity":"info|warning|error","description":string,"draftExcerpts":[string],"memoryRefs":[string],"draftRefs":[{"ref":"D2","excerpt":string}]}]}"#,
        )
    } else {
        (
            "你是一名小说编辑，依据本轮正文与已有记忆沉淀增量事实。把人物状态与认知、规则、重要因果时间节点与线索变动写成可长期维护的记忆条目。",
            "summary 用约 250 字串起本轮关键转折、结局状态、线索与下轮衔接，独立成一条卷摘要。items 最多 20 条，只记录本轮新发生或已经变化的事实。沿用既有条目的 key；人物认知明确区分已知、未知和误信。没有需要维护的增量时 items 可为空数组。".to_string(),
            r#"{"summary":string,"items":[{"category":"character|story-bible|timeline|thread|glossary","key":string,"title":string,"content":string,"state":"open|advanced|resolved|uncertain"}]}"#,
        )
    };
    let (instructions, format) = if arc_review {
        (format!("{instructions}以全篇正文及成稿进度为依据，在 missingGoals 列出全篇遗漏目标，填写 title、kind 和 note。结合全部卷摘要判断跨章节目标，证据不足的目标仍需核验。没有缺口时返回空数组。"),
            format!("{},\"missingGoals\":[{{\"title\":string,\"kind\":string,\"note\":string}}]}}", format.trim_end_matches('}')))
    } else if rolling && !check {
        (format!("{instructions}根据实际正文更新全部待完成目标（含前轮待完成项）。只在正文实际达成主线及收束目标后填写 concluded=true。未达成的必写情节、收束目标和待回收伏笔写入 pendingGoals。roughTrajectory 概括当前走向，completedNodes 记录本轮已发生的实质节点，chapterNumbers 仅填写本轮正文标注的实际章号。"),
            format!("{},\"pendingGoals\":[{{\"title\":string,\"kind\":string,\"note\":string}}],\"concluded\":boolean,\"roughTrajectory\":string,\"completedNodes\":[{{\"title\":string,\"chapterNumbers\":[number],\"summary\":string}}]}}", format.trim_end_matches('}')))
    } else {
        (instructions, format.to_owned())
    };
    let prompt = format!(
        "{}\n\n【已有记忆】\n{}\n\n【续写正文】\n{}\n\n{instructions}\n只返回 JSON：{format}",
        ctx.text,
        memory_lines.join("\n"),
        blocks.join("\n\n")
    );
    let (output, usage) = model::request_tracked(db, run_id, profile, system, &prompt, 6144, task)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    ensure_active(&tx, run_id)?;
    let latest = task_drafts(&tx, project_id, plan_id, draft_id, payload, check)?;
    if plan_version(&tx, project_id, plan_id)? != version {
        return Err("方向配置已修改，请重新运行。".into());
    }
    if !same_draft_snapshots(&latest, &drafts) || (!comparison.is_empty() &&
        !same_draft_snapshots(&scoped_drafts(&tx, project_id, plan, None, &Value::Null)?, &comparison))
    {
        return Err("同方向正文已修改，请重新运行。".into());
    }
    let produced = if check {
        let issues = output["issues"]
            .as_array()
            .ok_or("连续性检查结果格式无效。")?;
        let mut by_draft = HashMap::<usize, Vec<Value>>::new();
        for issue in issues {
            let Some(offset) = resolve_batch_issue_offset(
                issue, &drafts, &references, start, end, first,
            ) else {
                continue;
            };
            by_draft.entry(offset).or_default().push(issue.clone());
        }
        let mut produced = 0;
        for (offset, draft) in drafts.iter().enumerate().take(end).skip(start) {
            let issues = by_draft.get(&offset).map(Vec::as_slice).unwrap_or_default();
            produced += persist_issues(
                &tx,
                run_id,
                project_id,
                draft,
                issues,
                &references,
                &refs,
                if rolling || arc_review || scoped_check { "continuity-check@strict" } else { "continuity-check@batch-1" },
            )?;
        }
        if arc_review && payload["rolling"] == true {
            append_arc_goals(&tx, project_id, plan_id, output["missingGoals"].as_array().ok_or("全篇通查缺少目标检查结果。")?)?;
        }
        produced
    } else {
        let produced = if rolling && payload["batchMode"] == false {
            if output["summary"].as_str().is_none_or(|value| value.trim().is_empty()) {
                return Err("本轮卷摘要缺失。".into());
            }
            0
        } else {
            persist_round_memory(&tx, run_id, project_id, plan_id, anchor, payload, &output)?
        };
        if rolling {
            ensure_checked(&latest, None)?;
            update_arc_progress(&tx, project_id, plan_id, &latest, payload, &output)?;
        }
        produced
    };
    tx.commit().map_err(|e| e.to_string())?;
    Ok((produced, usage))
}

pub struct PreparedDraftTask {
    draft_id: String,
    version: Value,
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
    let version = plan_version(db, project_id, plan_id)?;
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
    let (lines, refs) = memory_references(&ctx.memories);
    let system = if check {
        if ctx.is_middle_start || !scope.requirement.is_empty() {
            "你是一名小说编辑，核对续写草稿与起点及之前的原著硬事实、创作要求及本分支已生成正文是否自洽。起点之后的原著仅作参考，草稿偏离起点后原著不视为冲突。只报告明确的事实冲突或内部矛盾，不提风格建议。每个问题必须给出逐字出现的草稿片段，相关记忆使用 M1、M2 等编号引用，同方向其他续写正文使用 D1、D2 等编号及逐字片段引用；注意章序和合理状态变化，节选未覆盖的内容不能判定为已核对。没有把握就不报告。"
        } else {
            "你是一名小说编辑，核对续写草稿与既有事实是否自洽。只报告明确的事实冲突或内部矛盾，不提风格建议。每个问题必须给出逐字出现的草稿片段，相关记忆使用 M1、M2 等编号引用。也核对同方向其他续写正文，使用 D1、D2 等编号及逐字片段引用；注意章序和合理状态变化，后章变化不能直接视为前章矛盾。节选未覆盖的内容不能判定为已核对。没有把握就不报告。"
        }
    } else {
        "你是一名小说编辑，从续写草稿提取相对已有记忆的新事实或变化。唯一依据是草稿与既有记忆，不得编造；已存在的同一条目沿用其 key；一条一事。参考此前续写正文，不重复已发生且未变化的事实。"
    };
    let format = if check {
        r#"{"issues":[{"category":"时间|因果|设定|人物认知|视角|顺序|其他","severity":"info|warning|error","description":string,"draftExcerpts":[string],"memoryRefs":[string],"draftRefs":[{"ref":"D1","excerpt":string}]}]}"#
    } else {
        r#"{"items":[{"category":"chapter-note|character|story-bible|timeline|thread|glossary","key":string,"title":string,"content":string,"state":"open|advanced|resolved|uncertain"}]}"#
    };
    let prompt=format!("{}\n\n【可引用的记忆编号】\n{}\n\n【同方向其他续写正文（带章序，可能节选）】\n{}\n\n【本章章纲】\n{}\n\n【续写草稿：第 {} 章《{}》】\n{}\n\n只返回 JSON：{}。{}",
        ctx.text,lines.join("\n"),history.text,draft["outlineItemJson"].as_str().unwrap_or("{}"),
        crate::chapter_titles::draft_number(db, &draft)?,crate::chapter_titles::display_title(&draft["title"]),draft["content"].as_str().unwrap_or(""),
        format,if check{"硬要求必须核对，正文中已发生的违反硬要求按 error 报告。参考条目与补充说明用于理解背景，尚可在后续完成的目标留待篇章进度核对。最多 12 个问题，未发现冲突时 issues 为空数组。"}else{"最多 20 条。非悬念条目将标为推断，作者确认后才写入记忆。没有变化时 items 为空数组。"});
    let (output, usage) = model::request_tracked(db, run_id, profile, system, &prompt, 4096, task)?;
    Ok(PreparedDraftTask {
        draft_id: draft_id.to_string(),
        version,
        draft,
        focus,
        history,
        refs,
        output,
        usage,
    })
}

fn memory_references(memories: &[Value]) -> (Vec<String>, HashMap<String, Value>) {
    let mut refs = HashMap::new();
    let mut lines = Vec::new();
    for row in memories {
        let reference = format!("M{}", lines.len() + 1);
        let compact_content = row["content"]
            .as_str()
            .unwrap_or("")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        lines.push(format!(
            "[{reference}] {}｜{}（key={}，{}）：{compact_content}",
            row["category"].as_str().unwrap_or(""),
            row["title"]
                .as_str()
                .or_else(|| row["key"].as_str())
                .unwrap_or("（无标题）"),
            row["key"].as_str().unwrap_or(""),
            row["status"].as_str().unwrap_or(""),
        ));
        refs.insert(reference, row["id"].clone());
    }
    (lines, refs)
}

fn ensure_active(db: &Connection, run_id: &str) -> Result<()> {
    if one(
        db,
        "SELECT status FROM AnalysisRun WHERE id=?",
        &[json!(run_id)],
    )?["status"]
        == "canceled"
    {
        return Err("任务已取消。".into());
    }
    Ok(())
}

fn same_draft_snapshots(current: &[Value], original: &[Value]) -> bool {
    current.len() == original.len()
        && current.iter().zip(original).all(|(left, right)| {
            [
                "id",
                "planId",
                "index",
                "title",
                "version",
                "content",
                "outlineItemJson",
            ]
            .iter()
            .all(|field| left[*field] == right[*field])
        })
}

fn draft_reference(reference: &str) -> Option<usize> {
    reference
        .trim()
        .trim_matches(|character| character == '[' || character == ']')
        .trim()
        .to_ascii_uppercase()
        .strip_prefix('D')?
        .parse::<usize>()
        .ok()?
        .checked_sub(1)
}

fn resolve_batch_issue_offset(
    issue: &Value,
    drafts: &[Value],
    references: &[Value],
    start: usize,
    end: usize,
    first_chapter_number: i64,
) -> Option<usize> {
    let draft_ref = issue["draftRef"].as_str().unwrap_or("").trim();
    if let Some(offset) = draft_reference(draft_ref).filter(|offset| (start..end).contains(offset)) {
        return Some(offset);
    }

    let numbers = draft_ref
        .split(|character: char| !character.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<i64>().ok())
        .collect::<Vec<_>>();
    let matches = (start..end)
        .filter(|offset| {
            let Some(draft) = drafts.get(*offset) else { return false };
            let Some(index) = draft["index"].as_i64() else { return false };
            numbers.contains(&(first_chapter_number + index - 1)) || numbers.contains(&index)
        })
        .collect::<Vec<_>>();
    if matches.len() == 1 {
        return matches.first().copied();
    }

    let title = draft_ref;
    let matches = (start..end)
        .filter(|offset| drafts.get(*offset).and_then(|draft| draft["title"].as_str())
            .map(|candidate| crate::chapter_titles::display_title(&json!(candidate)))
            .is_some_and(|candidate| !candidate.is_empty() && title.contains(&candidate)))
        .collect::<Vec<_>>();
    if matches.len() == 1 {
        return matches.first().copied();
    }

    let mut excerpt_matches = Vec::new();
    for excerpt in issue["draftExcerpts"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let excerpt = excerpt.trim();
        if excerpt.is_empty() { continue; }
        let matched = (start..end).filter(|offset| drafts.get(*offset)
            .and_then(|draft| draft["content"].as_str())
            .is_some_and(|content| content.contains(excerpt))).collect::<Vec<_>>();
        if excerpt.chars().count() >= 6 || matched.len() == 1 {
            excerpt_matches.extend(matched);
        }
    }
    excerpt_matches.sort_unstable();
    excerpt_matches.dedup();
    if excerpt_matches.len() == 1 {
        return excerpt_matches.first().copied();
    }

    let mut reverse_matches = issue["draftRefs"].as_array().into_iter().flatten()
        .filter_map(|reference| reference["ref"].as_str())
        .filter_map(draft_reference)
        .filter(|offset| (start..end).contains(offset) && references.iter().any(|draft| {
            draft["index"].as_i64().is_some()
                && drafts.get(*offset).and_then(|target| target["index"].as_i64()).is_some()
        }))
        .collect::<Vec<_>>();
    reverse_matches.sort_unstable();
    reverse_matches.dedup();
    if reverse_matches.len() == 1 {
        return reverse_matches.first().copied();
    }

    (end - start == 1 && draft_ref.is_empty()).then_some(start)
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
        version,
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
    ensure_active(&tx, run_id)?;
    if plan_version(&tx, project_id, plan_id)? != version {
        return Err("方向配置已修改，请重新运行。".into());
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
    let stored = one(&tx, "SELECT json_extract(inputRangeJson,'$.payload.rolling') AS rolling FROM AnalysisRun WHERE id=?", &[json!(run_id)])?;
    let count = if check {
        let issues = output["issues"]
            .as_array()
            .filter(|rows| rows.len() <= 12)
            .ok_or("连续性检查结果格式无效。")?;
        persist_issues(
            &tx,
            run_id,
            project_id,
            &draft,
            issues,
            &history.drafts,
            &refs,
            if stored["rolling"] == 1 { "continuity-check@strict" } else { "continuity-check@3" },
        )?
    } else {
        persist_memory_proposals(&tx, run_id, project_id, plan_id, &draft, &output, false)?
    };
    tx.commit().map_err(|e| e.to_string())?;
    Ok((count, usage))
}

fn persist_issues(
    db: &Connection,
    run_id: &str,
    project_id: &str,
    draft: &Value,
    issues: &[Value],
    referenced_drafts: &[Value],
    refs: &HashMap<String, Value>,
    prompt_version: &str,
) -> Result<usize> {
    let draft_id = draft["id"].as_str().ok_or("草稿编号无效。")?;
    let mut clean = Vec::new();
    for item in issues {
        let category = item["category"]
            .as_str()
            .filter(|s| ["时间", "因果", "设定", "人物认知", "视角", "顺序", "其他"].contains(s))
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
            if let Some(reference) = draft_evidence(draft, &excerpt) {
                evidence.push(reference);
            }
        }
        // 每个问题必须有本章逐字证据，拒绝虚构片段。
        if evidence.is_empty() {
            if severity == "error" && prompt_version == "continuity-check@strict" {
                return Err("严重冲突缺少当前正文的逐字证据，请重新检查。".into());
            }
            continue;
        }
        for reference in item["draftRefs"].as_array().into_iter().flatten() {
            if let Some(row) = draft_reference(reference["ref"].as_str().unwrap_or(""))
                .and_then(|n| referenced_drafts.get(n))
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
        db,
        "DELETE FROM ContinuityIssue WHERE draftId=?",
        &[json!(draft_id)],
    )?;
    for (category, severity, description, evidence) in &clean {
        execute(db,"INSERT INTO ContinuityIssue(id,projectId,draftId,category,severity,description,evidenceJson,status,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,'open',?,?)",
            &[json!(id()),json!(project_id),json!(draft_id),json!(category),json!(severity),json!(description),
                json!(evidence.to_string()),json!(now()),json!(now())])?;
    }
    let checked = json!({"checkedAt":chrono::Utc::now().to_rfc3339(),"runId":run_id,
        "promptVersion":prompt_version,"draftVersion":draft["version"],"issueCount":clean.len()});
    execute(
        db,
        "UPDATE DraftChapter SET continuityCheckJson=?,updatedAt=? WHERE id=?",
        &[json!(checked.to_string()), json!(now()), json!(draft_id)],
    )?;
    Ok(clean.len())
}

fn persist_memory_proposals(
    db: &Connection,
    run_id: &str,
    project_id: &str,
    plan_id: &str,
    draft: &Value,
    output: &Value,
    batch: bool,
) -> Result<usize> {
    let draft_id = draft["id"].as_str().ok_or("草稿编号无效。")?;
    let items = output["items"]
        .as_array()
        .filter(|rows| rows.len() <= 20)
        .ok_or("草稿记忆结果格式无效。")?;
    let mut clean = Vec::new();
    let mut keys = HashSet::new();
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
        if batch && category == "chapter-note" {
            continue;
        }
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
                crate::chapter_titles::draft_number(db, draft)?,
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
        if batch
            && key
                .as_ref()
                .is_some_and(|key| !keys.insert((category, key.clone())))
        {
            continue;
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
        db,
        "DELETE FROM MemoryProposal WHERE draftId=? AND state='pending'",
        &[json!(draft_id)],
    )?;
    for (category, key, title, content, state) in &clean {
        insert_memory_proposal(
            db, run_id, project_id, plan_id, draft_id, category, key, title, content, state,
        )?;
    }
    proposals::reconcile_draft(db, Some(draft_id))?;
    Ok(clean.len())
}

fn insert_memory_proposal(
    db: &Connection,
    run_id: &str,
    project_id: &str,
    plan_id: &str,
    draft_id: &str,
    category: &str,
    key: &Option<String>,
    title: &Option<String>,
    content: &str,
    state: &str,
) -> Result<String> {
    let proposal_id = id();
    let existing = if let Some(key) = key {
        query(db,"SELECT id,isUserEdited FROM MemoryEntry WHERE projectId=? AND layer='creation' AND planId=? AND category=? AND key=? AND isCurrent=1 ORDER BY updatedAt DESC LIMIT 1",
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
    execute(db,"INSERT INTO MemoryProposal(id,projectId,runId,draftId,kind,category,key,title,content,status,citationsJson,layer,planId,sourceChaptersJson,targetEntryId,reason,state,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,?,'[]','creation',?,'[]',?,?,'pending',?,?)",
        &[json!(proposal_id),json!(project_id),json!(run_id),json!(draft_id),json!(kind),json!(category),
            json!(key),json!(title),json!(content),json!(state),json!(plan_id),target,
            json!(if kind=="conflict"{Some("目标条目已人工修改，需人工裁决。")}else{None}),json!(now()),json!(now())])?;
    Ok(proposal_id)
}

fn round_number(anchor: &Value, payload: &Value) -> Result<u64> {
    let index = anchor["index"].as_u64().ok_or("草稿章序无效。")?;
    Ok(payload["round"]
        .as_u64()
        .filter(|round| *round > 0)
        .unwrap_or(index))
}

fn saved_round_memory(
    db: &Connection,
    run_id: &str,
    project_id: &str,
    plan_id: &str,
    anchor: &Value,
    payload: &Value,
) -> Result<Option<usize>> {
    let round = round_number(anchor, payload)?;
    let rows = query(db,
        "SELECT category,key FROM MemoryProposal WHERE projectId=? AND planId=? AND runId=? AND draftId=?",
        &[json!(project_id), json!(plan_id), json!(run_id), anchor["id"].clone()])?;
    let key = format!("arc:{round}");
    Ok(rows
        .iter()
        .any(|row| row["category"] == "summary" && row["key"] == key)
        .then_some(rows.len()))
}

fn persist_round_memory(
    db: &Connection,
    run_id: &str,
    project_id: &str,
    plan_id: &str,
    anchor: &Value,
    payload: &Value,
    output: &Value,
) -> Result<usize> {
    let summary = output["summary"]
        .as_str()
        .map(str::trim)
        .filter(|summary| !summary.is_empty() && summary.encode_utf16().count() <= 700)
        .ok_or("本轮卷摘要缺失或过长。")?;
    let round = round_number(anchor, payload)?;
    let draft_id = anchor["id"].as_str().ok_or("草稿编号无效。")?;
    let count = persist_memory_proposals(db, run_id, project_id, plan_id, anchor, output, true)?;
    let proposal = insert_memory_proposal(
        db,
        run_id,
        project_id,
        plan_id,
        draft_id,
        "summary",
        &Some(format!("arc:{round}")),
        &Some(format!("第 {round} 轮卷摘要")),
        summary,
        "inferred",
    )?;
    proposals::accept_in_transaction(db, &proposal)?;
    Ok(count + 1)
}

pub(crate) fn ensure_checked(drafts: &[Value], run_id: Option<&str>) -> Result<()> {
    for draft in drafts {
        let saved: Value = serde_json::from_str(draft["continuityCheckJson"].as_str().unwrap_or(""))
            .unwrap_or(Value::Null);
        if saved["draftVersion"] != draft["version"] || run_id.is_some_and(|id| saved["runId"] != id) {
            return Err("正文已更新，请重新核查。".into());
        }
    }
    Ok(())
}

fn save_arc_progress(db: &Connection, project: &str, plan: &str, mut progress: Value) -> Result<()> {
    progress["updatedAt"] = json!(chrono::Utc::now().to_rfc3339());
    execute(db, "UPDATE ContinuationPlan SET arcProgressJson=?,updatedAt=? WHERE projectId=? AND id=?",
        &[json!(progress.to_string()),json!(now()),json!(project),json!(plan)])?;
    Ok(())
}

pub(crate) fn append_arc_goals(db: &Connection, project: &str, plan: &str, goals: &[Value]) -> Result<()> {
    if goals.is_empty() {
        return Ok(());
    }
    crate::continuation::initialize_arc_progress(db, project, plan)?;
    let mut progress = context::CreationGuidance::load(db, project, Some(plan))?.progress;
    let pending = progress["pendingGoals"].as_array_mut().ok_or("篇章进度格式无效。")?;
    for goal in goals {
        if !pending.contains(goal) {
            pending.push(goal.clone());
        }
    }
    save_arc_progress(db, project, plan, progress)
}

fn update_arc_progress(db: &Connection, project: &str, plan: &str, drafts: &[Value], payload: &Value, output: &Value) -> Result<()> {
    let first_index = drafts.first().and_then(|draft| draft["index"].as_i64());
    crate::continuation::rebuild_arc_progress(db, project, plan, first_index, false)?;
    let mut progress = context::CreationGuidance::load(db, project, Some(plan))?.progress;
    let round = round_number(drafts.last().ok_or("本轮没有正文。")?, payload)?;
    let chapter_numbers = drafts.iter().map(|row| crate::chapter_titles::draft_number(db, row))
        .collect::<Result<Vec<_>>>()?;
    let completed = output["completedNodes"].as_array().map(Vec::as_slice).unwrap_or_default();
    let nodes = progress["completedNodes"].as_array_mut().ok_or("篇章进度格式无效。")?;
    if completed.is_empty() {
        nodes.push(json!({"title":format!("第 {round} 轮"),"chapterNumbers":chapter_numbers,"summary":output["summary"]}));
    } else {
        for node in completed {
            let numbers = node["chapterNumbers"].as_array().ok_or("篇章节点缺少章号。")?;
            if numbers.iter().any(|number| !number.as_i64().is_some_and(|number| chapter_numbers.contains(&number))) {
                return Err("篇章节点章号须来自本轮已通过核查的正文。".into());
            }
            let mut saved = json!({"title":node["title"],"chapterNumbers":numbers});
            if let Some(summary) = node["summary"].as_str() {
                saved["summary"] = json!(summary);
            }
            nodes.push(saved);
        }
    }
    if let Some(trajectory) = output["roughTrajectory"].as_str() {
        progress["roughTrajectory"] = json!(trajectory);
    }
    if output["pendingGoals"].is_array() {
        progress["pendingGoals"] = output["pendingGoals"].clone();
    }
    if output["concluded"] != true && progress["pendingGoals"].as_array().is_some_and(Vec::is_empty) {
        progress["pendingGoals"] = json!([crate::continuation::pending_goal("完成本篇收束", &json!("closing_goal"))]);
    }
    progress["lastRound"] = json!(round);
    save_arc_progress(db, project, plan, progress)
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

fn refresh_fix_evidence(
    db: &Connection,
    project_id: &str,
    draft_id: &str,
    content: &str,
    fixed: &[Value],
) -> Result<()> {
    let draft = json!({"id":draft_id,"content":content});
    for issue in fixed {
        execute(db,
            "UPDATE ContinuityIssue SET status='resolved',updatedAt=? WHERE id=? AND status IN ('open','accepted')",
            &[json!(now()), issue["id"].clone()])?;
    }
    let scoped = query(db,
        "SELECT id,evidenceJson FROM ContinuityIssue WHERE projectId=? AND status IN ('open','accepted') AND instr(evidenceJson,?)>0",
        &[json!(project_id), json!(draft_id)])?;
    for issue in scoped {
        let Ok(mut evidence) =
            serde_json::from_str::<Vec<Value>>(issue["evidenceJson"].as_str().unwrap_or("[]"))
        else {
            continue;
        };
        let mut changed = false;
        for reference in &mut evidence {
            if reference["kind"] != "draft" || reference["draftId"] != draft_id {
                continue;
            }
            let original = reference.clone();
            if let Some(current) =
                draft_evidence(&draft, reference["excerpt"].as_str().unwrap_or(""))
            {
                *reference = current;
            } else if let Some(fields) = reference.as_object_mut() {
                fields.remove("startOffset");
                fields.remove("endOffset");
            }
            changed |= original != *reference;
        }
        if changed {
            execute(
                db,
                "UPDATE ContinuityIssue SET evidenceJson=?,updatedAt=? WHERE id=?",
                &[
                    json!(json!(evidence).to_string()),
                    json!(now()),
                    issue["id"].clone(),
                ],
            )?;
        }
    }
    Ok(())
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
    payload: &Value,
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
    Ok(match payload["severityFilter"].as_str() {
        Some("all") => rows,
        Some("none") => Vec::new(),
        _ => rows
            .into_iter()
            .filter(|row| row["severity"] == "error")
            .collect(),
    })
}

pub fn drafts_needing_fix(
    db: &Connection,
    project_id: &str,
    plan_id: &str,
    draft_id: Option<&str>,
    payload: &Value,
) -> Result<Vec<Value>> {
    let drafts = scoped_drafts(db, project_id, plan_id, draft_id, payload)?;
    let issue_ids = issue_ids_from(payload);
    let mut needing = Vec::new();
    for draft in drafts {
        let Some(id) = draft["id"].as_str() else {
            continue;
        };
        if !target_issues_for_draft(db, project_id, id, &issue_ids, payload)?.is_empty() {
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
    let issues = target_issues_for_draft(db, project_id, draft_id, &issue_ids, payload)?;
    if issues.is_empty() {
        return Ok((0, json!({})));
    }
    let plan_id = draft["planId"].as_str().ok_or("草稿方向无效。")?;
    let version = plan_version(db, project_id, plan_id)?;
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

    let system = "你是一名小说编辑，依据连续性问题定向修订当前草稿。遵守起点及之前的原著事实、创作要求、故事记忆和同方向正文。保留本章原有的情节推进、章纲节拍、叙事文风和原有篇幅，只修正列出的问题并交付完整正文。只返回 JSON：{\"title\": string, \"content\": string}。";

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

    let (output, fix_usage) =
        model::request_tracked(db, run_id, profile, system, &prompt, 8192, "continuity-fix")?;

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

    let auto_recheck = payload["autoRecheck"].as_bool().unwrap_or(true);
    if !auto_recheck && draft["content"].as_str() == Some(new_content) {
        if payload["rolling"] == true {
            return Ok((0, fix_usage));
        }
        return Err("修订结果未改动正文，已保留待处理问题。".into());
    }
    let tx = db.transaction().map_err(|e| e.to_string())?;
    ensure_active(&tx, run_id)?;
    if plan_version(&tx, project_id, plan_id)? != version {
        return Err("方向配置已修改，请重新运行。".into());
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
        &[
            json!(new_title),
            json!(new_content),
            json!(now()),
            json!(draft_id),
        ],
    )?;
    if !auto_recheck {
        refresh_fix_evidence(&tx, project_id, draft_id, new_content, &issues)?;
    }
    tx.commit().map_err(|e| e.to_string())?;

    if auto_recheck {
        let _ = run(
            db,
            profile,
            run_id,
            project_id,
            &format!("check-{draft_id}"),
            true,
        )?;
    }
    Ok((1, fix_usage))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("schema.sql")).unwrap();
        db.execute_batch(
            "CREATE TABLE NativePlanNumbering(planId TEXT PRIMARY KEY,firstNumber INTEGER);
            INSERT INTO NativePlanNumbering VALUES('p',1);
            INSERT INTO NovelProject(id,name,updatedAt) VALUES('n','测试',0);
            INSERT INTO ContinuationPlan(id,projectId,direction,updatedAt) VALUES('p','n','方向',0);
            INSERT INTO DraftChapter(id,projectId,planId,\"index\",content,updatedAt) VALUES
                ('a','n','p',1,'第一章',0),('b','n','p',2,'本章警告证据',0);",
        )
        .unwrap();
        db
    }

    #[test]
    fn batch_issue_reference_resolution_handles_model_variants_and_skips_references() {
        let drafts = vec![
            json!({"id":"a","index":70,"title":"第一章标题","content":"本章包含独特逐字摘录内容。"}),
            json!({"id":"b","index":71,"title":"归乡与旧信","content":"第二章另一段独特摘录。"}),
            json!({"id":"c","index":72,"title":"对照章节","content":"这段是纯对照章节的内容。"}),
        ];
        let references = vec![drafts[2].clone()];
        let resolve = |issue: Value, start: usize, end: usize| {
            resolve_batch_issue_offset(&issue, &drafts, &references, start, end, 144)
        };

        assert_eq!(draft_reference(" [D1] "), Some(0));
        assert_eq!(draft_reference("[d2]"), Some(1));
        assert_eq!(resolve(json!({"draftRef":"第214章"}), 0, 2), Some(1));
        assert_eq!(resolve(json!({"draftRef":"D71"}), 0, 2), Some(1));
        assert_eq!(resolve(json!({"draftRef":""}), 0, 2), None);
        assert_eq!(resolve(json!({"draftRef":"错写编号","draftExcerpts":["独特逐字摘录内容"]}), 0, 2), Some(0));
        assert_eq!(resolve(json!({"draftRef":"D3","draftRefs":[{"ref":"[D2]"}]}), 0, 2), Some(1));
        assert_eq!(resolve(json!({"draftRef":"D3","draftExcerpts":["纯对照章节的内容"]}), 0, 2), None);
        assert_eq!(resolve(json!({"draftRef":null}), 1, 2), Some(1));
    }

    #[test]
    fn only_batch_review_defaults_to_multiple_drafts() {
        let db = fixture();
        let units = |payload, check| planned_units(&db, "n", "p", None, &payload, check).unwrap();
        assert_eq!(units(json!({}), true)[0]["id"], "check-batch-1");
        assert_eq!(units(json!({}), false).len(), 2);
        assert_eq!(
            units(json!({"batchMode":true}), false)[0]["id"],
            "memo-batch-1"
        );
        assert_eq!(
            units(json!({"minIndex":2,"maxIndex":2}), true)[0]["id"],
            "check-b"
        );
        assert_eq!(
            units(json!({"fullArc":true,"minIndex":2}), true)[0]["batchChapterCount"],
            2
        );
    }

    #[test]
    fn rolling_fix_resolves_only_selected_issues_and_refreshes_warning_evidence() {
        let db = fixture();
        db.execute_batch("INSERT INTO ContinuityIssue(id,projectId,draftId,category,severity,description,updatedAt) VALUES
            ('previous','n','a','时间','error','上一轮',0),('error','n','b','因果','error','本轮严重',0),
            ('warning','n','b','时间','warning','本轮警告',0);")
            .unwrap();
        let text = json!({"id":"b","content":"本章警告证据"});
        let evidence = json!([draft_evidence(&text, "警告证据").unwrap()]).to_string();
        execute(
            &db,
            "UPDATE ContinuityIssue SET evidenceJson=? WHERE id='warning'",
            &[json!(evidence)],
        )
        .unwrap();
        let drafts =
            drafts_needing_fix(&db, "n", "p", None, &json!({"minIndex":2,"maxIndex":2})).unwrap();
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0]["id"], "b");
        let fixed = target_issues_for_draft(&db, "n", "b", &[], &Value::Null).unwrap();
        assert_eq!(fixed.len(), 1);
        assert_eq!(fixed[0]["id"], "error");
        refresh_fix_evidence(&db, "n", "b", "😀警告证据", &fixed).unwrap();
        assert!(target_issues_for_draft(&db, "n", "b", &[], &Value::Null)
            .unwrap()
            .is_empty());
        let selected =
            target_issues_for_draft(&db, "n", "b", &["warning".into()], &Value::Null).unwrap();
        assert_eq!(selected[0]["status"], "open");
        let evidence: Value =
            serde_json::from_str(selected[0]["evidenceJson"].as_str().unwrap()).unwrap();
        assert_eq!(evidence[0]["startOffset"], 2);
        assert_eq!(evidence[0]["excerpt"], "警告证据");
    }

    #[test]
    fn round_memory_persists_one_current_version_and_keeps_increment_proposals() {
        let db = fixture();
        let anchor = one(&db, "SELECT * FROM DraftChapter WHERE id='b'", &[]).unwrap();
        let payload = json!({"round":3});
        let output = json!({"summary":"首版卷摘要","items":[{
            "category":"timeline","key":"return","title":"归来","content":"人物回到故乡"}
        ]});
        assert_eq!(
            persist_round_memory(&db, "run-1", "n", "p", &anchor, &payload, &output).unwrap(),
            2
        );
        assert_eq!(
            saved_round_memory(&db, "run-1", "n", "p", &anchor, &payload).unwrap(),
            Some(2)
        );
        let mut updated = output;
        updated["summary"] = json!("新版卷摘要");
        persist_round_memory(&db, "run-2", "n", "p", &anchor, &payload, &updated).unwrap();
        let row = one(&db, "SELECT * FROM MemoryEntry WHERE planId='p' AND category='summary' AND key='arc:3' AND isCurrent=1", &[]).unwrap();
        assert_eq!(row["layer"], "creation");
        assert_eq!(row["content"], "新版卷摘要");
        assert_eq!(row["revision"], 2);
        let pending = query(
            &db,
            "SELECT * FROM MemoryProposal WHERE state='pending'",
            &[],
        )
        .unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["category"], "timeline");
    }
}
