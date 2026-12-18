use crate::api::text;
use crate::database::{execute, id, now, one, query, safe_path, Result};
use crate::history_fork::History;
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, path::Path};

pub(crate) fn origin(db: &Connection, project: &str) -> Result<Option<Value>> {
    query(
        db,
        "SELECT snapshotJson FROM NativeProjectFork WHERE projectId=?",
        &[json!(project)],
    )?
    .first()
    .map(|r| {
        serde_json::from_str(r["snapshotJson"].as_str().unwrap_or("")).map_err(|e| e.to_string())
    })
    .transpose()
}

pub(crate) fn restore_origin(db: &Connection, project: &str, origin: &Value) -> Result<()> {
    let source = text(origin, "sourceProjectId", 1, 128)?;
    text(origin, "startChapterId", 1, 128)?;
    text(origin, "sourceProjectName", 1, 256)?;
    if origin["ordinal"].as_u64().unwrap_or_default() == 0 || !origin["chapterTitle"].is_string() {
        return Err("备份的分支来源无效。".into());
    }
    execute(
        db,
        "INSERT INTO NativeProjectFork(projectId,sourceProjectId,snapshotJson) VALUES(?,?,?)",
        &[json!(project), json!(source), json!(origin.to_string())],
    )?;
    Ok(())
}

fn stored_path(project: &str) -> String {
    format!("projects/{project}/sources/branch-{project}.txt")
}

// The staging directory remains as a recovery marker until SQLite commits.
fn cleanup(root: &Path, project: &str, committed: bool) -> Result<()> {
    let stage = safe_path(root, &format!(".fork-{project}"))?;
    let payload = stage.join("source.tmp");
    if payload.is_file() {
        fs::remove_file(payload).map_err(|e| e.to_string())?;
    }
    if !committed {
        let target = safe_path(root, &stored_path(project))?;
        if target.is_file() {
            fs::remove_file(&target).map_err(|e| e.to_string())?;
        }
        if let Some(dir) = target.parent() {
            let _ = fs::remove_dir(dir);
            if let Some(parent) = dir.parent() {
                let _ = fs::remove_dir(parent);
            }
        }
    }
    fs::remove_dir(stage).map_err(|e| e.to_string())
}

pub(crate) fn recover(db: &Connection, root: &Path) -> Result<()> {
    for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let Some(project) = name.to_str().and_then(|s| s.strip_prefix(".fork-")) else {
            continue;
        };
        if project.len() != 32
            || !project.bytes().all(|b| b.is_ascii_hexdigit())
            || !entry.file_type().map_err(|e| e.to_string())?.is_dir()
        {
            continue;
        }
        let tx = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        if entry.path().is_dir() {
            let exists = !query(
                &tx,
                "SELECT id FROM NovelProject WHERE id=?",
                &[json!(project)],
            )?
            .is_empty();
            let _ = cleanup(root, project, exists);
        }
        tx.commit().map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn response(db: &Connection, project: &str, stats: Value) -> Result<Value> {
    let p = one(
        db,
        "SELECT * FROM NovelProject WHERE id=?",
        &[json!(project)],
    )?;
    Ok(json!({"project":p,"fork":origin(db,project)?,"stats":stats}))
}

enum ForkSource<'a> {
    Chapter { start: &'a str, ordinal: i64, requirement: &'a str },
    History(&'a str),
}

pub(crate) fn create(
    db: &mut Connection,
    root: &Path,
    source: &str,
    plan_id: Option<&str>,
    body: &Value,
) -> Result<Value> {
    let request = text(body, "requestId", 1, 128)?;
    let name = text(body, "name", 1, 120)?;
    let (fork_source, fingerprint) = if let Some(plan_id) = plan_id {
        (ForkSource::History(plan_id), json!(["history", plan_id, name]))
    } else {
        let requirement = body["requirement"]
            .as_str()
            .or_else(|| body["requirement"].is_null().then_some(""))
            .ok_or("创作要求必须为文本。")?
            .trim();
        let start = text(body, "startChapterId", 1, 128)?;
        let ordinal = body["expectedOrdinal"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or("请输入有效的全书章号。")?;
        let fingerprint = json!([start, ordinal, name, requirement]);
        (ForkSource::Chapter { start, ordinal, requirement }, fingerprint)
    };
    let hash = format!("{:x}", Sha256::digest(fingerprint.to_string()));
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    if let Some(row) = query(
        &tx,
        "SELECT projectId,requestHash,statsJson FROM NativeProjectFork WHERE sourceProjectId=? AND requestId=?",
        &[json!(source), json!(request)],
    )?.first() {
        if row["requestHash"] != hash {
            return Err("该创建请求已使用不同参数提交。".into());
        }
        let stats = serde_json::from_str(row["statsJson"].as_str().unwrap_or(""))
            .map_err(|e| e.to_string())?;
        return response(&tx, row["projectId"].as_str().ok_or("分支记录无效")?, stats);
    }
    if origin(&tx, source)?.is_some() {
        return Err("暂不支持从分支项目再次创建分支。".into());
    }
    let parent = one(
        &tx,
        "SELECT * FROM NovelProject WHERE id=?",
        &[json!(source)],
    )?;
    let history_snapshot;
    let (start, ordinal, requirement, history) = match fork_source {
        ForkSource::Chapter { start, ordinal, requirement } => (start, ordinal, requirement, None),
        ForkSource::History(plan_id) => {
            history_snapshot = History::load(&tx, source, plan_id)?;
            (history_snapshot.start(), history_snapshot.ordinal, history_snapshot.requirement(), Some(&history_snapshot))
        }
    };
    let chapters = query(
        &tx,
        "SELECT * FROM Chapter WHERE projectId=? ORDER BY sortOrder LIMIT ?",
        &[json!(source), json!(ordinal)],
    )?;
    if chapters.len() as i64 != ordinal
        || chapters.last().is_none_or(|c| c["id"] != start)
        || one(
            &tx,
            "SELECT count(*) AS total FROM Chapter WHERE projectId=?",
            &[json!(source)],
        )?["total"]
            .as_i64()
            .unwrap_or(0)
            <= ordinal
    {
        return Err("分叉章已变化或已是末章，请刷新章节并重新确认。".into());
    }
    if history.is_some() && chapters.windows(2).any(|pair| pair[0]["sortOrder"] == pair[1]["sortOrder"]) {
        return Err("历史方向起点前的章节顺序有重复，无法确认继承范围。".into());
    }
    let last = &chapters[chapters.len() - 1];
    let prefix = crate::work_merge::build_prefix(&chapters);
    let project = id();
    let document = id();
    let at = now();
    let snapshot = json!({"sourceProjectId":source,"sourceProjectName":parent["name"],"startChapterId":start,"ordinal":ordinal,"chapterTitle":crate::chapter_titles::original_title(last),"volumeTitle":last["volumeTitle"],"volumeNumber":last["volumeNumber"],"createdAt":chrono::Utc::now().to_rfc3339()});
    let stored = stored_path(&project);
    let target = safe_path(root, &stored)?;
    let stage = safe_path(root, &format!(".fork-{project}"))?;
    fs::create_dir(&stage).map_err(|e| e.to_string())?;
    let result = (|| -> Result<Value> {
        let temp = stage.join("source.tmp");
        fs::write(&temp, &prefix.text).map_err(|e| e.to_string())?;
        execute(&tx,"INSERT INTO NovelProject(id,name,language,genre,createdAt,updatedAt) VALUES(?,?,?,?,?,?)",&[json!(project),json!(name),parent["language"].clone(),parent["genre"].clone(),json!(at),json!(at)])?;
        execute(&tx,"INSERT INTO SourceDocument(id,projectId,fileName,format,storedPath,contentHash,encoding,byteSize,importedAt) VALUES(?,?,?,'txt',?,?,'UTF-8',?,?)",&[json!(document),json!(project),json!(format!("{name}.txt")),json!(stored),json!(format!("{:x}",Sha256::digest(prefix.text.as_bytes()))),json!(prefix.text.len()),json!(at)])?;
        for (cid, c, n, begin, end) in &prefix.rows {
            execute(&tx,"INSERT INTO Chapter(id,projectId,sourceDocumentId,volumeNumber,volumeTitle,rawTitle,normalizedIndex,content,startOffset,endOffset,sortOrder,splitMethod,parseConfidence,flagsJson,analysisStatus,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,'pending',?,?)",&[json!(cid),json!(project),json!(document),c["volumeNumber"].clone(),c["volumeTitle"].clone(),json!(crate::chapter_titles::original_title(c)),json!(n),c["content"].clone(),json!(begin),json!(end),json!(n),c["splitMethod"].clone(),c["parseConfidence"].clone(),c["flagsJson"].clone(),json!(at),json!(at)])?;
        }
        execute(&tx,"INSERT INTO NativeCreationSettings(projectId,requirement,branchMode,updatedAt) VALUES(?,?,'free',?)",&[json!(project),json!(requirement),json!(at)])?;
        let mut entries = HashMap::new();
        let mut stats = copy_memory(&tx, source, &project, &prefix, &mut entries)?;
        if let Some(history) = history {
            stats["history"] = history.copy(&tx, source, &project, &prefix.chapter_map, entries)?;
        }
        execute(&tx,"INSERT INTO NativeProjectFork(projectId,sourceProjectId,snapshotJson,requestId,requestHash,statsJson) VALUES(?,?,?,?,?,?)",&[json!(project),json!(source),json!(snapshot.to_string()),json!(request),json!(hash),json!(stats.to_string())])?;
        let output = response(&tx, &project, stats)?;
        fs::create_dir_all(target.parent().ok_or("目录无效")?).map_err(|e| e.to_string())?;
        fs::rename(temp, target).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(output)
    })();
    let _ = cleanup(root, &project, result.is_ok());
    result
}

struct Evidence<'a> {
    ids: &'a HashMap<String, String>,
    contents: HashMap<&'a str, &'a str>,
}
impl Evidence<'_> {
    fn remap(&self, raw: &Value, ids: &mut Vec<String>) -> Option<String> {
        let items: Vec<Value> = serde_json::from_str(raw.as_str()?).ok()?;
        let mut mapped = Vec::new();
        for item in items {
            let old = item["chapterId"].as_str()?;
            let new = self.ids.get(old)?;
            if !ids.contains(new) {
                ids.push(new.clone());
            }
            let mut citation = json!({"chapterId":new});
            if item.get("excerpt").is_some()
                || item.get("startOffset").is_some()
                || item.get("endOffset").is_some()
            {
                let excerpt = item["excerpt"].as_str().filter(|s| !s.is_empty())?;
                let content = *self.contents.get(old)?;
                // Offsets are relative to the unchanged chapter, in UTF-16 units.
                let len = excerpt.encode_utf16().count();
                let begin = match (item.get("startOffset"), item.get("endOffset")) {
                    (None, None) => {
                        let mut matches = content.match_indices(excerpt);
                        let (pos, _) = matches.next()?;
                        if matches.next().is_some() {
                            return None;
                        }
                        content[..pos].encode_utf16().count()
                    }
                    (Some(start), Some(end)) => {
                        let start = usize::try_from(start.as_u64()?).ok()?;
                        if start.checked_add(len)? as u64 != end.as_u64()?
                            || !content
                                .encode_utf16()
                                .skip(start)
                                .take(len)
                                .eq(excerpt.encode_utf16())
                        {
                            return None;
                        }
                        start
                    }
                    _ => return None,
                };
                citation["excerpt"] = json!(excerpt);
                citation["startOffset"] = json!(begin);
                citation["endOffset"] = json!(begin + len);
            }
            mapped.push(citation);
        }
        if ids.is_empty() {
            return None;
        }
        Some(json!(mapped).to_string())
    }
    fn memory(&self, row: &Value) -> Option<(String, String)> {
        let sources: Vec<String> =
            serde_json::from_str(row["sourceChaptersJson"].as_str()?).ok()?;
        let mut ids = sources
            .iter()
            .map(|s| self.ids.get(s).cloned())
            .collect::<Option<Vec<_>>>()?;
        let citations = self.remap(&row["sourceCitationsJson"], &mut ids)?;
        Some((json!(ids).to_string(), citations))
    }
}

fn copy_memory(
    db: &Connection,
    source: &str,
    project: &str,
    prefix: &crate::work_merge::Prefix<'_>,
    entries: &mut HashMap<String, String>,
) -> Result<Value> {
    let evidence = Evidence {
        ids: &prefix.chapter_map,
        contents: prefix
            .rows
            .iter()
            .filter_map(|(_, c, ..)| Some((c["id"].as_str()?, c["content"].as_str()?)))
            .collect(),
    };
    let rows = query(
        db,
        "SELECT * FROM MemoryEntry WHERE projectId=? AND layer='original' AND planId IS NULL",
        &[json!(source)],
    )?;
    let versions: HashMap<_, _> = rows
        .iter()
        .filter_map(|r| Some((r["id"].as_str()?, r)))
        .collect();
    let (mut added, mut skipped, mut knowledge, mut missing) = (0, 0, 0, 0);
    let at = now();
    for current in rows.iter().filter(|r| r["isCurrent"] == true) {
        skipped += 1;
        for r in crate::context::original_versions(current, &versions) {
            if let Some((sources, citations)) = evidence.memory(r) {
                let new_id = id();
                execute(db,"INSERT INTO MemoryEntry(id,projectId,category,key,title,content,status,sourceCitationsJson,sourceChaptersJson,isUserEdited,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",&[json!(new_id),json!(project),r["category"].clone(),r["key"].clone(),r["title"].clone(),r["content"].clone(),r["status"].clone(),json!(citations),json!(sources),r["isUserEdited"].clone(),json!(at),json!(at)])?;
                if let Some(old_id) = r["id"].as_str() {
                    entries.insert(old_id.to_owned(), new_id);
                }
                added += 1;
                skipped -= 1;
                break;
            }
        }
    }
    for row in query(
        db,
        "SELECT * FROM CharacterKnowledge WHERE projectId=?",
        &[json!(source)],
    )? {
        if let Some(mapped) = evidence.remap(&row["sourceJson"], &mut Vec::new()) {
            execute(db,"INSERT INTO CharacterKnowledge(id,projectId,characterName,infoItem,relation,sourceJson,createdAt) VALUES(?,?,?,?,?,?,?)",&[json!(id()),json!(project),row["characterName"].clone(),row["infoItem"].clone(),row["relation"].clone(),json!(mapped),json!(at)])?;
            knowledge += 1;
        } else {
            missing += 1;
        }
    }
    Ok(
        json!({"chapterCount":prefix.rows.len(),"memoryAdded":added,"memorySkipped":skipped,"knowledgeAdded":knowledge,"knowledgeSkipped":missing}),
    )
}
