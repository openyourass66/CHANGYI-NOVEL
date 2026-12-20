use crate::database::{one, query, Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const CATEGORY_ORDER: &[(&str, &str)] = &[
    ("summary", "全书概要"),
    ("thread", "悬念台账"),
    ("character", "人物"),
    ("story-bible", "设定集"),
    ("timeline", "时间线"),
    ("style", "文风"),
    ("glossary", "术语表"),
    ("outline", "续写大纲"),
    ("chapter-note", "章节笔记"),
];

#[derive(Clone, Debug, Default)]
pub struct CreationScope {
    pub start_chapter_id: Option<String>,
    pub start_chapter_number: Option<i64>,
    pub requirement: String,
    pub plan_id: Option<String>,
    pub branch_mode: String,
    pub ref_range: Option<(usize, usize)>,
}

impl CreationScope {
    pub fn is_follow_mainline(&self) -> bool {
        self.branch_mode.trim() != "free"
    }

    pub fn from_project(db: &Connection, project_id: &str) -> Result<Self> {
        let snap = crate::continuation::creation_snapshot(db, project_id)?;
        Ok(Self {
            start_chapter_id: snap.start_chapter_id,
            start_chapter_number: snap.start_chapter_number,
            requirement: snap.requirement,
            plan_id: None,
            branch_mode: snap.branch_mode,
            ref_range: None,
        })
    }

    pub fn from_plan(db: &Connection, project_id: &str, plan_id: &str) -> Result<Self> {
        let plan = one(
            db,
            "SELECT startChapterId,startChapterNumber,creationRequirement,branchMode,refEndChapterNumber,legacyMigrated FROM ContinuationPlan WHERE id=? AND projectId=?",
            &[json!(plan_id), json!(project_id)],
        )?;
        let branch_mode =
            crate::continuation::normalize_branch_mode(plan["branchMode"].as_str()).to_string();
        let ref_end = plan["refEndChapterNumber"]
            .as_i64()
            .filter(|n| *n > 0)
            .map(|n| n as usize);
        let start_num = plan["startChapterNumber"]
            .as_i64()
            .filter(|n| *n > 0)
            .map(|n| n as usize);
        let ref_range = match (start_num, ref_end) {
            (Some(s), Some(e)) if e > s => Some((s + 1, e)),
            _ => None,
        };
        Ok(Self {
            start_chapter_id: plan["startChapterId"].as_str().map(str::to_string),
            start_chapter_number: plan["startChapterNumber"].as_i64().filter(|n| *n > 0),
            requirement: plan["creationRequirement"]
                .as_str().filter(|_| plan["legacyMigrated"] != 1)
                .unwrap_or("")
                .trim()
                .to_string(),
            plan_id: Some(plan_id.to_string()),
            branch_mode,
            ref_range,
        })
    }
}

pub(crate) struct CreationGuidance {
    pub requirements: Value,
    pub directions: Value,
    pub progress: Value,
    pub summary: String,
    pub legacy_migrated: bool,
}

impl CreationGuidance {
    pub(crate) fn load(db: &Connection, project: &str, plan: Option<&str>) -> Result<Self> {
        let decode = |row: &Value, field: &str, default: Value| {
            serde_json::from_str(row[field].as_str().unwrap_or("")).unwrap_or(default)
        };
        if let Some(plan) = plan {
            let row = one(db, "SELECT requirementItemsJson,directionItemsJson,arcProgressJson,summary,legacyMigrated
                FROM ContinuationPlan WHERE projectId=? AND id=?", &[json!(project),json!(plan)])?;
            Ok(Self {
                requirements: decode(&row, "requirementItemsJson", json!([])),
                directions: decode(&row, "directionItemsJson", json!([])),
                progress: decode(&row, "arcProgressJson", Value::Null),
                summary: row["summary"].as_str().unwrap_or("").to_owned(),
                legacy_migrated: row["legacyMigrated"] == 1,
            })
        } else {
            let row = crate::continuation::creation_settings_row(db, project)?.unwrap_or(Value::Null);
            Ok(Self { requirements: row["requirementItems"].clone(), directions: json!([]),
                progress: Value::Null, summary: String::new(),
                legacy_migrated: row["legacyRequirementMigrated"] == true })
        }
    }

    fn items(&self) -> impl Iterator<Item = &Value> {
        [&self.requirements, &self.directions].into_iter().flat_map(|rows| rows.as_array().into_iter().flatten())
    }

    fn source_query(&self) -> String {
        self.items().filter(|item| item["kind"] == "source_reference")
            .filter_map(|item| item["content"].as_str()).collect::<Vec<_>>().join("\n")
    }

    fn prompt(&self, requirement: &str) -> String {
        self.prompt_with_legacy_budget(requirement, 16_000)
    }

    fn prompt_with_legacy_budget(&self, requirement: &str, budget: usize) -> String {
        let mut blocks = Vec::new();
        for (strength, heading) in [
            ("hard", "【硬要求（必须遵守）】"),
            ("reference", "【参考条目（仅供创作参考）】"),
        ] {
            let lines = self.items().filter(|item| item["strength"] == strength)
                .map(|item| format!("- [{}] {}{}", item["kind"].as_str().unwrap_or(""),
                    item["label"].as_str().map(|label| format!("{label}：")).unwrap_or_default(),
                    item["content"].as_str().unwrap_or("")))
                .collect::<Vec<_>>().join("\n");
            if !lines.is_empty() {
                blocks.push(format!("{heading}\n{lines}"));
            }
        }
        if !self.legacy_migrated {
            let allowance = budget - 40;
            let legacy = [
                ("旧红线", requirement, allowance * 7 / 8),
                ("旧蓝图", self.summary.as_str(), allowance / 8),
            ].into_iter()
                .filter(|(_, value, _)| !value.trim().is_empty())
                .map(|(label, value, limit)| {
                    let value = value.trim();
                    let excerpt = truncate_utf16(value, limit - 1);
                    let suffix = if excerpt.len() < value.len() { "…" } else { "" };
                    format!("{label}：{excerpt}{suffix}")
                }).collect::<Vec<_>>().join("\n");
            if !legacy.is_empty() {
                blocks.push(format!("【补充说明（兼容原文）】\n{legacy}"));
            }
        }
        if self.progress.is_object() {
            let mut progress = self.progress.clone();
            if progress["roughTrajectory"].as_str().is_some_and(|text| text.trim() == self.summary.trim()) {
                // Older progress seeded its trajectory from the compatibility blueprint.
                progress["roughTrajectory"] = json!("");
            }
            blocks.push(format!("【当前篇章进度】\n{progress}"));
        }
        blocks.join("\n\n")
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ContextBudget {
    pub fact_memories: usize,
    pub creation_memories: usize,
    pub ref_memories_window: usize,
    pub ref_memories_total: usize,
    pub ref_memories_free: usize,
    pub recent_chapters: usize,
    pub earlier_excerpts_total: usize,
    pub earlier_excerpts_per: usize,
    pub after_seq_total: usize,
    pub after_seq_per: usize,
    pub after_free_total: usize,
    pub include_memories_in_text: bool,
}

impl ContextBudget {
    /// 写作/大纲/方向/全书统合：保留较完整上下文（约 2–2.5 万字以内）。
    pub const fn standard() -> Self {
        Self {
            fact_memories: 10000,
            creation_memories: 3500,
            ref_memories_window: 4000,
            ref_memories_total: 5000,
            ref_memories_free: 2400,
            recent_chapters: 6500,
            earlier_excerpts_total: 2400,
            earlier_excerpts_per: 1200,
            after_seq_total: 4200,
            after_seq_per: 750,
            after_free_total: 1800,
            include_memories_in_text: true,
        }
    }

    /// 连续性检查：记忆仅通过 [M1] 列表发送一次，不重复塞入 ctx.text。
    pub const fn continuity_check() -> Self {
        Self {
            fact_memories: 6000,
            creation_memories: 2500,
            ref_memories_window: 1800,
            ref_memories_total: 2400,
            ref_memories_free: 1200,
            recent_chapters: 3600,
            earlier_excerpts_total: 1600,
            earlier_excerpts_per: 800,
            after_seq_total: 1800,
            after_seq_per: 450,
            after_free_total: 1000,
            include_memories_in_text: false,
        }
    }

    /// 连续性修订：已有明确问题清单和证据依据，收紧背景预算。
    pub const fn continuity_fix() -> Self {
        Self {
            fact_memories: 4500,
            creation_memories: 2000,
            ref_memories_window: 1500,
            ref_memories_total: 2000,
            ref_memories_free: 1000,
            recent_chapters: 3000,
            earlier_excerpts_total: 1200,
            earlier_excerpts_per: 600,
            after_seq_total: 1500,
            after_seq_per: 500,
            after_free_total: 800,
            include_memories_in_text: true,
        }
    }

    /// 草稿记忆提取：只核对已有记忆避免重复，无需后续原著对照。
    pub const fn draft_memory() -> Self {
        Self {
            fact_memories: 5000,
            creation_memories: 2500,
            ref_memories_window: 0,
            ref_memories_total: 0,
            ref_memories_free: 0,
            recent_chapters: 1500,
            earlier_excerpts_total: 0,
            earlier_excerpts_per: 0,
            after_seq_total: 0,
            after_seq_per: 0,
            after_free_total: 0,
            include_memories_in_text: false,
        }
    }

    pub fn for_task(task: &str) -> Self {
        match task {
            "continuity-check" => Self::continuity_check(),
            "continuity-fix" => Self::continuity_fix(),
            "draft-memory" => Self::draft_memory(),
            _ => Self::standard(),
        }
    }

    pub fn draft_history_budget(task: &str) -> usize {
        match task {
            "draft" => 10000,
            "continuity-check" => 6000,
            "continuity-fix" => 5000,
            "draft-memory" => 3000,
            _ => 8000,
        }
    }

    pub fn recent_chapter_count(task: &str) -> usize {
        match task {
            "book-synthesis" | "draft-memory" => 1,
            "draft" => 3,
            _ => 2,
        }
    }
}

pub struct Context {
    pub text: String,
    pub total_chars: usize,
    pub memory_count: usize,
    pub chapter_count: usize,
    pub before_chapter_count: usize,
    pub is_middle_start: bool,
    pub memory_sample: String,
    pub memories: Vec<Value>,
}

pub fn build(db: &Connection, project_id: &str, last_n: usize) -> Result<Context> {
    build_for(db, project_id, last_n, "")
}

pub fn build_for(db: &Connection, project_id: &str, last_n: usize, focus: &str) -> Result<Context> {
    build_scoped(db, project_id, last_n, focus, &CreationScope::default())
}

fn format_memories(memories: &[Value]) -> (String, usize) {
    let mut digest = Vec::new();
    let mut included = 0usize;
    for (category, label) in CATEGORY_ORDER {
        let mut lines = Vec::new();
        for entry in memories.iter().filter(|row| row["category"] == *category) {
            let title = entry["title"]
                .as_str()
                .or_else(|| entry["key"].as_str())
                .unwrap_or("（无标题）");
            let status = match entry["status"].as_str().unwrap_or("") {
                "confirmed" => "明述",
                "inferred" => "推断",
                "unknown" => "未知",
                "open" => "未解决",
                "advanced" => "推进中",
                "resolved" => "已解决",
                "uncertain" => "不确定",
                _ => "未知",
            };
            let content = entry["content"]
                .as_str()
                .unwrap_or("")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let line = format!("- {title}（{status}）：{content}");
            included += 1;
            lines.push(line);
        }
        if !lines.is_empty() {
            digest.push(format!("## {label}\n{}", lines.join("\n")));
        }
    }
    (digest.join("\n\n"), included)
}

fn source_chapters(row: &Value) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(row["sourceChaptersJson"].as_str().unwrap_or("[]"))
        .unwrap_or_default()
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect()
}

fn is_within_start(
    sources: &[String],
    chapter_order: &HashMap<String, usize>,
    start_pos: usize,
) -> bool {
    !sources.is_empty()
        && sources
            .iter()
            .all(|cid| chapter_order.get(cid).is_some_and(|&idx| idx <= start_pos))
}

pub(crate) fn original_versions<'a>(
    row: &'a Value,
    by_id: &'a HashMap<&'a str, &'a Value>,
) -> impl Iterator<Item = &'a Value> {
    let mut seen = HashSet::new();
    std::iter::successors(Some(row), move |current| {
        let previous = current["supersedesId"].as_str()?;
        by_id.get(previous).copied()
    })
    .take_while(move |item| {
        item["layer"].as_str().unwrap_or("original") == "original"
            && seen.insert(item["id"].as_str())
    })
}

fn select_relevant_memories(all: &[Value], focus: &str, budget: usize) -> Vec<Value> {
    let query = terms(focus);
    if query.is_empty() {
        return Vec::new();
    }
    let filtered: Vec<Value> = all
        .iter()
        .filter(|row| {
            let title = format!(
                "{} {}",
                row["title"].as_str().unwrap_or(""),
                row["key"].as_str().unwrap_or("")
            );
            relevance(&title, &query) > 0
                || relevance(row["content"].as_str().unwrap_or(""), &query) > 0
        })
        .cloned()
        .collect();
    if filtered.is_empty() {
        return Vec::new();
    }
    select_memories(&filtered, focus, budget)
}

fn select_chapter_excerpts(
    chapters: &[Value],
    focus: &str,
    max_chapters: usize,
    per_chapter_budget: usize,
    total_budget: usize,
) -> Vec<String> {
    let query = terms(focus);
    if query.is_empty() || chapters.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(usize, usize)> = chapters
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            let title = row["rawTitle"].as_str().unwrap_or("");
            let content = row["content"].as_str().unwrap_or("");
            let score = relevance(title, &query) * 10 + relevance(content, &query);
            (score > 0).then_some((i, score))
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored.truncate(max_chapters);
    scored.sort_by_key(|(i, _)| *i);
    let mut blocks = Vec::new();
    let mut used = 0usize;
    for (i, _) in scored {
        let remaining = total_budget.saturating_sub(used);
        if remaining < 200 {
            break;
        }
        let row = &chapters[i];
        let header = format!("### {}\n", crate::chapter_titles::original_title(row));
        let budget = remaining
            .min(per_chapter_budget)
            .saturating_sub(header.encode_utf16().count() + 4);
        if budget < 120 {
            break;
        }
        let body = excerpt(row["content"].as_str().unwrap_or(""), focus, budget);
        if body.is_empty() {
            continue;
        }
        let block = format!("{header}{body}");
        used += block.encode_utf16().count() + 2;
        blocks.push(block);
    }
    blocks
}

pub fn build_scoped(
    db: &Connection,
    project_id: &str,
    last_n: usize,
    focus: &str,
    scope: &CreationScope,
) -> Result<Context> {
    build_scoped_with_budget(
        db,
        project_id,
        last_n,
        focus,
        scope,
        ContextBudget::standard(),
    )
}

fn start_position(chapters: &[Value], scope: &CreationScope) -> Option<usize> {
    if chapters.is_empty() {
        None
    } else if let Some(cid) = scope.start_chapter_id.as_deref() {
        chapters
            .iter()
            .position(|row| row["id"].as_str() == Some(cid))
            .or_else(|| {
                scope
                    .start_chapter_number
                    .filter(|n| *n > 0)
                    .and_then(|num| {
                        chapters
                            .iter()
                            .rposition(|row| row["normalizedIndex"].as_i64().unwrap_or(0) <= num)
                    })
            })
            .or_else(|| chapters.len().checked_sub(1))
    } else if let Some(num) = scope.start_chapter_number.filter(|n| *n > 0) {
        chapters
            .iter()
            .rposition(|row| row["normalizedIndex"].as_i64().unwrap_or(0) <= num)
            .or_else(|| chapters.len().checked_sub(1))
    } else {
        chapters.len().checked_sub(1)
    }
}

pub fn build_scoped_with_budget(
    db: &Connection,
    project_id: &str,
    last_n: usize,
    focus: &str,
    scope: &CreationScope,
    budget: ContextBudget,
) -> Result<Context> {
    let project = one(
        db,
        "SELECT name FROM NovelProject WHERE id=?",
        &[json!(project_id)],
    )?;
    let chapters = query(
        db,
        "SELECT id,volumeTitle,rawTitle,normalizedIndex,sortOrder,content,splitMethod,flagsJson FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(project_id)],
    )?;
    let start_pos = start_position(&chapters, scope);
    let (before_chapters, after_chapters): (&[Value], &[Value]) = match start_pos {
        Some(pos) => (&chapters[..=pos], &chapters[pos + 1..]),
        None => (&[], &chapters[..]),
    };
    // A later merge must not turn a saved ending into a reference-based branch.
    let advanced_ending = if let Some(plan_id) = scope
        .plan_id
        .as_deref()
        .filter(|_| !after_chapters.is_empty())
    {
        !query(db, "SELECT id FROM ContinuationPlan WHERE id=? AND projectId=? AND continuationScope='project_end'",
            &[json!(plan_id), json!(project_id)])?.is_empty()
    } else {
        false
    };
    let is_middle_start = !advanced_ending && !after_chapters.is_empty();
    let chapters = if advanced_ending {
        before_chapters
    } else {
        chapters.as_slice()
    };
    let chapter_order: HashMap<String, usize> = chapters
        .iter()
        .enumerate()
        .filter_map(|(i, row)| Some((row["id"].as_str()?.to_string(), i)))
        .collect();

    let all_rows = query(
        db,
        "SELECT * FROM MemoryEntry WHERE projectId=? ORDER BY updatedAt DESC,id",
        &[json!(project_id)],
    )?;
    let by_id: HashMap<_, _> = all_rows
        .iter()
        .filter_map(|row| Some((row["id"].as_str()?, row)))
        .collect();

    let mut fact_pool = Vec::new();
    let mut creation_pool = Vec::new();
    let mut reference_pool = Vec::new();
    for row in &all_rows {
        if row["isCurrent"] != true {
            continue;
        }
        let layer = row["layer"].as_str().unwrap_or("original");
        if layer == "creation" {
            if scope
                .plan_id
                .as_deref()
                .is_some_and(|pid| row["planId"].as_str() == Some(pid))
            {
                creation_pool.push(row.clone());
            }
            continue;
        }
        if after_chapters.is_empty() {
            fact_pool.push(row.clone());
            continue;
        }
        let Some(pos) = start_pos else {
            reference_pool.push(row.clone());
            continue;
        };
        let sources = source_chapters(row);
        if is_within_start(&sources, &chapter_order, pos) {
            fact_pool.push(row.clone());
        } else {
            if let Some(ancestor) = original_versions(row, &by_id)
                .skip(1)
                .take(100)
                .find(|prev| is_within_start(&source_chapters(prev), &chapter_order, pos))
            {
                fact_pool.push(ancestor.clone());
            }
            reference_pool.push(row.clone());
        }
    }

    let guidance = CreationGuidance::load(db, project_id, scope.plan_id.as_deref())?;
    let legacy_focus = if guidance.legacy_migrated { "" } else { truncate_utf16(&scope.requirement, 1000) };
    let query_focus = format!("{}\n{legacy_focus}\n{focus}", guidance.source_query());
    let combined_focus = format!(
        "{}\n{}",
        query_focus,
        before_chapters
            .iter()
            .rev()
            .take(last_n)
            .map(|row| row["content"].as_str().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n")
    );
    let fact_budget = if is_middle_start {
        budget.fact_memories.saturating_mul(5) / 6
    } else {
        budget.fact_memories
    };
    let fact_memories = select_memories(&fact_pool, &combined_focus, fact_budget);
    let creation_memories = if creation_pool.is_empty() || budget.creation_memories == 0 {
        Vec::new()
    } else {
        select_memories(&creation_pool, &combined_focus, budget.creation_memories)
    };
    let follow_mainline = is_middle_start && scope.is_follow_mainline();
    let mainline_window: Option<(usize, usize)> = if is_middle_start {
        let after_start = start_pos.map(|p| p + 1).unwrap_or(0);
        if after_start < chapters.len() {
            let last_idx = chapters.len() - 1;
            let (win_start, win_end) = if let Some((r_start, r_end)) = scope.ref_range {
                let s = r_start.saturating_sub(1).max(after_start).min(last_idx);
                let e = r_end.saturating_sub(1).max(s).min(last_idx);
                (s, e)
            } else {
                (after_start, (after_start + 14).min(last_idx))
            };
            Some((win_start, win_end))
        } else {
            None
        }
    } else {
        None
    };

    let reference_memories = if follow_mainline && budget.ref_memories_total > 0 {
        if let Some((win_start, win_end)) = mainline_window {
            let mut in_window: Vec<(usize, Value)> = Vec::new();
            let mut outside_window: Vec<Value> = Vec::new();
            for row in &reference_pool {
                let sources = source_chapters(row);
                let first_in_win = sources
                    .iter()
                    .filter_map(|cid| chapter_order.get(cid).copied())
                    .filter(|pos| *pos >= win_start && *pos <= win_end)
                    .min();
                if let Some(pos) = first_in_win {
                    in_window.push((pos, row.clone()));
                } else {
                    outside_window.push(row.clone());
                }
            }
            in_window.sort_by_key(|(pos, _)| *pos);
            let mut chosen = Vec::new();
            let mut used = 0usize;
            for (_, mut row) in in_window {
                if used >= budget.ref_memories_window {
                    break;
                }
                let content = row["content"].as_str().unwrap_or("");
                let len = content.encode_utf16().count();
                let remaining = budget.ref_memories_window.saturating_sub(used);
                if len > remaining {
                    if remaining < 120 {
                        break;
                    }
                    row["content"] = json!(excerpt(content, &query_focus, remaining));
                }
                used += row["content"].as_str().unwrap_or("").encode_utf16().count();
                chosen.push(row);
            }
            let extra_budget = budget.ref_memories_total.saturating_sub(used);
            if extra_budget >= 400 && !outside_window.is_empty() {
                chosen.extend(select_relevant_memories(
                    &outside_window,
                    &query_focus,
                    extra_budget,
                ));
            }
            chosen
        } else {
            select_relevant_memories(&reference_pool, &query_focus, budget.ref_memories_window)
        }
    } else if is_middle_start && budget.ref_memories_free > 0 {
        select_relevant_memories(&reference_pool, &query_focus, budget.ref_memories_free)
    } else {
        Vec::new()
    };

    let mut blocks = vec![format!(
        "【作品】{}",
        project["name"].as_str().unwrap_or("未命名作品")
    )];
    let creation = guidance.prompt(&scope.requirement);
    if !creation.is_empty() {
        blocks.push(creation);
    }
    if !chapters.is_empty() {
        let format_dir_row = |i: usize, row: &Value| -> String {
            let num = row["normalizedIndex"]
                .as_i64()
                .filter(|n| *n > 0)
                .unwrap_or(i as i64 + 1);
            let title = crate::chapter_titles::original_title(row);
            if start_pos.is_some_and(|pos| i > pos) {
                if follow_mainline && mainline_window.is_some_and(|(ws, we)| i >= ws && i <= we) {
                    format!("{num}. {title}（起点之后，当前对照主线）")
                } else {
                    format!("{num}. {title}（起点之后，仅供检索参考）")
                }
            } else {
                format!("{num}. {title}")
            }
        };
        if chapters.len() <= 80 {
            let titles = chapters
                .iter()
                .enumerate()
                .map(|(i, row)| format_dir_row(i, row))
                .collect::<Vec<_>>();
            blocks.push(format!("【章节目录】\n{}", titles.join("\n")));
        } else {
            let mut lines = Vec::new();
            let mut seen_volumes = HashSet::new();
            let mut vol_lines = Vec::new();
            for (i, row) in chapters.iter().enumerate() {
                if let Some(vt) = row["volumeTitle"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    if seen_volumes.insert(vt.to_string()) {
                        vol_lines.push(format!("- {vt}（起于全书第 {} 章）", i + 1));
                    }
                }
            }
            if !vol_lines.is_empty() {
                lines.push("【卷级结构】".to_string());
                lines.extend(vol_lines.into_iter().take(20));
            }
            let pos = start_pos.unwrap_or(chapters.len().saturating_sub(1));
            let before_from = pos.saturating_sub(14);
            let (after_from, after_to) = mainline_window.unwrap_or_else(|| {
                let s = (pos + 1).min(chapters.len().saturating_sub(1));
                let e = (pos + 25).min(chapters.len().saturating_sub(1));
                (s, e)
            });
            lines.push(format!(
                "【当前窗口目录（全书共 {} 章，已精简展示起点前后与对照区间）】",
                chapters.len()
            ));
            for i in before_from..=pos {
                lines.push(format_dir_row(i, &chapters[i]));
            }
            if is_middle_start && after_from > pos {
                if after_from > pos + 1 {
                    lines.push(format!("……（略去第 {}–{} 章）", pos + 2, after_from));
                }
                for i in after_from..=after_to.min(chapters.len().saturating_sub(1)) {
                    lines.push(format_dir_row(i, &chapters[i]));
                }
            }
            blocks.push(format!("【章节目录】\n{}", lines.join("\n")));
        }
    }

    let (fact_text, fact_included) = format_memories(&fact_memories);
    let (creation_text, creation_included) = format_memories(&creation_memories);
    if budget.include_memories_in_text {
        let fact_heading = if is_middle_start {
            "【原著事实记忆（起点及之前，不可推翻）】"
        } else {
            "【故事记忆】"
        };
        blocks.push(if fact_text.is_empty() {
            format!("{fact_heading}\n（暂无已确认的记忆条目）")
        } else {
            format!("{fact_heading}\n{fact_text}")
        });
        if !creation_text.is_empty() {
            blocks.push(format!(
                "【本分支创作记忆（当前方向已发生）】\n{creation_text}"
            ));
        }
    }

    let mut recent_blocks = Vec::new();
    let mut recent_used = 0usize;
    if budget.recent_chapters > 0 {
        for row in before_chapters.iter().rev().take(last_n) {
            let header = format!("### {}\n", crate::chapter_titles::original_title(row));
            let content = row["content"].as_str().unwrap_or("");
            let whole = format!("{header}{content}");
            let remaining = budget.recent_chapters.saturating_sub(recent_used);
            if whole.encode_utf16().count() + 2 <= remaining {
                recent_used += whole.encode_utf16().count() + 2;
                recent_blocks.push(whole);
                continue;
            }
            let tail_budget = remaining.saturating_sub(header.encode_utf16().count() + 20);
            if tail_budget >= 600 {
                let mut length = 0usize;
                let mut start = content.len();
                for (offset, ch) in content.char_indices().rev() {
                    if length + ch.len_utf16() > tail_budget {
                        break;
                    }
                    length += ch.len_utf16();
                    start = offset;
                }
                recent_blocks.push(format!("{header}（前文略）{}", &content[start..]));
            } else if recent_blocks.is_empty() {
                recent_blocks.push(whole);
            }
            break;
        }
    }
    recent_blocks.reverse();
    let recent = recent_blocks.join("\n\n");
    if !recent.is_empty() {
        let heading = if is_middle_start {
            "【起点及之前最近章节原文（硬事实）】"
        } else {
            "【最近章节原文】"
        };
        blocks.push(format!("{heading}\n{recent}"));
    }

    if before_chapters.len() > last_n && budget.earlier_excerpts_total > 0 {
        let earlier = &before_chapters[..before_chapters.len() - last_n];
        let earlier_excerpts = select_chapter_excerpts(
            earlier,
            &query_focus,
            2,
            budget.earlier_excerpts_per,
            budget.earlier_excerpts_total,
        );
        if !earlier_excerpts.is_empty() {
            blocks.push(format!(
                "【起点前相关原著片段（硬事实）】\n{}",
                earlier_excerpts.join("\n\n")
            ));
        }
    }

    if is_middle_start
        && (budget.ref_memories_total > 0
            || budget.ref_memories_free > 0
            || budget.after_seq_total > 0
            || budget.after_free_total > 0)
    {
        let mut ref_parts = Vec::new();
        let (ref_mem_text, _) = format_memories(&reference_memories);
        if !ref_mem_text.is_empty() {
            ref_parts.push(ref_mem_text);
        }
        if follow_mainline {
            if let Some((win_start, win_end)) = mainline_window {
                let mut seq_blocks = Vec::new();
                let mut seq_used = 0usize;
                if budget.after_seq_total > 0 && budget.after_seq_per > 0 {
                    for i in win_start..=win_end.min(chapters.len().saturating_sub(1)) {
                        if seq_blocks.len() >= 6 || seq_used >= budget.after_seq_total {
                            break;
                        }
                        let row = &chapters[i];
                        let title = crate::chapter_titles::original_title(row);
                        let content = row["content"].as_str().unwrap_or("").trim();
                        if content.is_empty() {
                            continue;
                        }
                        let remaining = budget.after_seq_total.saturating_sub(seq_used);
                        let per_budget = remaining.min(budget.after_seq_per);
                        if per_budget < 120 {
                            break;
                        }
                        let body = excerpt(content, &query_focus, per_budget);
                        let block = format!("### 第 {} 章 · {title}\n{body}", i + 1);
                        seq_used += block.encode_utf16().count() + 2;
                        seq_blocks.push(block);
                    }
                }
                if !seq_blocks.is_empty() {
                    ref_parts.push(format!(
                        "【按顺序节选的后续原著原文（第 {}–{} 章）】\n{}",
                        win_start + 1,
                        win_end + 1,
                        seq_blocks.join("\n\n")
                    ));
                }
                if !ref_parts.is_empty() {
                    blocks.push(format!(
                        "【起点之后的原著主线（当前对照：第 {}–{} 章；请尽量沿用此主线骨架与时间线，仅在与创作要求冲突处微调或在间隙穿插原创）】\n{}",
                        win_start + 1,
                        win_end + 1,
                        ref_parts.join("\n\n")
                    ));
                }
            }
        } else if budget.after_free_total > 0 {
            let after_excerpts = select_chapter_excerpts(
                after_chapters,
                &query_focus,
                2,
                budget.after_free_total / 2,
                budget.after_free_total,
            );
            if !after_excerpts.is_empty() {
                ref_parts.push(after_excerpts.join("\n\n"));
            }
            if !ref_parts.is_empty() {
                blocks.push(format!(
                    "【起点之后的原著（仅供参考，不是已发生事实，可被创作要求修改）】\n{}",
                    ref_parts.join("\n\n")
                ));
            }
        }
    }

    let total_scoped_memories = fact_pool.len() + creation_pool.len();
    let included = fact_included + creation_included;
    if total_scoped_memories > included {
        blocks.push(format!(
            "（注：按当前任务相关性选取记忆，另有 {} 条未纳入；检查结果仅覆盖提供的上下文。）",
            total_scoped_memories - included
        ));
    }

    let mut memories = fact_memories;
    memories.extend(creation_memories);
    let sample_source = if !fact_text.is_empty() {
        &fact_text
    } else {
        &creation_text
    };
    let total_chars = blocks
        .iter()
        .map(|block| block.encode_utf16().count())
        .sum::<usize>()
        + blocks.len().saturating_sub(1) * 2;
    Ok(Context {
        text: blocks.join("\n\n"),
        total_chars,
        memory_count: included,
        chapter_count: chapters.len(),
        before_chapter_count: before_chapters.len(),
        is_middle_start,
        memory_sample: sample_source.chars().take(400).collect(),
        memories,
    })
}

// 双字片段兼顾中文人名、术语和没有空格的正文；去重后避免重复措辞放大权重。
fn terms(text: &str) -> HashSet<String> {
    let chars: Vec<char> = text.to_lowercase().chars().collect();
    chars
        .windows(2)
        .filter(|pair| pair.iter().all(|ch| ch.is_alphanumeric()))
        .map(|pair| pair.iter().collect())
        .collect()
}
fn relevance(text: &str, focus: &HashSet<String>) -> usize {
    terms(text).intersection(focus).count()
}

#[derive(Clone, Debug)]
pub struct TargetedChapter {
    pub chapter_id: String,
    pub ordinal: usize,
    pub title: String,
    pub excerpt: String,
    pub chars: usize,
}

/// 按检索目标从原著章节中选出最相关的章节并按预算节选，不发送整本小说。
pub fn retrieve_targeted_chapters(
    chapters: &[Value],
    query_text: &str,
    max_chapters: usize,
    per_chapter_budget: usize,
    total_budget: usize,
) -> Vec<TargetedChapter> {
    let query = terms(query_text);
    if query.is_empty() || chapters.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(usize, usize)> = chapters
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            let title = row["rawTitle"].as_str().unwrap_or("");
            let content = row["content"].as_str().unwrap_or("");
            let score = relevance(title, &query) * 10 + relevance(content, &query);
            (score > 0).then_some((i, score))
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored.truncate(max_chapters.max(1));
    scored.sort_by_key(|(i, _)| *i);

    let mut result = Vec::new();
    let mut used = 0usize;
    for (i, _) in scored {
        let remaining = total_budget.saturating_sub(used);
        if remaining < 200 {
            break;
        }
        let row = &chapters[i];
        let Some(chapter_id) = row["id"].as_str() else {
            continue;
        };
        let title = crate::chapter_titles::original_title(row);
        let ordinal = row["ordinal"].as_u64().map(|n| n as usize).unwrap_or(i + 1);
        let budget = remaining.min(per_chapter_budget);
        let body = excerpt(row["content"].as_str().unwrap_or(""), query_text, budget);
        if body.trim().is_empty() {
            continue;
        }
        let chars = body.encode_utf16().count();
        used += chars;
        result.push(TargetedChapter {
            chapter_id: chapter_id.to_string(),
            ordinal,
            title,
            excerpt: body,
            chars,
        });
    }
    result
}

/// 在容量受限时保留相关原文片段，省略处明确标记，不生成或改写事实。
pub fn excerpt(text: &str, focus: &str, budget: usize) -> String {
    if text.encode_utf16().count() <= budget {
        return text.to_string();
    }
    if budget < 30 {
        return String::new();
    }
    let focus = terms(focus);
    let chars: Vec<char> = text.chars().collect();
    let chunks: Vec<String> = chars
        .chunks(160)
        .map(|chunk| chunk.iter().collect())
        .collect();
    let mut order: Vec<usize> = (0..chunks.len()).collect();
    order.sort_by_cached_key(|&i| std::cmp::Reverse(relevance(&chunks[i], &focus)));
    let mut selected = Vec::new();
    let mut used = 20;
    for index in order {
        let len = chunks[index].encode_utf16().count() + 10;
        if used + len <= budget {
            selected.push(index);
            used += len;
        }
    }
    if selected.is_empty() {
        let mut result = String::new();
        for ch in text.chars() {
            if result.encode_utf16().count() + ch.len_utf16() + 10 > budget {
                break;
            }
            result.push(ch);
        }
        return format!("{result}（节选）");
    }
    selected.sort_unstable();
    format!(
        "（节选）{}",
        selected
            .iter()
            .map(|&i| chunks[i].as_str())
            .collect::<Vec<_>>()
            .join("\n（略）\n")
    )
}

fn select_memories(all: &[Value], focus: &str, budget: usize) -> Vec<Value> {
    rank_memories(all, focus, budget, 2400, false)
}

fn rank_memories(
    all: &[Value],
    focus: &str,
    budget: usize,
    item_budget: usize,
    include_unmatched: bool,
) -> Vec<Value> {
    let query = terms(focus);
    let score = |row: &Value| {
        let title = format!(
            "{} {}",
            row["title"].as_str().unwrap_or(""),
            row["key"].as_str().unwrap_or("")
        );
        let baseline = match row["category"].as_str().unwrap_or("") {
            "summary" | "style" => 16,
            "thread" if row["status"] != "resolved" => 8,
            _ => 0,
        };
        relevance(&title, &query) * 20
            + relevance(row["content"].as_str().unwrap_or(""), &query).min(80)
            + baseline
    };
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_cached_key(|&i| std::cmp::Reverse(score(&all[i])));
    let mut selected = Vec::new();
    let mut used = 0;
    // 基础概要及文风各保留一条，其余容量按任务相关性分配。
    let mut reserved = Vec::new();
    for category in ["summary", "style"] {
        if let Some(&i) = order.iter().find(|&&i| all[i]["category"] == category) {
            reserved.push(i);
        }
    }
    let mut seen = HashSet::new();
    for i in reserved.into_iter().chain(order) {
        if !seen.insert(i) {
            continue;
        }
        let category = all[i]["category"].as_str().unwrap_or("");
        if !include_unmatched && !query.is_empty() && !matches!(category, "summary" | "style") {
            let title = format!(
                "{} {}",
                all[i]["title"].as_str().unwrap_or(""),
                all[i]["key"].as_str().unwrap_or("")
            );
            if relevance(&title, &query) == 0
                && relevance(all[i]["content"].as_str().unwrap_or(""), &query) == 0
            {
                continue;
            }
        }
        let mut row = all[i].clone();
        let overhead = row["title"].as_str().unwrap_or("").encode_utf16().count()
            + row["key"].as_str().unwrap_or("").encode_utf16().count()
            + 80;
        let remaining = budget.saturating_sub(used + overhead);
        if remaining < 200 {
            continue;
        }
        let content = excerpt(
            row["content"].as_str().unwrap_or(""),
            focus,
            remaining.min(item_budget),
        );
        used += overhead + content.encode_utf16().count();
        row["content"] = json!(content);
        selected.push(row);
    }
    selected
}

const CORE_MEMORY_CATEGORIES: &[&str] = &[
    "character",
    "story-bible",
    "glossary",
    "timeline",
    "thread",
    "style",
];
pub const DRAFT_WINDOW_CHAR_LIMIT: usize = 12_000;

pub const fn draft_context_char_budget(core_memory_first: bool) -> usize {
    if core_memory_first {
        DRAFT_WINDOW_CHAR_LIMIT
    } else {
        35_000
    }
}

fn draft_window_memories(
    db: &Connection,
    project_id: &str,
    plan_id: &str,
    chapters: &[Value],
    start: Option<usize>,
) -> Result<Vec<Value>> {
    let chapter_order = chapters
        .iter()
        .enumerate()
        .filter_map(|(i, row)| Some((row["id"].as_str()?.to_string(), i)))
        .collect();
    let all = query(
        db,
        "SELECT * FROM MemoryEntry WHERE projectId=? AND category IN ('character','story-bible','glossary','timeline','thread','style','summary') AND (layer='original' OR (layer='creation' AND planId=?)) ORDER BY updatedAt DESC,id",
        &[json!(project_id), json!(plan_id)],
    )?;
    let by_id = all
        .iter()
        .filter_map(|row| Some((row["id"].as_str()?, row)))
        .collect();
    let at_project_end = start.is_none_or(|pos| pos + 1 == chapters.len());
    let visible = |row: &Value| {
        let sources = source_chapters(row);
        // Handwritten/imported settings and style guides can have no narrative source chapters.
        at_project_end
            || row["category"] == "style"
            || (row["isUserEdited"] == true && sources.is_empty())
            || start.is_some_and(|pos| is_within_start(&sources, &chapter_order, pos))
    };
    Ok(all
        .iter()
        .filter(|row| row["isCurrent"] == true)
        .filter_map(|row| {
            if row["layer"] == "creation" {
                Some(row)
            } else {
                original_versions(row, &by_id)
                    .take(100)
                    .find(|row| visible(row))
            }
        })
        .cloned()
        .collect())
}

/// Compact drafting context. When it is unavailable, callers can use the original-source path.
pub fn build_draft_window(
    db: &Connection,
    project_id: &str,
    plan_id: &str,
    index: i64,
    outline: &Value,
    scope: &CreationScope,
    focus: &str,
    core_memory_first: bool,
) -> Result<Option<String>> {
    if !core_memory_first {
        return Ok(None);
    }
    let chapters = query(
        db,
        "SELECT id,normalizedIndex FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(project_id)],
    )?;
    let start = start_position(&chapters, scope);
    let memories = draft_window_memories(db, project_id, plan_id, &chapters, start)?;
    if !memories.iter().any(|row| {
        row["category"]
            .as_str()
            .is_some_and(|category| CORE_MEMORY_CATEGORIES.contains(&category))
            && row["content"]
                .as_str()
                .is_some_and(|content| !content.trim().is_empty())
    }) {
        return Ok(None);
    }
    let guidance = CreationGuidance::load(db, project_id, Some(plan_id))?;
    let source_query = guidance.source_query();
    let focus = format!("{source_query}\n{focus}");
    let focus = focus.as_str();
    let creation = guidance.prompt_with_legacy_budget(
        &scope.requirement, draft_context_char_budget(true) / 3,
    );
    let requirement_block = if creation.is_empty() {
        String::new()
    } else {
        format!("{creation}\n\n")
    };
    let background_budget = draft_context_char_budget(true)
        .saturating_sub(requirement_block.encode_utf16().count())
        .max(draft_context_char_budget(true) * 2 / 3);
    let scaled = |normal: usize| normal * background_budget.min(10_650) / 10_650;
    let mut blocks = Vec::new();
    let collect = |category: &str| -> Vec<Value> {
        memories
            .iter()
            .filter(|row| row["category"] == category)
            .cloned()
            .collect()
    };
    let mut styles = collect("style");
    styles.sort_by_key(|row| row["layer"] != "creation");
    let styles = rank_memories(&styles, focus, scaled(1050), 950, true);
    if !styles.is_empty() {
        blocks.push(format!("【文风指南】\n{}", format_memories(&styles).0));
    }
    let summaries = collect("summary");
    let mut arc_summaries = summaries
        .iter()
        .filter_map(|row| {
            let round: u64 = row["key"].as_str()?.strip_prefix("arc:")?.parse().ok()?;
            (row["layer"] == "creation").then_some((round, row))
        })
        .collect::<Vec<_>>();
    arc_summaries.sort_by_key(|(round, _)| std::cmp::Reverse(*round));
    let summaries = arc_summaries
        .into_iter()
        .take(3)
        .map(|(_, row)| row)
        .chain(summaries.iter().find(|row| row["layer"] == "original"))
        .map(|row| {
            format!(
                "- {}：{}",
                truncate_utf16(row["title"].as_str().unwrap_or("概要"), 65),
                excerpt(row["content"].as_str().unwrap_or(""), focus, scaled(275))
            )
        })
        .collect::<Vec<_>>();
    if !summaries.is_empty() {
        blocks.push(format!(
            "【故事概要与最近卷摘要】\n{}",
            summaries.join("\n")
        ));
    }
    let facts = memories
        .into_iter()
        .filter(|row| !matches!(row["category"].as_str(), Some("style" | "summary")))
        .collect::<Vec<_>>();
    let facts = rank_memories(&facts, focus, scaled(2800), 700, true);
    if !facts.is_empty() {
        let (creation, original): (Vec<_>, Vec<_>) = facts
            .into_iter()
            .partition(|row| row["layer"] == "creation");
        if !original.is_empty() {
            blocks.push(format!(
                "【原著核心记忆】\n{}",
                format_memories(&original).0
            ));
        }
        if !creation.is_empty() {
            blocks.push(format!(
                "【本方向核心记忆】\n{}",
                format_memories(&creation).0
            ));
        }
    }
    if !source_query.is_empty() {
        let originals = query(db, "SELECT id,rawTitle,normalizedIndex,content FROM Chapter WHERE projectId=? ORDER BY sortOrder", &[json!(project_id)])?;
        let excerpts = select_chapter_excerpts(&originals, &source_query, 2, scaled(900), scaled(1800));
        if !excerpts.is_empty() {
            blocks.push(format!("【原著参照片段】\n{}", excerpts.join("\n\n")));
        }
    }
    let prior = query(
        db,
        "SELECT \"index\", title, content FROM DraftChapter WHERE projectId=? AND planId=? AND \"index\"<? ORDER BY \"index\" DESC LIMIT 2",
        &[json!(project_id), json!(plan_id), json!(index)],
    )?;
    let first_number = crate::chapter_titles::plan_first(db, plan_id)?;
    let mut texts = prior
        .iter()
        .enumerate()
        .map(|(offset, row)| {
            let number = first_number + row["index"].as_i64().unwrap_or(1) - 1;
            let title = crate::chapter_titles::display_title(&row["title"]);
            let title = truncate_utf16(&title, 100);
            let content = history_excerpt(
                row["content"].as_str().unwrap_or(""),
                focus,
                scaled(if offset == 0 { 2200 } else { 1400 }),
                offset == 0,
            );
            format!("第 {number} 章《{title}》\n{content}")
        })
        .collect::<Vec<_>>();
    if prior.len() < 2 {
        if let Some(start) = start {
            let limit = scaled(if prior.is_empty() { 1800 } else { 1000 });
            let original = one(db,
                "SELECT rawTitle,substr(content,-?) AS content FROM Chapter WHERE id=? AND projectId=?",
                &[json!(limit), chapters[start]["id"].clone(), json!(project_id)])?;
            let content = original["content"].as_str().unwrap_or("");
            let title = crate::chapter_titles::display_title(&original["rawTitle"]);
            let title = truncate_utf16(&title, 100);
            let start = content
                .char_indices()
                .rev()
                .scan(0, |used, (offset, ch)| {
                    *used += ch.len_utf16();
                    (*used <= limit).then_some(offset)
                })
                .last()
                .unwrap_or(content.len());
            let content = &content[start..];
            texts.push(format!("续写起点《{title}》结尾节选\n{content}"));
        }
    }
    if !texts.is_empty() {
        texts.reverse();
        blocks.push(format!("【最近正文】\n{}", texts.join("\n\n")));
    }
    let number = first_number + index - 1;
    let outline = format!(
        "【本章章纲（第 {number} 章）】\n{}",
        excerpt(&outline.to_string(), focus, scaled(1300))
    );
    let background = blocks.join("\n\n");
    let limit = background_budget.saturating_sub(2 + outline.encode_utf16().count());
    Ok(Some(format!(
        "{requirement_block}{}\n\n{outline}",
        truncate_utf16(&background, limit)
    )))
}

fn truncate_utf16(text: &str, limit: usize) -> &str {
    let mut used = 0;
    for (offset, ch) in text.char_indices() {
        used += ch.len_utf16();
        if used > limit {
            return &text[..offset];
        }
    }
    text
}

pub struct DraftContext {
    pub text: String,
    pub drafts: Vec<Value>,
}

/// 只读取同项目、同方向的正文。写作时只允许前章；检查时可核对其他章节。
pub fn draft_history(
    db: &Connection,
    project: &str,
    plan: &str,
    index: i64,
    check: bool,
    focus: &str,
) -> Result<DraftContext> {
    draft_history_with_budget(db, project, plan, index, check, focus, 16000)
}

pub fn draft_history_with_budget(
    db: &Connection,
    project: &str,
    plan: &str,
    index: i64,
    check: bool,
    focus: &str,
    total_budget: usize,
) -> Result<DraftContext> {
    let drafts = query(db, "SELECT id,\"index\",title,content,version FROM DraftChapter WHERE projectId=? AND planId=? AND \"index\"!=? AND (? OR \"index\"<?) ORDER BY \"index\"",
        &[json!(project),json!(plan),json!(index),json!(check),json!(index)])?;
    if drafts.is_empty() || total_budget == 0 {
        return Ok(DraftContext {
            text: String::new(),
            drafts,
        });
    }
    let first_number = crate::chapter_titles::plan_first(db, plan)?;
    // 当同方向章数较多且总预算较紧时，优先保留相邻章与相关性最高的章节，避免每章只剩一两百字碎片。
    let max_chapters = (total_budget / 450).max(2);
    let selected_indices: Vec<usize> = if drafts.len() <= max_chapters {
        (0..drafts.len()).collect()
    } else {
        let query = terms(focus);
        let mut chosen = HashSet::new();
        for (i, row) in drafts.iter().enumerate() {
            let row_idx = row["index"].as_i64().unwrap_or(0);
            if (row_idx - index).abs() <= 1 {
                chosen.insert(i);
            }
        }
        let mut scored: Vec<(usize, usize)> = drafts
            .iter()
            .enumerate()
            .filter(|(i, _)| !chosen.contains(i))
            .map(|(i, row)| {
                let score = relevance(row["title"].as_str().unwrap_or(""), &query) * 6
                    + relevance(row["content"].as_str().unwrap_or(""), &query);
                (i, score)
            })
            .collect();
        scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
        for (i, _) in scored {
            if chosen.len() >= max_chapters {
                break;
            }
            chosen.insert(i);
        }
        let mut list: Vec<usize> = chosen.into_iter().collect();
        list.sort_unstable();
        list
    };
    let immediate_budget = (total_budget / 3).clamp(1500, 4000);
    let shared_budget = if !check && selected_indices.len() > 1 {
        total_budget.saturating_sub(immediate_budget) / (selected_indices.len() - 1)
    } else {
        total_budget / selected_indices.len().max(1)
    };
    let last_draft_pos = drafts.len().saturating_sub(1);
    let blocks = selected_indices
        .iter()
        .map(|&i| {
            let row = &drafts[i];
            let immediate = !check && i == last_draft_pos;
            let budget = if immediate && selected_indices.len() > 1 {
                immediate_budget
            } else {
                shared_budget.min(4000)
            };
            format!(
                "[D{}] 第 {} 章《{}》\n{}",
                i + 1,
                first_number + row["index"].as_i64().unwrap_or(1) - 1,
                crate::chapter_titles::display_title(&row["title"]),
                history_excerpt(
                    row["content"].as_str().unwrap_or(""),
                    focus,
                    budget,
                    immediate
                )
            )
        })
        .collect::<Vec<_>>();
    Ok(DraftContext {
        text: blocks.join("\n\n"),
        drafts,
    })
}

fn history_excerpt(text: &str, focus: &str, budget: usize, keep_ending: bool) -> String {
    if !keep_ending || text.encode_utf16().count() <= budget {
        return excerpt(text, focus, budget);
    }
    let mut tail = Vec::new();
    let mut used = 0;
    for ch in text.chars().rev() {
        if used + ch.len_utf16() > 1200.min(budget / 2) {
            break;
        }
        used += ch.len_utf16();
        tail.push(ch);
    }
    format!(
        "{}\n【本章结尾】\n{}",
        excerpt(text, focus, budget.saturating_sub(used + 20)),
        tail.into_iter().rev().collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_window_bounds_memory_and_only_includes_latest_prior_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::database::open(dir.path()).unwrap();
        db.execute_batch(
            "INSERT INTO NovelProject(id,name,updatedAt) VALUES('n','测试',0);
             INSERT INTO ContinuationPlan(id,projectId,direction,summary,creationRequirement,updatedAt)
                VALUES('p','n','归来','FUTURE_BLUEPRINT','必须保留人物动机',0);
             INSERT INTO NativePlanNumbering VALUES('p',10);
             INSERT INTO MemoryEntry(id,projectId,category,content,updatedAt)
                VALUES('style','n','style','语言简洁明快',0);
             INSERT INTO MemoryEntry(id,projectId,category,key,content,layer,planId,updatedAt)
                VALUES('arc','n','summary','arc:1','卷摘要证据','creation','p',0);
             INSERT INTO MemoryEntry(id,projectId,category,content,layer,planId,updatedAt)
                VALUES('other','n','character','OTHER_PLAN_X','creation','other-plan',0);
             INSERT INTO DraftChapter(id,projectId,planId,\"index\",content,updatedAt) VALUES
                ('a','n','p',1,'OLDER_DRAFT_X',0),('b','n','p',2,'PRIOR_TWO',0),
                ('c','n','p',3,'PRIOR_ONE',0),('d','n','p',5,'AFTER_DRAFT_X',0);",
        ).unwrap();
        for index in 0..8 {
            db.execute(
                "INSERT INTO MemoryEntry(id,projectId,category,content,updatedAt) VALUES(?, 'n', 'character', ?, ?)",
                rusqlite::params![format!("fact-{index}"), "人物核心状态😀".repeat(800), index],
            ).unwrap();
        }
        let scope = CreationScope::from_plan(&db, "n", "p").unwrap();
        let outline = json!({"title":"本章走向","beats":["人物归来"]});
        let build = |enabled| {
            build_draft_window(&db, "n", "p", 4, &outline, &scope, "人物走向", enabled).unwrap()
        };
        assert!(build(false).is_none());
        let window = build(true).unwrap();
        assert!(window.encode_utf16().count() <= DRAFT_WINDOW_CHAR_LIMIT);
        for expected in [
            "必须保留人物动机",
            "FUTURE_BLUEPRINT",
            "语言简洁明快",
            "卷摘要证据",
            "人物核心状态",
            "PRIOR_ONE",
            "PRIOR_TWO",
            "本章走向",
        ] {
            assert!(window.contains(expected), "missing {expected}");
        }
        for excluded in [
            "OTHER_PLAN_X",
            "OLDER_DRAFT_X",
            "AFTER_DRAFT_X",
        ] {
            assert!(!window.contains(excluded), "unexpected {excluded}");
        }
    }

    #[test]
    fn legacy_prompt_is_bounded_and_omitted_after_migration() {
        let mut guidance = CreationGuidance {
            requirements: json!([{"kind":"redline","strength":"hard","content":"结构化红线"}]),
            directions: json!([]),
            progress: json!({"roughTrajectory":"旧蓝图独有","completedNodes":[],"pendingGoals":[]}),
            summary: "旧蓝图独有".into(),
            legacy_migrated: false,
        };
        let requirement = "旧红线独有😀".repeat(5000);
        let prompt = guidance.prompt_with_legacy_budget(&requirement, draft_context_char_budget(true) / 3);
        assert!(prompt.contains("旧蓝图独有"));
        assert!(prompt.contains("旧红线独有"));
        assert!(prompt.contains('…'));
        assert!(prompt.encode_utf16().count() < draft_context_char_budget(true) / 3);
        guidance.legacy_migrated = true;
        let prompt = guidance.prompt(&requirement);
        assert!(prompt.contains("结构化红线"));
        for hidden in ["补充说明（兼容原文）", "旧蓝图独有", "旧红线独有"] {
            assert!(!prompt.contains(hidden));
        }
    }

    #[test]
    fn immediate_previous_chapter_keeps_ending_and_relevant_earlier_passage() {
        let text = format!(
            "玄铁令只能由掌门开启。{}此刻林舟站在门外。😀",
            "沿途风景。".repeat(2000)
        );
        let result = history_excerpt(&text, "玄铁令掌门", 4000, true);
        assert!(result.contains("玄铁令只能由掌门开启"));
        assert!(result.ends_with("此刻林舟站在门外。😀"));
        assert!(result.encode_utf16().count() <= 4000);
    }

    #[test]
    fn related_old_facts_survive_unrelated_memory_overflow() {
        let mut rows = (0..30).map(|i| json!({"id":format!("new-{i}"),"category":"summary","title":format!("无关概要{i}"),"content":"山谷里的日常。".repeat(400),"status":"inferred"})).collect::<Vec<_>>();
        rows.push(json!({"id":"old","category":"glossary","key":"玄铁令","title":"玄铁令","content":"玄铁令只能由掌门开启。","status":"confirmed"}));
        rows.push(json!({"id":"style","category":"style","title":"文风","content":"简练克制。","status":"confirmed"}));
        let selected = select_memories(&rows, "林舟拿着玄铁令寻找掌门", 12000);
        assert!(selected.iter().any(|row| row["id"] == "old"));
        assert!(selected.iter().any(|row| row["id"] == "style"));
        assert!(selected.len() < rows.len());
        assert!(
            selected
                .iter()
                .map(|row| row["content"].as_str().unwrap().encode_utf16().count())
                .sum::<usize>()
                <= 12000
        );
        assert_eq!(
            rows[0]["content"],
            "山谷里的日常。".repeat(400),
            "检索不能改写数据库条目"
        );
    }

    #[test]
    fn oversized_entry_does_not_hide_later_facts() {
        let rows = vec![
            json!({"id":"large","category":"character","title":"林舟","content":"林舟路过山谷。".repeat(3000)}),
            json!({"id":"small","category":"story-bible","title":"山谷","content":"山谷不允许生火。"}),
        ];
        let selected = select_memories(&rows, "林舟进入山谷", 4000);
        assert_eq!(selected.len(), 2);
        assert!(selected[0]["content"].as_str().unwrap().contains("节选"));
    }

    #[test]
    fn excerpt_recalls_relevant_middle_and_respects_utf16_budget() {
        let text = format!(
            "{}\n玄铁令只能由掌门开启。😀\n{}",
            "清晨山路寂静。".repeat(200),
            "山间晚风渐起。".repeat(200)
        );
        let result = excerpt(&text, "玄铁令掌门", 450);
        assert!(result.contains("玄铁令只能由掌门开启"));
        assert!(result.encode_utf16().count() <= 450);
        assert_eq!(excerpt("完整短文😀", "", 20), "完整短文😀");
    }
}
