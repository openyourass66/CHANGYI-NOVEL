use crate::database::Result;
use serde_json::Value;

fn text(row: &Value, name: &str, min: usize, max: usize, required: bool) -> Result<()> {
    if !required && row.get(name).is_none() {
        return Ok(());
    }
    let value = row[name]
        .as_str()
        .ok_or_else(|| format!("{name} 必须是字符串"))?
        .trim();
    if !(min..=max).contains(&value.encode_utf16().count()) {
        return Err(format!("{name} 长度须为 {min}–{max}"));
    }
    Ok(())
}
fn rows<'a>(
    row: &'a Value,
    name: &str,
    min: usize,
    max: usize,
    required: bool,
) -> Result<&'a [Value]> {
    if !required && row.get(name).is_none() {
        return Ok(&[]);
    }
    let values = row[name]
        .as_array()
        .ok_or_else(|| format!("{name} 必须是数组"))?;
    if !(min..=max).contains(&values.len()) {
        return Err(format!("{name} 数量须为 {min}–{max}"));
    }
    Ok(values)
}
fn strings(row: &Value, name: &str, max: usize, len: usize) -> Result<()> {
    for value in rows(row, name, 0, max, false)? {
        let value = value
            .as_str()
            .ok_or_else(|| format!("{name} 条目必须是字符串"))?
            .trim();
        if value.is_empty() || value.encode_utf16().count() > len {
            return Err(format!("{name} 条目长度无效"));
        }
    }
    Ok(())
}
fn choice(row: &Value, name: &str, values: &[&str], required: bool) -> Result<()> {
    if !required && row.get(name).is_none() {
        return Ok(());
    }
    if !row[name]
        .as_str()
        .is_some_and(|value| values.contains(&value))
    {
        return Err(format!("{name} 取值无效"));
    }
    Ok(())
}
pub const DRAFT_HARD_MIN_CHARS: usize = 800;

pub fn validate_draft(content: &str) -> Result<()> {
    let count = content.chars().filter(|ch| !ch.is_whitespace()).count();
    if count < DRAFT_HARD_MIN_CHARS {
        return Err(format!(
            "正文为 {count} 字，须不少于 {DRAFT_HARD_MIN_CHARS} 字（不含空白）；请重新输出完整正文"
        ));
    }
    Ok(())
}

pub fn validate(task: &str, value: &Value) -> Result<()> {
    if !value.is_object() {
        return Err("输出必须是 JSON 对象".into());
    }
    match task {
        "chapter-extract" => {
            let note = &value["chapterNote"];
            text(note, "summary", 1, 2000, true)?;
            text(note, "excerpt", 1, 300, true)?;
            for row in rows(value, "events", 0, 40, false)? {
                text(row, "description", 1, 600, true)?;
                text(row, "excerpt", 1, 300, true)?;
            }
            timeline(value, 6, true)?;
            for row in rows(value, "characters", 0, 40, false)? {
                text(row, "name", 1, 80, true)?;
                text(row, "state", 0, 600, false)?;
                text(row, "excerpt", 1, 300, true)?;
                for item in rows(row, "knowledge", 0, 20, false)? {
                    text(item, "infoItem", 1, 300, true)?;
                    text(item, "excerpt", 1, 300, true)?;
                    choice(item, "relation", &["known", "misbelieved", "unknown"], true)?;
                }
            }
            for (field, name, detail) in [
                ("settings", "name", "detail"),
                ("threads", "title", "detail"),
                ("glossary", "term", "definition"),
            ] {
                for row in rows(value, field, 0, 40, false)? {
                    text(row, name, 1, 120, true)?;
                    text(row, detail, 1, 1200, true)?;
                    text(row, "excerpt", 1, 300, true)?;
                    if field == "threads" {
                        choice(
                            row,
                            "state",
                            &["open", "advanced", "resolved", "uncertain"],
                            false,
                        )?;
                    }
                }
            }
        }
        "targeted-understanding" => {
            for item in rows(value, "items", 0, 30, true)? {
                choice(
                    item,
                    "category",
                    &[
                        "character",
                        "story-bible",
                        "timeline",
                        "thread",
                        "glossary",
                        "summary",
                    ],
                    true,
                )?;
                text(item, "key", 1, 120, false)?;
                text(item, "title", 1, 200, true)?;
                text(item, "content", 1, 2000, true)?;
                choice(
                    item,
                    "status",
                    &[
                        "confirmed",
                        "inferred",
                        "unknown",
                        "open",
                        "advanced",
                        "resolved",
                        "uncertain",
                    ],
                    false,
                )?;
                text(item, "chapterId", 1, 120, false)?;
                text(item, "excerpt", 0, 300, false)?;
            }
        }
        "chapter-extract-v2" => {
            let chapters = rows(value, "chapters", 1, 8, true)?;
            for item in chapters {
                text(item, "summary", 1, 600, true)?;
                text(item, "excerpt", 1, 250, true)?;
                timeline(item, 4, true)?;
                for row in rows(item, "characters", 0, 8, false)? {
                    text(row, "name", 1, 60, true)?;
                    text(row, "state", 0, 250, false)?;
                    for knowledge in rows(row, "knowledge", 0, 5, false)? {
                        text(knowledge, "infoItem", 1, 120, true)?;
                        choice(
                            knowledge,
                            "relation",
                            &["known", "misbelieved", "unknown"],
                            true,
                        )?;
                    }
                }
                for (field, name, detail, name_max, detail_max, max) in [
                    ("settings", "name", "detail", 60, 200, 4),
                    ("threads", "title", "detail", 60, 200, 4),
                    ("glossary", "term", "definition", 60, 150, 2),
                ] {
                    for row in rows(item, field, 0, max, false)? {
                        text(row, name, 1, name_max, true)?;
                        text(row, detail, 1, detail_max, true)?;
                        if field == "threads" {
                            choice(
                                row,
                                "state",
                                &["open", "advanced", "resolved", "uncertain"],
                                false,
                            )?;
                        }
                    }
                }
            }
        }
        "book-synthesis" => {
            text(value, "overview", 1, 2000, true)?;
            text(value, "endingState", 1, 2000, true)?;
            timeline(value, 20, false)?;
            for row in rows(value, "unresolved", 0, 40, false)? {
                text(row, "title", 1, 120, true)?;
                text(row, "detail", 1, 1200, true)?;
            }
            for name in ["constraints", "choices", "ambiguities"] {
                strings(value, name, 40, 600)?;
            }
        }
        "style-sample" => {
            text(value, "guide", 1, 2000, true)?;
        }
        "direction" => {
            for row in rows(value, "candidates", 1, 4, true)? {
                text(row, "direction", 1, 300, true)?;
                text(row, "summary", 1, 1500, true)?;
                strings(row, "relatedThreads", 20, 120)?;
            }
        }
        "outline" => {
            choice(value, "arcStatus", &["continuing", "concluding"], false)?;
            for row in rows(value, "chapters", 0, 30, true)? {
                text(row, "title", 1, 120, true)?;
                text(row, "summary", 1, 1200, true)?;
                strings(row, "beats", 20, 300)?;
                strings(row, "relatedThreads", 20, 120)?;
                choice(
                    row,
                    "sourceRelation",
                    &["follow", "adapt", "original"],
                    false,
                )?;
                text(row, "originalChapterRef", 0, 120, false)?;
            }
            text(value, "notes", 0, 1000, false)?;
            strings(value, "conflicts", 10, 1000)?;
        }
        "draft" => {
            text(value, "title", 1, 120, true)?;
            text(value, "content", 1, 200000, true)?;
            validate_draft(value["content"].as_str().unwrap_or(""))?;
        }
        "continuity-fix" => {
            text(value, "title", 0, 120, false)?;
            text(value, "content", 100, 200000, true)?;
        }
        "continuity-check" | "full-arc-check" => {
            if task == "full-arc-check" {
                arc_goals(value, "missingGoals", true)?;
            }
            let issues = rows(value, "issues", 0, 24, true)?;
            if issues.len() > 12 && issues.iter().any(|row| row.get("draftRef").is_none()) {
                return Err("单章 issues 数量不得超过 12".into());
            }
            for row in issues {
                text(row, "draftRef", 1, 16, false)?;
                choice(
                    row,
                    "category",
                    &["时间", "因果", "设定", "人物认知", "视角", "顺序", "其他"],
                    true,
                )?;
                choice(row, "severity", &["info", "warning", "error"], true)?;
                text(row, "description", 1, 600, true)?;
                strings(row, "draftExcerpts", 4, 300)?;
                strings(row, "memoryRefs", 6, 16)?;
                for reference in rows(row, "draftRefs", 0, 6, false)? {
                    text(reference, "ref", 1, 16, true)?;
                    text(reference, "excerpt", 1, 300, true)?;
                }
            }
        }
        "draft-memory" => {
            if value.get("concluded").is_some_and(|value| !value.is_boolean()) {
                return Err("concluded 必须为布尔值".into());
            }
            arc_goals(value, "pendingGoals", value["concluded"] == true)?;
            text(value, "roughTrajectory", 1, 3000, false)?;
            for node in rows(value, "completedNodes", 0, 40, false)? {
                text(node, "title", 1, 300, true)?;
                text(node, "summary", 0, 1200, false)?;
                if rows(node, "chapterNumbers", 1, 10, true)?.iter()
                    .any(|number| !number.as_i64().is_some_and(|number| number > 0)) {
                    return Err("chapterNumbers 须为正整数章号".into());
                }
            }
            text(value, "summary", 1, 700, false)?;
            for row in rows(value, "items", 0, 20, true)? {
                choice(
                    row,
                    "category",
                    &[
                        "chapter-note",
                        "character",
                        "story-bible",
                        "timeline",
                        "thread",
                        "glossary",
                    ],
                    true,
                )?;
                text(row, "key", 0, 120, false)?;
                text(row, "title", 0, 120, false)?;
                text(row, "content", 1, 2000, true)?;
                choice(
                    row,
                    "state",
                    &["open", "advanced", "resolved", "uncertain"],
                    false,
                )?;
            }
        }
        _ => return Err("未知模型任务".into()),
    }
    Ok(())
}

fn arc_goals(value: &Value, field: &str, required: bool) -> Result<()> {
    for goal in rows(value, field, 0, 100, required)? {
        text(goal, "title", 1, 10000, true)?;
        text(goal, "kind", 1, 120, false)?;
        text(goal, "note", 0, 10000, false)?;
    }
    Ok(())
}

fn timeline(value: &Value, max: usize, cited: bool) -> Result<()> {
    for item in rows(value, "timeline", 0, max, false)? {
        text(item, "title", 1, 120, true)?;
        text(item, "detail", 1, 600, true)?;
        text(item, "excerpt", 1, 300, cited)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generated_drafts_enforce_min_length_without_whitespace_padding_or_upper_limit() {
        assert!(validate(
            "draft",
            &serde_json::json!({"title":"边界","content":"字".repeat(799)})
        )
        .is_err());
        for count in [800, 1650, 3500, 4216, 6000] {
            assert!(validate(
                "draft",
                &serde_json::json!({"title":"边界","content":"字".repeat(count)})
            )
            .is_ok());
        }
        assert!(validate_draft(&format!("{}{}", "字".repeat(100), " \n\t".repeat(2000))).is_err());
        assert!(
            validate_draft(&"😀".repeat(800)).is_ok(),
            "字符不能按 UTF-16 单位重复计数"
        );
    }

    #[test]
    fn timeline_and_arc_status_keep_legacy_model_outputs_valid() {
        let legacy = serde_json::json!({"chapters":[{"summary":"转折","excerpt":"原文"}]});
        assert!(validate("chapter-extract-v2", &legacy).is_ok());
        let mut enriched = legacy;
        enriched["chapters"][0]["timeline"] = serde_json::json!([
            {"title":"离开","detail":"查到证据后离开","excerpt":"原文"}
        ]);
        assert!(validate("chapter-extract-v2", &enriched).is_ok());
        let outline = serde_json::json!({"chapters":[],"conflicts":["冲突"]});
        assert!(validate("outline", &outline).is_ok());
        assert!(validate(
            "outline",
            &serde_json::json!({"chapters":[],"arcStatus":"unknown"})
        )
        .is_err());
    }
}
