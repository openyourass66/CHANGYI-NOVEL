use crate::database::{execute, id, now, query, Result};
use crate::restore::{references, remap_source_chapters};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub(crate) struct History {
    plan: Value,
    outline: Vec<Value>,
    drafts: Vec<Value>,
    pub(crate) ordinal: i64,
}

impl History {
    pub(crate) fn load(db: &Connection, source: &str, plan_id: &str) -> Result<Self> {
        let plan = query(
            db,
            "SELECT p.*,n.firstNumber FROM ContinuationPlan p
             LEFT JOIN NativePlanNumbering n ON n.planId=p.id
             WHERE p.id=? AND p.projectId=?",
            &[json!(plan_id), json!(source)],
        )?
        .into_iter()
        .next()
        .ok_or("该历史方向已不存在。")?;
        if plan["continuationScope"] == "project_end" {
            return Err("只有历史分支方向可复制为独立项目。".into());
        }
        let start = plan["startChapterId"]
            .as_str()
            .ok_or("该历史方向缺少分叉章，无法确认继承范围。")?;
        let point = query(
            db,
            "SELECT
                (SELECT COUNT(*) FROM Chapter c WHERE c.projectId=s.projectId AND c.sortOrder<=s.sortOrder) AS ordinal,
                EXISTS(SELECT 1 FROM Chapter c WHERE c.projectId=s.projectId AND c.sortOrder>s.sortOrder) AS isMiddle
             FROM Chapter s WHERE s.id=? AND s.projectId=?",
            &[json!(start), json!(source)],
        )?
        .into_iter()
        .next()
        .ok_or("该历史方向的分叉章已不存在，无法确认继承范围。")?;
        if point["isMiddle"].as_i64() != Some(1) {
            return Err("该历史方向的分叉章已是当前末章，无法确认历史分支范围。".into());
        }
        let ordinal = point["ordinal"]
            .as_i64()
            .ok_or("无法确认历史分支的继承范围。")?;
        let first = ordinal + 1;
        let outline: Vec<Value> =
            decode(&plan, "outlineJson").ok_or("历史章纲格式异常，无法复制。")?;
        let drafts = query(
            db,
            "SELECT * FROM DraftChapter WHERE projectId=? AND planId=? ORDER BY \"index\"",
            &[json!(source), json!(plan_id)],
        )?;
        let saved_first = plan["firstNumber"]
            .as_i64()
            .or_else(|| plan["startChapterNumber"].as_i64()?.checked_add(1));
        if saved_first.is_some_and(|n| n != first)
            || plan["startChapterNumber"]
                .as_i64()
                .is_some_and(|n| n != ordinal)
            || (saved_first.is_none() && (!outline.is_empty() || !drafts.is_empty()))
            || !valid_indices(&outline, first)
            || !valid_indices(&drafts, first)
        {
            return Err("历史章纲或草稿的章号与继承范围不匹配，无法保留原有章号。".into());
        }
        Ok(Self {
            plan,
            outline,
            drafts,
            ordinal,
        })
    }

    pub(crate) fn start(&self) -> &str {
        self.plan["startChapterId"].as_str().unwrap_or_default()
    }

    pub(crate) fn requirement(&self) -> &str {
        self.plan["creationRequirement"]
            .as_str()
            .unwrap_or_default()
    }

    pub(crate) fn copy(
        &self,
        db: &Connection,
        source: &str,
        project: &str,
        chapters: &HashMap<String, String>,
        mut entries: HashMap<String, String>,
    ) -> Result<Value> {
        let plan = id();
        let at = now();
        let outline: Vec<_> = self
            .outline
            .iter()
            .cloned()
            .map(clear_original_reference)
            .collect();
        execute(
            db,
            "INSERT INTO ContinuationPlan(
                id,projectId,direction,summary,outlineJson,relatedThreadsJson,status,version,
                continuationScope,startChapterId,startChapterNumber,creationRequirement,branchMode,createdAt,updatedAt
             ) VALUES(?,?,?,?,?,?,'active',?,'project_end',?,?,?,'free',?,?)",
            &[
                json!(plan), json!(project), self.plan["direction"].clone(), self.plan["summary"].clone(),
                json!(json!(outline).to_string()), self.plan["relatedThreadsJson"].clone(), self.plan["version"].clone(),
                json!(chapters.get(self.start()).ok_or("无法映射历史方向的分叉章。")?),
                json!(self.ordinal), json!(self.requirement()), json!(at), json!(at),
            ],
        )?;
        crate::chapter_titles::save_plan(db, &plan, self.ordinal + 1)?;
        let mut drafts = HashMap::new();
        for row in &self.drafts {
            let new_id = id();
            let outline = decode(row, "outlineItemJson")
                .map(clear_original_reference)
                .unwrap_or_else(|| json!({}));
            execute(
                db,
                "INSERT INTO DraftChapter(id,projectId,planId,\"index\",title,content,outlineItemJson,version,createdAt,updatedAt)
                 VALUES(?,?,?,?,?,?,?,?,?,?)",
                &[
                    json!(new_id), json!(project), json!(plan), row["index"].clone(), row["title"].clone(),
                    row["content"].clone(), json!(outline.to_string()), row["version"].clone(), json!(at), json!(at),
                ],
            )?;
            drafts.insert(row_id(row)?.to_owned(), new_id);
        }

        let memory = query(
            db,
            "SELECT * FROM MemoryEntry WHERE projectId=? AND planId=? AND layer='creation'",
            &[json!(source), self.plan["id"].clone()],
        )?;
        let creation_entries = memory
            .iter()
            .map(|row| Ok((row_id(row)?.to_owned(), id())))
            .collect::<Result<HashMap<_, _>>>()?;
        let empty = HashMap::new();
        let mut dropped_citations = 0;
        for row in &memory {
            let citations = references(
                &decode(row, "sourceCitationsJson").unwrap_or(Value::Null),
                chapters,
                &empty,
                &empty,
                false,
                &mut dropped_citations,
            );
            let sources = remap_source_chapters(
                &decode(row, "sourceChaptersJson").unwrap_or(Value::Null),
                citations.as_str().unwrap_or("[]"),
                chapters,
            );
            execute(
                db,
                "INSERT INTO MemoryEntry(
                    id,projectId,planId,layer,category,key,title,content,status,sourceCitationsJson,sourceChaptersJson,
                    isUserEdited,revision,isCurrent,supersedesId,createdAt,updatedAt
                 ) VALUES(?,?,?,'creation',?,?,?,?,?,?,?,?,?,?,?,?,?)",
                &[
                    json!(creation_entries[row_id(row)?]), json!(project), json!(plan), row["category"].clone(), row["key"].clone(),
                    row["title"].clone(), row["content"].clone(), row["status"].clone(), citations, sources,
                    row["isUserEdited"].clone(), row["revision"].clone(), row["isCurrent"].clone(),
                    json!(row["supersedesId"].as_str().and_then(|old| creation_entries.get(old))), json!(at), json!(at),
                ],
            )?;
        }
        entries.extend(creation_entries);

        let issues = query(
            db,
            "SELECT i.* FROM ContinuityIssue i JOIN DraftChapter d ON d.id=i.draftId
             WHERE i.projectId=? AND d.projectId=? AND d.planId=? AND i.status IN ('open','accepted')
             ORDER BY i.createdAt,i.id",
            &[json!(source), json!(source), self.plan["id"].clone()],
        )?;
        let mut copied = 0;
        for row in &issues {
            let draft = row["draftId"]
                .as_str()
                .and_then(|old| drafts.get(old))
                .ok_or("无法映射问题所属草稿。")?;
            let Some(evidence) = decode::<Vec<Value>>(row, "evidenceJson") else {
                continue;
            };
            if evidence
                .iter()
                .any(|item| !matches!(item["kind"].as_str(), Some("chapter" | "draft" | "memory")))
            {
                continue;
            }
            let mut dropped = 0;
            let evidence = references(
                &json!(evidence),
                chapters,
                &entries,
                &drafts,
                true,
                &mut dropped,
            );
            if dropped != 0 {
                continue;
            }
            execute(
                db,
                "INSERT INTO ContinuityIssue(id,projectId,draftId,category,severity,description,evidenceJson,status,createdAt,updatedAt)
                 VALUES(?,?,?,?,?,?,?,?,?,?)",
                &[
                    json!(id()), json!(project), json!(draft), row["category"].clone(), row["severity"].clone(),
                    row["description"].clone(), evidence, row["status"].clone(), row["createdAt"].clone(), json!(at),
                ],
            )?;
            copied += 1;
        }
        Ok(json!({
            "draftCount": drafts.len(), "memoryCount": memory.len(), "memoryCitationsSkipped": dropped_citations,
            "issuesAdded": copied, "issuesSkipped": issues.len() - copied,
        }))
    }
}

fn decode<T: serde::de::DeserializeOwned>(row: &Value, field: &str) -> Option<T> {
    serde_json::from_str(row[field].as_str()?).ok()
}

fn row_id(row: &Value) -> Result<&str> {
    row["id"]
        .as_str()
        .ok_or_else(|| "历史方向内的记录缺少标识。".to_owned())
}

fn clear_original_reference(mut item: Value) -> Value {
    if let Some(fields) = item.as_object_mut() {
        fields.remove("sourceRelation");
        fields.remove("originalChapterRef");
    }
    item
}

fn valid_indices(rows: &[Value], first: i64) -> bool {
    let mut indices = HashSet::new();
    rows.iter().all(|row| {
        row["index"]
            .as_i64()
            .is_some_and(|n| n > 0 && first.checked_add(n).is_some() && indices.insert(n))
    })
}
