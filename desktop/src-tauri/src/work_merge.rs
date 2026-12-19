use crate::database::{self, execute, id, now, one, query, Result};
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, path::Path};

struct MergePlan {
    project_id: String,
    project_name: String,
    previous: Option<Value>,
    legacy_chapters: Vec<Value>,
    chapters: Vec<Value>,
    first_number: i64,
    first_order: i64,
}

fn merge_plan(db: &Connection, work_id: &str) -> Result<MergePlan> {
    let work = one(
        db,
        "SELECT * FROM NativeWork WHERE id=? AND deletedAt IS NULL",
        &[json!(work_id)],
    )?;
    if crate::works::current_work(db, work_id)?.is_string() {
        return Err("这是旧版作品的历史快照，请从当前作品并入新增章节。".into());
    }
    if crate::works::is_branch_work(db, &work)? {
        return Err("该作品从中间章节起步，请合并为独立新项目。".into());
    }
    let project_id = work["sourceProjectId"]
        .as_str()
        .ok_or("原作已删除，无法并入。")?;
    let project = one(
        db,
        "SELECT name FROM NovelProject WHERE id=?",
        &[json!(project_id)],
    )?;
    let previous = query(
        db,
        "SELECT * FROM NativeWorkMerge WHERE workId=?",
        &[json!(work_id)],
    )?
    .into_iter()
    .next();
    if previous.as_ref().is_some_and(|row| row["projectId"] != project_id) {
        return Err("该作品已有其他项目的合并记录，请核对作品来源。".into());
    }
    let merged = previous
        .as_ref()
        .and_then(|row| row["chapterCount"].as_i64())
        .unwrap_or(0);
    let chapters = query(
        db,
        "SELECT * FROM NativeWorkChapter WHERE workId=? AND \"index\">? ORDER BY \"index\"",
        &[json!(work_id), json!(merged)],
    )?;
    let mut plan = MergePlan {
        project_id: project_id.to_owned(),
        project_name: project["name"].as_str().unwrap_or("").to_owned(),
        previous,
        chapters,
        legacy_chapters: Vec::new(),
        first_number: 0,
        first_order: 0,
    };
    if plan.chapters.is_empty() {
        if plan.previous.is_none() {
            return Err("作品没有可并入的正文。".into());
        }
        return Ok(plan);
    }
    if crate::automation::active(db, project_id)?
        || !query(db,"SELECT id FROM AnalysisRun WHERE projectId=? AND status IN ('pending','running') LIMIT 1", &[json!(project_id)])?.is_empty() {
        return Err("原作仍有任务运行中，请完成或停止任务后再并入。".into());
    }
    for (offset, chapter) in plan.chapters.iter().enumerate() {
        if chapter["index"].as_i64() != Some(merged + offset as i64 + 1) {
            return Err("作品有缺章，请补齐待并入的章节后再继续。".into());
        }
        if chapter["content"].as_str().unwrap_or("").trim().is_empty() {
            return Err("作品含空白章节，无法并入。".into());
        }
    }

    let original = query(
        db,
        "SELECT id,normalizedIndex,sortOrder FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(project_id)],
    )?;
    let last = crate::continuation::ending_number(&original);
    let first = crate::chapter_titles::work_first(db, work_id)?;
    if merged > 0 {
        let mut mapped = query(db,
            "SELECT chapterIndex,targetChapterId,chapterNumber FROM NativeWorkMergeChapter WHERE workId=? ORDER BY chapterIndex",
            &[json!(work_id)])?;
        if mapped.is_empty() {
            // Older versions recorded one merge. Its source document identifies the original target rows.
            mapped = query(db,
                "SELECT c.id AS targetChapterId,c.normalizedIndex AS chapterNumber FROM NativeWorkMerge m
                 JOIN SourceDocument s ON s.projectId=m.projectId AND s.importedAt=m.mergedAt
                 JOIN Chapter c ON c.sourceDocumentId=s.id AND c.projectId=m.projectId
                 WHERE m.workId=? AND s.storedPath LIKE '%/sources/merged-%' ORDER BY c.sortOrder",
                &[json!(work_id)])?;
            for (index, row) in mapped.iter_mut().enumerate() {
                row["chapterIndex"] = json!(index + 1);
            }
            plan.legacy_chapters = mapped.clone();
        }
        if mapped.len() as i64 != merged
            || mapped.iter().enumerate().any(|(index, row)| {
                row["chapterIndex"].as_u64() != Some(index as u64 + 1)
                    || row["chapterNumber"].as_i64() != Some(first + index as i64)
            })
        {
            return Err("无法核对旧的并入记录，请检查原文章节后再操作。".into());
        }
        if last != first + merged - 1
            || original.len() < mapped.len()
            || original[original.len() - mapped.len()..]
                .iter()
                .zip(&mapped)
                .any(|(target, row)| {
                    target["id"] != row["targetChapterId"]
                        || target["normalizedIndex"] != row["chapterNumber"]
                })
        {
            return Err("项目末章已变化，请核对已并入的章节，作品已保留。".into());
        }
        plan.first_number = last + 1;
    } else if work["continuationScope"].is_string() {
        if first != last + 1
            || original.last().map(|row| &row["id"])
                != work.get("startChapterId").filter(|id| !id.is_null())
        {
            return Err(format!("项目末章已变化，作品从第 {first} 章开始，当前应从第 {} 章续写。请核对正文后再处理，作品已保留。", last + 1));
        }
        plan.first_number = first;
    } else {
        plan.first_number = original
            .iter()
            .filter_map(|chapter| chapter["normalizedIndex"].as_i64())
            .max()
            .unwrap_or(0)
            + 1;
    }
    plan.first_order = original
        .iter()
        .filter_map(|chapter| chapter["sortOrder"].as_i64())
        .max()
        .unwrap_or(0)
        + 1;
    Ok(plan)
}

pub(crate) fn preview_merge(db: &Connection, work_id: &str) -> Result<Value> {
    let tx = db.unchecked_transaction().map_err(|e| e.to_string())?;
    let plan = merge_plan(&tx, work_id)?;
    let first = plan.chapters.first().map(|row| row["index"].clone());
    let last = plan.chapters.last().map(|row| row["index"].clone());
    let memory = if let (Some(first), Some(last)) = (&first, &last) {
        one(&tx, "SELECT COUNT(*) AS n FROM NativeWorkMemory WHERE workId=? AND chapterIndex BETWEEN ? AND ?",
            &[json!(work_id), first.clone(), last.clone()])?["n"].clone()
    } else {
        json!(0)
    };
    let count = plan.chapters.len();
    Ok(json!({
        "chapterCount": count, "memoryCount":memory, "firstIndex": first, "lastIndex": last,
        "firstNumber": (count > 0).then_some(plan.first_number),
        "lastNumber": (count > 0).then_some(plan.first_number + count as i64 - 1),
        "chapterIds":plan.chapters.iter().map(|row| &row["id"]).collect::<Vec<_>>(),
    }))
}

pub(crate) fn merge(
    db: &mut Connection,
    root: &Path,
    work_id: &str,
    body: &Value,
) -> Result<Value> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let plan = merge_plan(&tx, work_id)?;
    if plan.chapters.is_empty() {
        let count = plan
            .previous
            .as_ref()
            .map(|row| row["chapterCount"].clone());
        return Ok(json!({"merge":plan.previous,"mergedChapterCount":count,"alreadyMerged":true}));
    }
    if body.get("expectedRange").is_some() {
        let range = &body["expectedRange"];
        if range["firstIndex"] != plan.chapters[0]["index"]
            || range["lastIndex"] != plan.chapters.last().ok_or("待并入章节不存在。")?["index"]
            || range["firstNumber"] != plan.first_number
            || range["chapterIds"]
                != json!(plan
                    .chapters
                    .iter()
                    .map(|row| &row["id"])
                    .collect::<Vec<_>>())
        {
            return Err("待并入章节已变化，请重新预览后确认。".into());
        }
    }

    let project_id = &plan.project_id;
    let mut text = String::new();
    let mut offset = 0i64;
    let mut appended = Vec::new();
    for (index, chapter) in plan.chapters.iter().enumerate() {
        let number = plan.first_number + index as i64;
        let title = format!(
            "第{number}章 {}",
            crate::chapter_titles::display_title(&chapter["title"])
        );
        let heading = format!("{title}\n");
        text.push_str(&heading);
        offset += heading.encode_utf16().count() as i64;
        let start = offset;
        let content = chapter["content"].as_str().ok_or("作品正文无效。")?;
        text.push_str(content);
        offset += content.encode_utf16().count() as i64;
        appended.push((
            id(),
            chapter["index"].as_i64().ok_or("作品章序无效。")?,
            number,
            plan.first_order + index as i64,
            title,
            start,
            offset,
            content,
        ));
        text.push_str("\n\n");
        offset += 2;
    }
    if text.len() > 200 * 1024 * 1024 {
        return Err("本次并入的正文超过 200MB，请拆分后再操作。".into());
    }

    let source_id = id();
    let stored = format!("projects/{project_id}/sources/merged-{source_id}.txt");
    let absolute = database::safe_path(root, &stored)?;
    fs::create_dir_all(absolute.parent().ok_or("原作目录无效。")?).map_err(|e| e.to_string())?;
    if let Err(error) = fs::write(&absolute, text.as_bytes()) {
        let _ = fs::remove_file(&absolute);
        return Err(error.to_string());
    }
    let outcome = (|| -> Result<Value> {
        let at = now();
        if plan.previous.is_none() {
            crate::chapter_titles::save_work(&tx, work_id, plan.first_number)?;
        }
        for row in &plan.legacy_chapters {
            execute(&tx, "INSERT INTO NativeWorkMergeChapter(workId,chapterIndex,targetChapterId,chapterNumber) VALUES(?,?,?,?)",
                &[json!(work_id), row["chapterIndex"].clone(), row["targetChapterId"].clone(), row["chapterNumber"].clone()])?;
        }
        execute(&tx,"INSERT INTO SourceDocument(id,projectId,fileName,format,storedPath,contentHash,encoding,byteSize,importedAt) VALUES(?,?,?,'txt',?,?,'UTF-8',?,?)",
            &[json!(source_id),json!(project_id),json!(format!("{}（并入续写章节）.txt",plan.project_name)),json!(stored),
              json!(format!("{:x}",Sha256::digest(text.as_bytes()))),json!(text.len()),json!(at)])?;
        let mut mapped = HashMap::new();
        for (chapter_id, work_index, number, order, title, start, end, content) in &appended {
            execute(&tx,"INSERT INTO Chapter(id,projectId,sourceDocumentId,rawTitle,normalizedIndex,content,startOffset,endOffset,sortOrder,splitMethod,parseConfidence,flagsJson,analysisStatus,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,'manual',1,'[]','pending',?,?)",
                &[json!(chapter_id),json!(project_id),json!(source_id),json!(title),json!(number),json!(content),json!(start),json!(end),json!(order),json!(at),json!(at)])?;
            execute(&tx,"INSERT INTO NativeWorkMergeChapter(workId,chapterIndex,targetChapterId,chapterNumber) VALUES(?,?,?,?)",
                &[json!(work_id),json!(work_index),json!(chapter_id),json!(number)])?;
            mapped.insert(*work_index, chapter_id.as_str());
        }
        let (added, conflicts, skipped) = merge_memories(&tx, work_id, project_id, &mapped, at)?;
        execute(&tx,"INSERT INTO NativeWorkMerge(workId,projectId,mergedAt,chapterCount,memoryAdded,memoryConflicts,memorySkipped)
             VALUES(?,?,?,?,?,?,?) ON CONFLICT(workId) DO UPDATE SET mergedAt=excluded.mergedAt,
             chapterCount=chapterCount+excluded.chapterCount,memoryAdded=memoryAdded+excluded.memoryAdded,
             memoryConflicts=memoryConflicts+excluded.memoryConflicts,memorySkipped=memorySkipped+excluded.memorySkipped",
            &[json!(work_id),json!(project_id),json!(at),json!(appended.len()),json!(added),json!(conflicts),json!(skipped)])?;
        execute(
            &tx,
            "UPDATE NovelProject SET updatedAt=? WHERE id=?",
            &[json!(at), json!(project_id)],
        )?;
        let mut result = one(
            &tx,
            "SELECT * FROM NativeWorkMerge WHERE workId=?",
            &[json!(work_id)],
        )?;
        let total = result["chapterCount"].clone();
        result["chapterCount"] = json!(appended.len());
        result["memoryAdded"] = json!(added);
        result["memoryConflicts"] = json!(conflicts);
        result["memorySkipped"] = json!(skipped);
        Ok(json!({"merge":result,"mergedChapterCount":total,"alreadyMerged":false}))
    })();
    match outcome {
        Ok(result) => match tx.commit() {
            Ok(()) => Ok(result),
            Err(error) => {
                let _ = fs::remove_file(&absolute);
                Err(error.to_string())
            }
        },
        Err(error) => {
            let _ = fs::remove_file(&absolute);
            Err(error)
        }
    }
}

fn merge_memories(
    db: &Connection,
    work_id: &str,
    project_id: &str,
    chapters: &HashMap<i64, &str>,
    at: i64,
) -> Result<(usize, usize, usize)> {
    let mut added = 0;
    let mut conflicts = 0;
    let mut skipped = 0;
    let (first, last) = (
        chapters.keys().min().ok_or("待并入章节为空。")?,
        chapters.keys().max().ok_or("待并入章节为空。")?,
    );
    for snapshot in query(
        db,
        "SELECT * FROM NativeWorkMemory WHERE workId=? AND chapterIndex BETWEEN ? AND ? ORDER BY chapterIndex,id",
        &[json!(work_id), json!(first), json!(last)],
    )? {
        let memory: Value =
            serde_json::from_str(snapshot["payloadJson"].as_str().ok_or("作品记忆无效。")?)
                .map_err(|_| "作品记忆损坏。")?;
        let source = query(
            db,
            "SELECT * FROM MemoryProposal WHERE id=? AND projectId=?",
            &[snapshot["sourceProposalId"].clone(), json!(project_id)],
        )?
        .into_iter()
        .next();
        let state = source
            .as_ref()
            .map(|row| &row["state"])
            .unwrap_or(&memory["state"]);
        let source_is_creation = source
            .as_ref()
            .map(|row| row["layer"].as_str() == Some("creation"))
            .unwrap_or_else(|| memory["layer"].as_str() == Some("creation"));
        if state == "rejected" || (state == "accepted" && !source_is_creation) {
            skipped += 1;
            continue;
        }
        if !query(db,"SELECT id FROM MemoryEntry WHERE projectId=? AND layer='original' AND planId IS NULL AND isCurrent=1 AND category=? AND key IS ? AND title IS ? AND content=? AND status=? LIMIT 1", &[json!(project_id),memory["category"].clone(),memory["key"].clone(),memory["title"].clone(),memory["content"].clone(),memory["status"].clone()])?.is_empty() {
            if let Some(source) = source.as_ref().filter(|source| source["content"] == memory["content"] && !source_is_creation) {
                execute(db,"UPDATE MemoryProposal SET state='accepted',updatedAt=? WHERE id=?", &[json!(at),source["id"].clone()])?;
                crate::proposals::reconcile_draft(db, source["draftId"].as_str())?;
            }
            skipped += 1; continue;
        }
        let chapter = chapters
            .get(
                &snapshot["chapterIndex"]
                    .as_i64()
                    .ok_or("记忆来源章节无效。")?,
            )
            .ok_or("记忆来源章节不存在。")?;
        let target = if memory["targetEntryId"].is_string()
            && !query(
                db,
                "SELECT id FROM MemoryEntry WHERE id=? AND projectId=? AND layer='original' AND planId IS NULL",
                &[memory["targetEntryId"].clone(), json!(project_id)],
            )?
            .is_empty()
        {
            memory["targetEntryId"].clone()
        } else if memory["key"].is_string() {
            query(db,"SELECT id FROM MemoryEntry WHERE projectId=? AND layer='original' AND planId IS NULL AND category=? AND key=? AND isCurrent=1 ORDER BY updatedAt DESC LIMIT 1", &[json!(project_id),memory["category"].clone(),memory["key"].clone()])?.first().map(|row| row["id"].clone()).unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        let reusable = source.as_ref().filter(|source| {
            !source_is_creation
                && ["category", "key", "title", "content", "status"]
                    .iter()
                    .all(|field| source[*field] == memory[*field])
        });
        let proposal_id = reusable
            .and_then(|row| row["id"].as_str())
            .map(str::to_string)
            .unwrap_or_else(id);
        let citations = json!([{"chapterId":chapter,"startOffset":0,"endOffset":0,"excerpt":""}]);
        let source_chapters = json!([chapter]).to_string();
        if reusable.is_some() {
            execute(db,"UPDATE MemoryProposal SET citationsJson=?,sourceChaptersJson=?,targetEntryId=?,layer='original',planId=NULL,state='pending',updatedAt=? WHERE id=?", &[json!(citations.to_string()),json!(source_chapters),target,json!(at),json!(proposal_id)])?;
        } else {
            execute(db,"INSERT INTO MemoryProposal(id,projectId,chapterId,kind,category,key,title,content,status,citationsJson,layer,planId,sourceChaptersJson,targetEntryId,state,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,?,'original',NULL,?,?,'pending',?,?)", &[json!(proposal_id),json!(project_id),json!(chapter),json!(if target.is_null(){"add"}else{"update"}),memory["category"].clone(),memory["key"].clone(),memory["title"].clone(),memory["content"].clone(),memory["status"].clone(),json!(citations.to_string()),json!(source_chapters),target,json!(at),json!(at)])?;
        }
        let result = crate::proposals::accept_in_transaction(db, &proposal_id)?;
        if result["proposal"]["state"] == "accepted" {
            added += 1;
        } else {
            conflicts += 1;
        }
        if let Some(source) = source
            .filter(|source| source["id"] != proposal_id && source["content"] == memory["content"] && !source_is_creation)
        {
            execute(
                db,
                "UPDATE MemoryProposal SET state=?,reason=?,updatedAt=? WHERE id=?",
                &[
                    result["proposal"]["state"].clone(),
                    result["proposal"]["reason"].clone(),
                    json!(at),
                    source["id"].clone(),
                ],
            )?;
            crate::proposals::reconcile_draft(db, source["draftId"].as_str())?;
        }
    }
    Ok((added, conflicts, skipped))
}

fn remap_citations(raw: &str, chapter_map: &HashMap<String, String>) -> Option<String> {
    let mut items: Vec<Value> = serde_json::from_str(raw).ok()?;
    for item in &mut items {
        let new_id = chapter_map.get(item["chapterId"].as_str()?)?;
        item["chapterId"] = json!(new_id);
    }
    Some(json!(items).to_string())
}

fn remap_chapter_ids(raw: &str, chapter_map: &HashMap<String, String>) -> Option<String> {
    let mut items: Vec<String> = serde_json::from_str(raw).ok()?;
    for item in &mut items {
        *item = chapter_map.get(item)?.clone();
    }
    Some(json!(items).to_string())
}

fn insert_or_supersede_memory(
    db: &Connection,
    project_id: &str,
    category: &Value,
    key: &Value,
    title: &Value,
    content: &Value,
    status: &Value,
    citations_json: &str,
    source_chapters_json: &str,
    is_user_edited: bool,
    at: i64,
) -> Result<bool> {
    if !query(
        db,
        "SELECT id FROM MemoryEntry WHERE projectId=? AND layer='original' AND planId IS NULL AND isCurrent=1 AND category=? AND key IS ? AND title IS ? AND content=? AND status=? LIMIT 1",
        &[
            json!(project_id),
            category.clone(),
            key.clone(),
            title.clone(),
            content.clone(),
            status.clone(),
        ],
    )?
    .is_empty()
    {
        return Ok(false);
    }
    let existing = if key.as_str().is_some_and(|k| !k.trim().is_empty()) {
        query(
            db,
            "SELECT id,revision FROM MemoryEntry WHERE projectId=? AND layer='original' AND planId IS NULL AND category=? AND key=? AND isCurrent=1 ORDER BY updatedAt DESC LIMIT 1",
            &[json!(project_id), category.clone(), key.clone()],
        )?
        .into_iter()
        .next()
    } else {
        None
    };
    let (revision, supersedes_id) = if let Some(head) = existing {
        execute(
            db,
            "UPDATE MemoryEntry SET isCurrent=0 WHERE id=?",
            &[head["id"].clone()],
        )?;
        (head["revision"].as_i64().unwrap_or(1) + 1, head["id"].clone())
    } else {
        (1, Value::Null)
    };
    execute(
        db,
        "INSERT INTO MemoryEntry(id,projectId,category,key,title,content,status,sourceCitationsJson,layer,planId,sourceChaptersJson,isUserEdited,revision,isCurrent,supersedesId,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,'original',NULL,?,?,?,1,?,?,?)",
        &[
            json!(id()),
            json!(project_id),
            category.clone(),
            key.clone(),
            title.clone(),
            content.clone(),
            status.clone(),
            json!(citations_json),
            json!(source_chapters_json),
            json!(is_user_edited),
            json!(revision),
            supersedes_id,
            json!(at),
            json!(at),
        ],
    )?;
    Ok(true)
}

/// 将中间起点分支作品合并为独立新项目（原著前段 + 分支全部新章 + 起点前原著记忆 + 本分支创作记忆），不改动原项目任何数据。
pub(crate) struct Prefix<'a> {
    pub text: String,
    pub offset: i64,
    pub chapter_map: HashMap<String, String>,
    pub rows: Vec<(String, &'a Value, i64, i64, i64)>,
}

pub(crate) fn build_prefix(prefix_chapters: &[Value]) -> Prefix<'_> {
    let mut text = String::new();
    let mut offset = 0i64;
    let mut chapter_map = HashMap::<String, String>::new();
    let mut prefix_rows = Vec::new();
    for (idx, chapter) in prefix_chapters.iter().enumerate() {
        let new_chapter_id = id();
        if let Some(old_id) = chapter["id"].as_str() {
            chapter_map.insert(old_id.to_string(), new_chapter_id.clone());
        }
        let heading = format!("{}\n", crate::chapter_titles::original_title(chapter));
        text.push_str(&heading);
        offset += heading.encode_utf16().count() as i64;
        let start = offset;
        let content = chapter["content"].as_str().unwrap_or("");
        text.push_str(content);
        offset += content.encode_utf16().count() as i64;
        let end = offset;
        text.push_str("\n\n");
        offset += 2;
        prefix_rows.push((new_chapter_id, chapter, idx as i64 + 1, start, end));
    }
    Prefix { text, offset, chapter_map, rows: prefix_rows }
}

pub(crate) fn fork_to_project(
    db: &mut Connection,
    root: &Path,
    work_id: &str,
    custom_name: Option<&str>,
) -> Result<Value> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let work = one(
        &tx,
        "SELECT * FROM NativeWork WHERE id=? AND deletedAt IS NULL",
        &[json!(work_id)],
    )?;
    if crate::works::current_work(&tx, work_id)?.is_string() {
        return Err("这是旧版作品的历史快照，请从当前作品创建分支项目。".into());
    }
    if work["continuationScope"].is_string() {
        return Err("末章续写作品只能并入所属项目。".into());
    }
    if let Some(previous) = query(
        &tx,
        "SELECT * FROM NativeWorkMerge WHERE workId=?",
        &[json!(work_id)],
    )?
    .into_iter()
    .next()
    {
        if let Some(existing_id) = previous["projectId"].as_str() {
            if let Ok(existing_project) = one(
                &tx,
                "SELECT id,name,genre,createdAt,updatedAt FROM NovelProject WHERE id=?",
                &[json!(existing_id)],
            ) {
                return Ok(json!({
                    "project": existing_project,
                    "merge": previous,
                    "alreadyForked": true
                }));
            }
        }
        // 先前派生的新项目已被删除时，清理旧记录允许重新派生。
        execute(
            &tx,
            "DELETE FROM NativeWorkMerge WHERE workId=?",
            &[json!(work_id)],
        )?;
    }
    let source_project_id = work["sourceProjectId"]
        .as_str()
        .ok_or("原作已删除，无法合并原著前段。")?;
    let source_project = one(
        &tx,
        "SELECT * FROM NovelProject WHERE id=?",
        &[json!(source_project_id)],
    )?;
    let work_chapters = query(
        &tx,
        "SELECT * FROM NativeWorkChapter WHERE workId=? ORDER BY \"index\"",
        &[json!(work_id)],
    )?;
    if work_chapters.is_empty() {
        return Err("作品没有可合并的正文。".into());
    }
    let original = query(
        &tx,
        "SELECT * FROM Chapter WHERE projectId=? ORDER BY sortOrder",
        &[json!(source_project_id)],
    )?;
    let cutoff = if let Some(start_id) = work["startChapterId"].as_str() {
        original
            .iter()
            .position(|c| c["id"].as_str() == Some(start_id))
            .map(|pos| pos + 1)
            .or_else(|| {
                work["startChapterNumber"]
                    .as_u64()
                    .map(|n| (n as usize).min(original.len()))
            })
            .unwrap_or(original.len())
    } else if let Some(start_num) = work["startChapterNumber"].as_u64() {
        (start_num as usize).min(original.len())
    } else {
        original.len()
    };
    let prefix_chapters = &original[..cutoff];

    let project_name = custom_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| work["title"].as_str().unwrap_or("分支新项目"));
    if project_name.encode_utf16().count() > 120 {
        return Err("新项目名称不能超过 120 字。".into());
    }

    let new_project_id = id();
    let source_id = id();
    let Prefix { mut text, mut offset, chapter_map, rows: prefix_rows } = build_prefix(prefix_chapters);
    let last_prefix_number = work["startChapterNumber"]
        .as_i64()
        .filter(|n| *n > 0)
        .or_else(|| {
            cutoff.checked_sub(1).and_then(|pos| {
                crate::continuation::effective_chapter_number(&original, pos)
            })
        })
        .unwrap_or(0);
    let mut branch_rows = Vec::new();
    let mut work_chapter_map = HashMap::<i64, String>::new();
    for (idx, chapter) in work_chapters.iter().enumerate() {
        let new_chapter_id = id();
        let work_index = chapter["index"].as_i64().unwrap_or(idx as i64 + 1);
        work_chapter_map.insert(work_index, new_chapter_id.clone());
        let number = last_prefix_number + idx as i64 + 1;
        let title = format!(
            "第{number}章 {}",
            crate::chapter_titles::display_title(&chapter["title"])
        );
        let heading = format!("{title}\n");
        text.push_str(&heading);
        offset += heading.encode_utf16().count() as i64;
        let start = offset;
        let content = chapter["content"].as_str().ok_or("作品正文无效。")?;
        if content.trim().is_empty() {
            return Err("作品含空白章节，无法合并。".into());
        }
        text.push_str(content);
        offset += content.encode_utf16().count() as i64;
        let end = offset;
        text.push_str("\n\n");
        offset += 2;
        branch_rows.push((
            new_chapter_id,
            title,
            number,
            (prefix_chapters.len() + idx + 1) as i64,
            start,
            end,
            content,
        ));
    }
    if text.len() > 200 * 1024 * 1024 {
        return Err("合并后的正文超过 200MB，请拆分后再操作。".into());
    }
    let stored = format!("projects/{new_project_id}/sources/fork-{source_id}.txt");
    let absolute = database::safe_path(root, &stored)?;
    fs::create_dir_all(absolute.parent().ok_or("新项目目录无效。")?).map_err(|e| e.to_string())?;
    if let Err(error) = fs::write(&absolute, text.as_bytes()) {
        let _ = fs::remove_file(&absolute);
        return Err(error.to_string());
    }

    let outcome = (|| -> Result<Value> {
        let at = now();
        execute(
            &tx,
            "INSERT INTO NovelProject(id,name,genre,createdAt,updatedAt) VALUES(?,?,?,?,?)",
            &[
                json!(new_project_id),
                json!(project_name),
                source_project["genre"].clone(),
                json!(at),
                json!(at),
            ],
        )?;
        execute(
            &tx,
            "INSERT INTO SourceDocument(id,projectId,fileName,format,storedPath,contentHash,encoding,byteSize,importedAt) VALUES(?,?,?,'txt',?,?,'UTF-8',?,?)",
            &[
                json!(source_id),
                json!(new_project_id),
                json!(format!("{project_name}.txt")),
                json!(stored),
                json!(format!("{:x}", Sha256::digest(text.as_bytes()))),
                json!(text.len()),
                json!(at),
            ],
        )?;
        for (new_chapter_id, chapter, sort_order, start, end) in &prefix_rows {
            execute(
                &tx,
                "INSERT INTO Chapter(id,projectId,sourceDocumentId,volumeNumber,volumeTitle,rawTitle,normalizedIndex,content,startOffset,endOffset,sortOrder,splitMethod,parseConfidence,flagsJson,analysisStatus,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                &[
                    json!(new_chapter_id),
                    json!(new_project_id),
                    json!(source_id),
                    chapter["volumeNumber"].clone(),
                    chapter["volumeTitle"].clone(),
                    chapter["rawTitle"].clone(),
                    chapter["normalizedIndex"].clone(),
                    chapter["content"].clone(),
                    json!(start),
                    json!(end),
                    json!(sort_order),
                    chapter["splitMethod"].clone(),
                    chapter["parseConfidence"].clone(),
                    chapter["flagsJson"].clone(),
                    chapter["analysisStatus"].clone(),
                    json!(at),
                    json!(at),
                ],
            )?;
        }
        for (new_chapter_id, title, number, sort_order, start, end, content) in &branch_rows {
            execute(
                &tx,
                "INSERT INTO Chapter(id,projectId,sourceDocumentId,rawTitle,normalizedIndex,content,startOffset,endOffset,sortOrder,splitMethod,parseConfidence,flagsJson,analysisStatus,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,'manual',1,'[]','done',?,?)",
                &[
                    json!(new_chapter_id),
                    json!(new_project_id),
                    json!(source_id),
                    json!(title),
                    json!(number),
                    json!(content),
                    json!(start),
                    json!(end),
                    json!(sort_order),
                    json!(at),
                    json!(at),
                ],
            )?;
        }

        let mut memory_added = 0usize;
        // 1. 复制起点及之前的原著记忆
        let prefix_memories = query(
            &tx,
            "SELECT * FROM MemoryEntry WHERE projectId=? AND layer='original' AND isCurrent=1 ORDER BY createdAt ASC",
            &[json!(source_project_id)],
        )?;
        for mem in prefix_memories {
            // 混合引用的条目正文也可能包含起点之后的情节。
            let Some(mapped_cits) = remap_citations(
                mem["sourceCitationsJson"].as_str().unwrap_or("[]"),
                &chapter_map,
            ) else {
                continue;
            };
            let Some(mapped_srcs) = remap_chapter_ids(
                mem["sourceChaptersJson"].as_str().unwrap_or("[]"),
                &chapter_map,
            ) else {
                continue;
            };
            if insert_or_supersede_memory(
                &tx,
                &new_project_id,
                &mem["category"],
                &mem["key"],
                &mem["title"],
                &mem["content"],
                &mem["status"],
                &mapped_cits,
                &mapped_srcs,
                mem["isUserEdited"] == true || mem["isUserEdited"] == 1,
                at,
            )? {
                memory_added += 1;
            }
        }

        // 2. 复制本分支已写入的创作记忆（若同键已存在则覆盖为新版本）
        let workflow_plan_id = query(
            &tx,
            "SELECT json_extract(configJson,'$.planId') AS planId FROM NativeWorkflow WHERE id=?",
            &[work["workflowId"].clone()],
        )?
        .into_iter()
        .next()
        .and_then(|row| row["planId"].as_str().map(str::to_string))
        .or_else(|| {
            work["workflowId"]
                .as_str()
                .and_then(|wf| wf.strip_prefix("manual:"))
                .and_then(|rest| rest.split(':').next())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });

        if let Some(plan_id) = workflow_plan_id.as_deref() {
            let branch_memories = query(
                &tx,
                "SELECT * FROM MemoryEntry WHERE projectId=? AND layer='creation' AND planId=? AND isCurrent=1 ORDER BY createdAt ASC",
                &[json!(source_project_id), json!(plan_id)],
            )?;
            for mem in branch_memories {
                if insert_or_supersede_memory(
                    &tx,
                    &new_project_id,
                    &mem["category"],
                    &mem["key"],
                    &mem["title"],
                    &mem["content"],
                    &mem["status"],
                    "[]",
                    "[]",
                    mem["isUserEdited"] == true || mem["isUserEdited"] == 1,
                    at,
                )? {
                    memory_added += 1;
                }
            }
        }

        // 3. 保留归档提案的裁决状态，优先使用原项目中的最新裁决。
        for snapshot in query(
            &tx,
            "SELECT w.*,p.state AS currentState,p.reason AS currentReason FROM NativeWorkMemory w LEFT JOIN MemoryProposal p ON p.id=w.sourceProposalId AND p.projectId=? WHERE w.workId=? ORDER BY w.chapterIndex,w.id",
            &[json!(source_project_id), json!(work_id)],
        )? {
            let Ok(memory) = serde_json::from_str::<Value>(
                snapshot["payloadJson"].as_str().unwrap_or("{}"),
            ) else {
                continue;
            };
            let state = snapshot["currentState"].as_str().or(memory["state"].as_str());
            let Some(chapter_id) = snapshot["chapterIndex"]
                .as_i64()
                .and_then(|idx| work_chapter_map.get(&idx))
            else {
                continue;
            };
            let cits = json!([{
                "chapterId": chapter_id, "startOffset": 0, "endOffset": 0, "excerpt": ""
            }]).to_string();
            let srcs = json!([chapter_id]).to_string();
            match state {
                Some(state @ ("pending" | "conflicted")) => {
                    let target = query(
                        &tx,
                        "SELECT id FROM MemoryEntry WHERE projectId=? AND layer='original' AND category=? AND key=? AND isCurrent=1",
                        &[
                            json!(new_project_id),
                            memory["category"].clone(),
                            memory["key"].clone(),
                        ],
                    )?
                    .into_iter()
                    .next()
                    .map(|entry| entry["id"].clone())
                    .unwrap_or(Value::Null);
                    let reason = if snapshot["currentState"].is_null() {
                        memory["reason"].clone()
                    } else {
                        snapshot["currentReason"].clone()
                    };
                    let kind = if state == "conflicted" {
                        "conflict"
                    } else if target.is_null() {
                        "add"
                    } else {
                        "update"
                    };
                    execute(
                        &tx,
                        "INSERT INTO MemoryProposal(id,projectId,chapterId,kind,category,key,title,content,status,citationsJson,sourceChaptersJson,targetEntryId,reason,state,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                        &[
                            json!(id()),
                            json!(new_project_id),
                            json!(chapter_id),
                            json!(kind),
                            memory["category"].clone(),
                            memory["key"].clone(),
                            memory["title"].clone(),
                            memory["content"].clone(),
                            memory["status"].clone(),
                            json!(cits),
                            json!(srcs),
                            target,
                            reason,
                            json!(state),
                            json!(at),
                            json!(at),
                        ],
                    )?;
                }
                Some("accepted") if snapshot["currentState"].is_null() => {
                    if insert_or_supersede_memory(
                        &tx,
                        &new_project_id,
                        &memory["category"],
                        &memory["key"],
                        &memory["title"],
                        &memory["content"],
                        &memory["status"],
                        &cits,
                        &srcs,
                        false,
                        at,
                    )? {
                        memory_added += 1;
                    }
                }
                _ => {}
            }
        }

        // 4. 复制可完整追溯到原著前段的人物认知。
        for kn in query(
            &tx,
            "SELECT * FROM CharacterKnowledge WHERE projectId=? ORDER BY createdAt ASC",
            &[json!(source_project_id)],
        )? {
            let Some(mapped_src) = remap_citations(
                kn["sourceJson"].as_str().unwrap_or("[]"),
                &chapter_map,
            ) else {
                continue;
            };
            execute(
                &tx,
                "INSERT INTO CharacterKnowledge(id,projectId,characterName,infoItem,relation,sourceJson,createdAt) VALUES(?,?,?,?,?,?,?)",
                &[
                    json!(id()),
                    json!(new_project_id),
                    kn["characterName"].clone(),
                    kn["infoItem"].clone(),
                    kn["relation"].clone(),
                    json!(mapped_src),
                    json!(at),
                ],
            )?;
        }

        let total_chapters = prefix_rows.len() + branch_rows.len();
        execute(
            &tx,
            "INSERT INTO NativeWorkMerge(workId,projectId,mergedAt,chapterCount,memoryAdded,memoryConflicts,memorySkipped) VALUES(?,?,?,?,?,0,0)",
            &[
                json!(work_id),
                json!(new_project_id),
                json!(at),
                json!(total_chapters),
                json!(memory_added),
            ],
        )?;
        let created = one(
            &tx,
            "SELECT id,name,genre,createdAt,updatedAt FROM NovelProject WHERE id=?",
            &[json!(new_project_id)],
        )?;
        Ok(json!({
            "project": created,
            "merge": one(&tx, "SELECT * FROM NativeWorkMerge WHERE workId=?", &[json!(work_id)])?,
            "alreadyForked": false
        }))
    })();

    match outcome {
        Ok(result) => match tx.commit() {
            Ok(()) => Ok(result),
            Err(error) => {
                let _ = fs::remove_file(&absolute);
                Err(error.to_string())
            }
        },
        Err(error) => {
            let _ = fs::remove_file(&absolute);
            Err(error)
        }
    }
}
