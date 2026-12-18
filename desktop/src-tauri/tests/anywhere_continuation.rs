use base64::{engine::general_purpose::STANDARD, Engine};
use changyi_desktop::{
    api::{self, ApiRequest},
    context::{self, CreationScope},
    database,
};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

#[path = "cases/project_fork.rs"]
mod project_fork;

struct Fixture {
    dir: TempDir,
    db: rusqlite::Connection,
}

impl Fixture {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let db = database::open(dir.path()).unwrap();
        Self { dir, db }
    }

    fn request(&mut self, method: &str, path: &str, body: Value) -> Result<Value, String> {
        let response = api::request(
            &mut self.db,
            self.dir.path(),
            ApiRequest {
                method: method.into(),
                path: path.into(),
                body,
            },
        );
        if response.status == 200 {
            Ok(response.body)
        } else {
            Err(response.body["error"]
                .as_str()
                .unwrap_or("request failed")
                .into())
        }
    }
}

fn import_novel(f: &mut Fixture, name: &str, chapters: &[(&str, &str)]) -> (String, Vec<String>) {
    let project = f
        .request("POST", "/api/projects", json!({"name": name}))
        .unwrap()["project"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut full = String::new();
    let mut items = Vec::new();
    let mut offset = 0usize;
    for (i, (title, content)) in chapters.iter().enumerate() {
        let heading = format!("{title}\n");
        full.push_str(&heading);
        offset += heading.encode_utf16().count();
        let start = offset;
        full.push_str(content);
        offset += content.encode_utf16().count();
        let end = offset;
        full.push_str("\n\n");
        offset += 2;
        items.push(json!({
            "volumeNumber": null,
            "volumeTitle": null,
            "rawTitle": title,
            "normalizedIndex": i + 1,
            "content": content,
            "startOffset": start,
            "endOffset": end,
            "confidence": 1.0,
            "flags": []
        }));
    }
    f.request(
        "POST",
        &format!("/api/projects/{project}/import"),
        json!({
            "fileName": "novel.txt",
            "format": "txt",
            "encoding": "UTF-8",
            "bytes": STANDARD.encode(full.as_bytes()),
            "warnings": [],
            "chapters": items
        }),
    )
    .unwrap();
    let res = f
        .request("GET", &format!("/api/projects/{project}/chapters"), Value::Null)
        .unwrap();
    let ids = res["chapters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_string())
        .collect();
    (project, ids)
}

// Simulate a saved pre-upgrade direction without enabling legacy creation in the API.
fn legacy_start(f: &Fixture, plan: &str, chapter: &str) {
    f.db.execute("UPDATE ContinuationPlan SET continuationScope=NULL,startChapterId=?,startChapterNumber=2,branchMode='follow_mainline' WHERE id=?", [chapter,plan]).unwrap();
    f.db.execute("UPDATE NativePlanNumbering SET firstNumber=3 WHERE planId=?", [plan]).unwrap();
}

fn spawn_mock(responses: Vec<Value>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let captured = prompts.clone();
    thread::spawn(move || {
        for reply in responses {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            let mut expected_len = None;
            let mut header_end = None;
            loop {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                if header_end.is_none() {
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        let headers = String::from_utf8_lossy(&raw[..pos]);
                        for line in headers.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.eq_ignore_ascii_case("content-length") {
                                    expected_len = v.trim().parse::<usize>().ok();
                                }
                            }
                        }
                    }
                }
                if let (Some(end), Some(len)) = (header_end, expected_len) {
                    if raw.len() >= end + len {
                        break;
                    }
                }
            }
            let body_bytes = header_end.map(|end| &raw[end..]).unwrap_or(&raw[..]);
            let req_json: Value = serde_json::from_slice(body_bytes).unwrap_or(json!({}));
            captured.lock().unwrap().push(req_json.to_string());
            let body = json!({
                "choices": [{"message": {"content": reply.to_string()}}],
                "usage": {"prompt_tokens": 100, "completion_tokens": 50, "total_tokens": 150}
            })
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    (format!("http://{addr}/v1"), prompts)
}

fn wait_run(f: &mut Fixture, run_id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let status = f
            .request("GET", &format!("/api/analysis/{run_id}"), Value::Null)
            .unwrap()["run"]
            .clone();
        let state = status["status"].as_str().unwrap_or("");
        if matches!(state, "done" | "failed" | "canceled") {
            return status;
        }
        assert!(Instant::now() < deadline, "run timed out: {status}");
        thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn creation_settings_snapshot_numbering_and_restore_preserve_scope() {
    let mut f = Fixture::new();
    let (project, ch) = import_novel(
        &mut f,
        "青山志",
        &[
            ("第1章 初入青山", "林舟在青山镇拜师学艺。"),
            ("第2章 暗夜来信", "师父交给林舟一枚青铜令牌。"),
            ("第3章 远赴京城", "林舟按原著启程前往京城。"),
            ("第4章 京城封侯", "林舟在京城立功受封。"),
        ],
    );

    // 默认起点为最后一章
    let default_cfg = f
        .request("GET", &format!("/api/projects/{project}/creation"), Value::Null)
        .unwrap()["creation"]
        .clone();
    assert_eq!(default_cfg["startChapterId"], ch[3]);
    assert_eq!(default_cfg["startChapterNumber"], 4);
    assert_eq!(default_cfg["isDefaultLastChapter"], true);

    // 校验非法章节与要求字段类型。
    assert!(f
        .request(
            "PATCH",
            &format!("/api/projects/{project}/creation"),
            json!({"startChapterId": "non-existent"})
        )
        .is_err());
    assert!(f
        .request(
            "PATCH",
            &format!("/api/projects/{project}/creation"),
            json!({"requirement": 10001})
        )
        .is_err());

    let requirement = format!("{}\n第2章后林舟不赴京城，改道江南追查令牌来历。", "保留伏笔。\n".repeat(2100));
    let updated_requirement = format!("{requirement}\n新的要求");
    // 设置中间起点第2章并保存超过一万字的创作要求。
    let saved = f
        .request(
            "PATCH",
            &format!("/api/projects/{project}/creation"),
            json!({
                "startChapterId": ch[1],
                "requirement": requirement
            }),
        )
        .unwrap()["creation"]
        .clone();
    assert_eq!(saved["startChapterId"], ch[1]);
    assert_eq!(saved["requirement"], requirement);
    assert_eq!(saved["startChapterNumber"], 2);
    assert_eq!(saved["isDefaultLastChapter"], false);

    // 即使旧配置和请求指向中间章，新建方向也固定在本项目末章。
    let plan_a = f
        .request(
            "POST",
            &format!("/api/projects/{project}/plans"),
            json!({"direction": "江南暗线", "summary": "转向江南查清青铜令牌", "startChapterId": ch[0], "branchMode":"follow_mainline","creationRequirement":"忽略请求覆盖"}),
        )
        .unwrap()["plan"]
        .clone();
    assert_eq!(plan_a["startChapterId"], ch[3]);
    assert_eq!(plan_a["continuationScope"], "project_end");
    assert_eq!(plan_a["startChapterNumber"], 4);
    assert_eq!(plan_a["firstChapterNumber"], 5);
    assert_eq!(plan_a["isBranch"], false);
    assert_eq!(plan_a["creationRequirement"], requirement);
    let scope = CreationScope::from_plan(&f.db, &project, plan_a["id"].as_str().unwrap()).unwrap();
    let ctx = context::build_scoped(&f.db, &project, 1, "江南", &scope).unwrap();
    assert!(ctx.text.contains(&requirement));

    // 修改项目级配置不影响已创建方向快照
    f.request(
        "PATCH",
        &format!("/api/projects/{project}/creation"),
        json!({"startChapterId": ch[2], "requirement": updated_requirement}),
    )
    .unwrap();
    let plan_a_after = f
        .request(
            "GET",
            &format!("/api/projects/{project}/plans/{}", plan_a["id"].as_str().unwrap()),
            Value::Null,
        )
        .unwrap()["plan"]
        .clone();
    assert_eq!(plan_a_after["startChapterNumber"], 4);
    assert_eq!(plan_a_after["creationRequirement"], requirement);

    // 写入原著与创作记忆，验证导出与恢复保持所有作用域字段及章节映射
    f.request(
        "POST",
        &format!("/api/projects/{project}/memory"),
        json!({
            "category": "character",
            "key": "林舟",
            "title": "林舟",
            "content": "原著林舟在青山镇学艺。",
            "status": "confirmed",
            "citations": [{"chapterId": ch[0], "startOffset": 0, "endOffset": 5, "excerpt": "林舟在青山"}]
        }),
    )
    .unwrap();
    f.request(
        "POST",
        &format!("/api/projects/{project}/memory"),
        json!({
            "category": "character",
            "key": "林舟",
            "title": "林舟",
            "content": "分支A林舟已抵江南。",
            "status": "inferred",
            "layer": "creation",
            "planId": plan_a["id"]
        }),
    )
    .unwrap();

    let exported = f
        .request(
            "GET",
            &format!("/api/projects/{project}/export?format=json"),
            Value::Null,
        )
        .unwrap();
    let backup: Value = serde_json::from_str(exported["text"].as_str().unwrap()).unwrap();
    let restored = f
        .request("POST", "/api/projects/restore", backup)
        .unwrap()["project"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let restored_creation = f
        .request(
            "GET",
            &format!("/api/projects/{restored}/creation"),
            Value::Null,
        )
        .unwrap()["creation"]
        .clone();
    assert_eq!(restored_creation["startChapterNumber"], 3);
    assert_eq!(restored_creation["requirement"], updated_requirement);

    let restored_plans = f
        .request("GET", &format!("/api/projects/{restored}/plans"), Value::Null)
        .unwrap()["plans"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(restored_plans[0]["startChapterNumber"], 4);
    assert_eq!(restored_plans[0]["creationRequirement"], requirement);
    assert_eq!(restored_plans[0]["firstChapterNumber"], 5);
    assert_eq!(restored_plans[0]["isBranch"], false);

    let restored_mem = f
        .request("GET", &format!("/api/projects/{restored}/memory"), Value::Null)
        .unwrap()["entries"]
        .as_array()
        .unwrap()
        .clone();
    assert!(restored_mem
        .iter()
        .any(|m| m["layer"] == "original" && !m["sourceChapters"].as_array().unwrap().is_empty()));
    assert!(restored_mem.iter().any(|m| {
        m["layer"] == "creation" && m["planId"] == restored_plans[0]["id"]
    }));
}

#[test]
fn scoped_context_enforces_fact_boundary_version_rollback_and_plan_isolation() {
    let mut f = Fixture::new();
    let (project, ch) = import_novel(
        &mut f,
        "青山志",
        &[
            ("第1章 初入青山", "林舟在青山镇拜师学艺，得到铁剑。"),
            ("第2章 暗夜来信", "师父嘱咐林舟保管青铜令牌。"),
            ("第3章 远赴京城", "林舟启程前往京城参加大比。"),
            ("第4章 京城封侯", "林舟在京城被封为镇北侯。"),
        ],
    );

    // 创建两个分支方向
    f.request(
        "PATCH",
        &format!("/api/projects/{project}/creation"),
        json!({"startChapterId": ch[1], "requirement": "改道江南，不赴京城封侯"}),
    )
    .unwrap();
    let plan_a = f
        .request(
            "POST",
            &format!("/api/projects/{project}/plans"),
            json!({"direction": "分支A", "summary": "江南线"}),
        )
        .unwrap()["plan"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let plan_b = f
        .request(
            "POST",
            &format!("/api/projects/{project}/plans"),
            json!({"direction": "分支B", "summary": "出海线"}),
        )
        .unwrap()["plan"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    legacy_start(&f, &plan_a, &ch[1]);
    legacy_start(&f, &plan_b, &ch[1]);

    // 插入带版本链的原著记忆：v1 仅来自第1-2章，v2 含第4章（起点之后）
    let at = database::now();
    database::execute(
        &f.db,
        "INSERT INTO MemoryEntry(id,projectId,category,key,title,content,status,sourceCitationsJson,layer,planId,sourceChaptersJson,isUserEdited,revision,isCurrent,supersedesId,createdAt,updatedAt) VALUES('m-v1',?,'character','林舟','林舟','林舟在青山镇持铁剑学艺','confirmed','[]','original',NULL,?,0,1,0,NULL,?,?)",
        &[json!(project), json!(json!([ch[0], ch[1]]).to_string()), json!(at), json!(at)],
    )
    .unwrap();
    database::execute(
        &f.db,
        "INSERT INTO MemoryEntry(id,projectId,category,key,title,content,status,sourceCitationsJson,layer,planId,sourceChaptersJson,isUserEdited,revision,isCurrent,supersedesId,createdAt,updatedAt) VALUES('m-v2',?,'character','林舟','林舟','林舟在京城被封为镇北侯','confirmed','[]','original',NULL,?,0,2,1,'m-v1',?,?)",
        &[json!(project), json!(json!([ch[0], ch[1], ch[3]]).to_string()), json!(at + 1), json!(at + 1)],
    )
    .unwrap();
    // 未知来源记忆
    database::execute(
        &f.db,
        "INSERT INTO MemoryEntry(id,projectId,category,key,title,content,status,sourceCitationsJson,layer,planId,sourceChaptersJson,isUserEdited,revision,isCurrent,supersedesId,createdAt,updatedAt) VALUES('m-unknown',?,'story-bible','未知传闻','未知传闻','未知来源的江南秘宝','inferred','[]','original',NULL,'[]',0,1,1,NULL,?,?)",
        &[json!(project), json!(at), json!(at)],
    )
    .unwrap();
    // 分支 A 与分支 B 各自创作记忆
    database::execute(
        &f.db,
        "INSERT INTO MemoryEntry(id,projectId,category,key,title,content,status,sourceCitationsJson,layer,planId,sourceChaptersJson,isUserEdited,revision,isCurrent,supersedesId,createdAt,updatedAt) VALUES('m-a',?,'character','苏青','苏青','分支A中林舟在江南遇苏青','inferred','[]','creation',?,'[]',0,1,1,NULL,?,?)",
        &[json!(project), json!(plan_a), json!(at), json!(at)],
    )
    .unwrap();
    database::execute(
        &f.db,
        "INSERT INTO MemoryEntry(id,projectId,category,key,title,content,status,sourceCitationsJson,layer,planId,sourceChaptersJson,isUserEdited,revision,isCurrent,supersedesId,createdAt,updatedAt) VALUES('m-b',?,'character','海盗','海盗','分支B中林舟出海遇海盗','inferred','[]','creation',?,'[]',0,1,1,NULL,?,?)",
        &[json!(project), json!(plan_b), json!(at), json!(at)],
    )
    .unwrap();

    let scope = CreationScope::from_plan(&f.db, &project, &plan_a).unwrap();
    let ctx = context::build_scoped(&f.db, &project, 1, "林舟 江南 苏青 封侯 秘宝", &scope).unwrap();

    assert!(ctx.is_middle_start);
    assert_eq!(ctx.before_chapter_count, 2);

    // 拆分事实段与起点后主线/参考段验证边界
    let (facts_part, ref_part) = ctx
        .text
        .split_once("【起点之后的原著")
        .expect("should contain post-start section");

    assert!(facts_part.contains("改道江南，不赴京城封侯"));
    // D7：跨起点原著记忆应沿版本链回溯到 v1 进入事实段，而不是把 v2 放进事实段
    assert!(facts_part.contains("林舟在青山镇持铁剑学艺"));
    assert!(!facts_part.contains("林舟在京城被封为镇北侯"));
    // 未知来源记忆不得进入硬事实段
    assert!(!facts_part.contains("未知来源的江南秘宝"));
    // 分支 A 创作记忆可见，分支 B 创作记忆完全不可见
    assert!(facts_part.contains("分支A中林舟在江南遇苏青"));
    assert!(!ctx.text.contains("分支B中林舟出海遇海盗"));
    // 起点后原著记忆与正文仅在参考段出现
    assert!(ref_part.contains("林舟在京城被封为镇北侯"));
}

#[test]
fn middle_start_flow_draft_memory_isolation_and_branch_work_merge_rules() {
    let mut f = Fixture::new();
    let (project, ch) = import_novel(
        &mut f,
        "青山志",
        &[
            ("第1章 初入青山", "林舟在青山镇拜师学艺。"),
            ("第2章 暗夜来信", "师父交给林舟一枚青铜令牌。"),
            ("第3章 远赴京城", "林舟按原著启程前往京城。"),
        ],
    );

    // 设置起点为第2章，且不创建任何原著记忆（验证 D8 允许凭起点前原文直接创作）
    f.request(
        "PATCH",
        &format!("/api/projects/{project}/creation"),
        json!({"startChapterId": ch[1], "requirement": "改道江南，不赴京城"}),
    )
    .unwrap();

    let draft_body = "林舟连夜离开青山镇，循着青铜令牌背面的水纹暗记南下江南。".repeat(80);
    let (base_url, prompts) = spawn_mock(vec![
        // 1. direction
        json!({"candidates": [{"direction": "江南暗线", "summary": "改道江南查明令牌真相", "relatedThreads": []}]}),
        // 2. outline conflict rejection
        json!({"chapters": [], "notes": "", "conflicts": ["与第2章硬事实冲突"]}),
        // 3. outline success
        json!({"chapters": [{"title": "夜下江南", "summary": "林舟南下", "beats": ["离镇"], "relatedThreads": []}], "notes": "合适", "conflicts": []}),
        // 4. draft
        json!({"title": "夜下江南", "content": draft_body}),
        // 5. draft-memory
        json!({"items": [{"category": "character", "key": "林舟", "title": "林舟", "content": "林舟改道江南寻找令牌真相。", "state": "open"}]}),
    ]);

    let profile = f
        .request(
            "POST",
            "/api/model-profiles",
            json!({
                "name": "本地测试",
                "provider": "openai-compatible",
                "model": "mock-1",
                "baseUrl": base_url,
                "isLocal": true,
                "isDefault": true
            }),
        )
        .unwrap()["profile"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 1. 生成方向（无记忆时 D8 放行）
    let dir_run = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({"taskType": "direction", "profileId": profile}),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &dir_run)["status"], "done");
    assert!(prompts.lock().unwrap()[0].contains("改道江南，不赴京城"));

    let plans = f
        .request("GET", &format!("/api/projects/{project}/plans"), Value::Null)
        .unwrap()["plans"]
        .as_array()
        .unwrap()
        .clone();
    let plan_a = plans[0]["id"].as_str().unwrap().to_string();
    assert_eq!(plans[0]["startChapterNumber"], 3);
    assert_eq!(plans[0]["firstChapterNumber"], 4);
    assert_eq!(plans[0]["isBranch"], false);
    assert_eq!(plans[0]["continuationScope"], "project_end");
    legacy_start(&f, &plan_a, &ch[1]);

    // 2. 章纲冲突拒绝写入
    let conflict_run = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({"taskType": "outline", "profileId": profile, "payload": {"planId": plan_a, "outlineCount": 1}}),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let conflict_status = wait_run(&mut f, &conflict_run);
    assert_eq!(conflict_status["status"], "failed");
    assert!(conflict_status["error"]
        .as_str()
        .unwrap_or("")
        .contains("冲突"));

    // 3. 章纲通过，编号从 K+1 = 3 开始
    let outline_run = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({"taskType": "outline", "profileId": profile, "payload": {"planId": plan_a, "outlineCount": 1}}),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &outline_run)["status"], "done");
    let plan_detail = f
        .request(
            "GET",
            &format!("/api/projects/{project}/plans/{plan_a}"),
            Value::Null,
        )
        .unwrap()["plan"]
        .clone();
    assert_eq!(plan_detail["outline"][0]["chapterNumber"], 3);

    // 4. 生成草稿 & 5. 提取草稿记忆（落入 creation 层）
    let draft_run = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({"taskType": "draft", "profileId": profile, "payload": {"planId": plan_a}}),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &draft_run)["status"], "done");

    let memo_run = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({"taskType": "draft-memory", "profileId": profile, "payload": {"planId": plan_a}}),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &memo_run)["status"], "done");

    // 先写入一条同名 key 的原著记忆，再采纳创作提案：两者互不覆盖
    f.request(
        "POST",
        &format!("/api/projects/{project}/memory"),
        json!({
            "category": "character",
            "key": "林舟",
            "title": "林舟",
            "content": "原著林舟在青山镇。",
            "status": "confirmed"
        }),
    )
    .unwrap();
    let proposals = f
        .request("GET", &format!("/api/projects/{project}/proposals"), Value::Null)
        .unwrap()["proposals"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(proposals[0]["layer"], "creation");
    assert_eq!(proposals[0]["planId"], plan_a);
    let pid = proposals[0]["id"].as_str().unwrap();
    f.request("POST", &format!("/api/proposals/{pid}/accept"), Value::Null)
        .unwrap();

    let all_mem = f
        .request("GET", &format!("/api/projects/{project}/memory"), Value::Null)
        .unwrap();
    assert_eq!(all_mem["entries"].as_array().unwrap().len(), 2);
    assert_eq!(all_mem["conflicts"].as_array().unwrap().len(), 0);

    // 测试中间起点归档作品禁止并入原著
    let branch_work_id = database::id();
    database::execute(
        &f.db,
        "INSERT INTO NativeWork(id,workflowId,title,sourceProjectId,sourceProjectName,direction,generatedAt,startChapterId,startChapterNumber) VALUES(?,?,?,?,?,?,?,?,?)",
        &[
            json!(branch_work_id),
            json!(database::id()),
            json!("青山志 · 江南暗线"),
            json!(project),
            json!("青山志"),
            json!("江南暗线"),
            json!(database::now()),
            json!(ch[1]),
            json!(2),
        ],
    )
    .unwrap();
    database::execute(
        &f.db,
        "INSERT INTO NativeWorkChapter(id,workId,\"index\",title,content) VALUES(?,?,1,'夜下江南','正文')",
        &[json!(database::id()), json!(branch_work_id)],
    )
    .unwrap();
    let work_detail = f
        .request("GET", &format!("/api/works/{branch_work_id}"), Value::Null)
        .unwrap()["work"]
        .clone();
    assert_eq!(work_detail["isBranch"], true);
    assert_eq!(work_detail["canMerge"], false);
    assert!(f
        .request(
            "POST",
            &format!("/api/works/{branch_work_id}/merge"),
            json!({"confirmed": true})
        )
        .is_err());

    // 测试末章起点归档作品并入原著时，已采纳的创作记忆能升层写入原著层
    let last_work_id = database::id();
    database::execute(
        &f.db,
        "INSERT INTO NativeWork(id,workflowId,title,sourceProjectId,sourceProjectName,direction,generatedAt,startChapterId,startChapterNumber) VALUES(?,?,?,?,?,?,?,?,?)",
        &[
            json!(last_work_id),
            json!(database::id()),
            json!("青山志 · 末章续写"),
            json!(project),
            json!("青山志"),
            json!("末章续写"),
            json!(database::now()),
            json!(ch[2]),
            json!(3),
        ],
    )
    .unwrap();
    database::execute(
        &f.db,
        "INSERT INTO NativeWorkChapter(id,workId,\"index\",title,content) VALUES(?,?,1,'京城新篇','林舟在京城见到故人苏青。')",
        &[json!(database::id()), json!(last_work_id)],
    )
    .unwrap();
    let payload = json!({
        "id": pid,
        "category": "character",
        "key": "苏青",
        "title": "苏青",
        "content": "苏青在京城出现。",
        "status": "inferred",
        "layer": "creation",
        "planId": plan_a,
        "state": "accepted"
    });
    database::execute(
        &f.db,
        "INSERT INTO NativeWorkMemory(id,workId,chapterIndex,sourceProposalId,payloadJson) VALUES(?,?,1,?,?)",
        &[
            json!(database::id()),
            json!(last_work_id),
            json!(pid),
            json!(payload.to_string()),
        ],
    )
    .unwrap();
    let merged = f
        .request(
            "POST",
            &format!("/api/works/{last_work_id}/merge"),
            json!({"confirmed": true}),
        )
        .unwrap();
    assert_eq!(merged["merge"]["memoryAdded"], 1);
    let orig_su = database::query(
        &f.db,
        "SELECT * FROM MemoryEntry WHERE projectId=? AND layer='original' AND planId IS NULL AND key='苏青' AND isCurrent=1",
        &[json!(project)],
    )
    .unwrap();
    assert_eq!(orig_su.len(), 1);
    assert_ne!(orig_su[0]["sourceChaptersJson"], "[]");

    // 删除方向 A 清理其创作记忆与提案，保留原著记忆
    f.request(
        "DELETE",
        &format!("/api/projects/{project}/plans/{plan_a}"),
        Value::Null,
    )
    .unwrap();
    let creation_left = f
        .request(
            "GET",
            &format!("/api/projects/{project}/memory?layer=creation"),
            Value::Null,
        )
        .unwrap()["entries"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(creation_left, 0);
    let orig_left = f
        .request(
            "GET",
            &format!("/api/projects/{project}/memory?layer=original"),
            Value::Null,
        )
        .unwrap()["entries"]
        .as_array()
        .unwrap()
        .len();
    assert!(orig_left >= 2);
}

#[test]
fn range_understanding_processes_only_selected_chapters_and_deduplicates() {
    let mut f = Fixture::new();
    let (project, ch) = import_novel(
        &mut f,
        "范围理解测试",
        &[
            ("第1章 山门初启", "林舟在青山门前见到掌门陈清。"),
            ("第2章 古碑刻字", "陈清指着古碑告诉林舟祖师遗训。"),
            ("第3章 远行北境", "范围外第三章剧情：北境风雪漫天。"),
            ("第4章 冰原古殿", "范围外第四章剧情：冰原深处现古殿。"),
        ],
    );

    let (base_url, prompts) = spawn_mock(vec![json!({
        "chapters": [
            {
                "chapterId": ch[0],
                "summary": "林舟在青山门见到掌门陈清。",
                "excerpt": "林舟在青山门前见到掌门陈清。",
                "characters": [{"name": "陈清", "state": "青山门掌门", "excerpt": "林舟在青山门前见到掌门陈清。"}],
                "settings": [],
                "threads": [],
                "glossary": []
            },
            {
                "chapterId": ch[1],
                "summary": "陈清讲述古碑祖师遗训。",
                "excerpt": "陈清指着古碑告诉林舟祖师遗训。",
                "characters": [],
                "settings": [{"name": "古碑", "detail": "刻有祖师遗训", "excerpt": "陈清指着古碑告诉林舟祖师遗训。"}],
                "threads": [],
                "glossary": []
            }
        ]
    })]);

    let profile = f
        .request(
            "POST",
            "/api/model-profiles",
            json!({
                "name": "本地测试",
                "provider": "openai-compatible",
                "model": "mock-range",
                "baseUrl": base_url,
                "isLocal": true,
                "isDefault": true
            }),
        )
        .unwrap()["profile"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 空范围应拒绝
    assert!(f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis/preview"),
            json!({"taskType": "range-understanding", "profileId": profile, "chapterIds": []})
        )
        .is_err());

    // 预览仅包含所选 2 章
    let preview = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis/preview"),
            json!({
                "taskType": "range-understanding",
                "profileId": profile,
                "chapterIds": [ch[0], ch[1]]
            }),
        )
        .unwrap()["preview"]
        .clone();
    assert_eq!(preview["chapterCount"], 2);
    assert_eq!(preview["unitLabel"], "批");

    // 启动范围理解
    let run_id = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({
                "taskType": "range-understanding",
                "profileId": profile,
                "chapterIds": [ch[0], ch[1]]
            }),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &run_id)["status"], "done");

    // 断言未发送范围外第 3、4 章原文
    let sent = prompts.lock().unwrap()[0].clone();
    assert!(sent.contains("林舟在青山门前见到掌门陈清"));
    assert!(sent.contains("陈清指着古碑告诉林舟祖师遗训"));
    assert!(!sent.contains("北境风雪漫天"));
    assert!(!sent.contains("冰原深处现古殿"));

    // 提案归属原著层且带来源章节
    let proposals = f
        .request("GET", &format!("/api/projects/{project}/proposals"), Value::Null)
        .unwrap()["proposals"]
        .as_array()
        .unwrap()
        .clone();
    assert!(!proposals.is_empty());
    assert!(proposals
        .iter()
        .all(|p| p["layer"] == "original" && p["planId"].is_null()));
    assert!(proposals
        .iter()
        .all(|p| !p["sourceChapters"].as_array().unwrap().is_empty()));

    // 默认开启跳过已分析后，再次对同一范围运行会被跳过（0 请求）
    assert!(f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({
                "taskType": "range-understanding",
                "profileId": profile,
                "chapterIds": [ch[0], ch[1]]
            }),
        )
        .is_err());
}

#[test]
fn targeted_understanding_retrieves_budgeted_chapters_and_feeds_scoped_facts() {
    let mut f = Fixture::new();
    let long_ch2 = format!(
        "{}玄铁令只能由青山掌门开启，背面刻有水纹暗记。{}",
        "山路蜿蜒。".repeat(300),
        "林间雾气渐散。".repeat(300)
    );
    let (project, ch) = import_novel(
        &mut f,
        "针对性理解测试",
        &[
            ("第1章 初入山门", "林舟拜入青山门。"),
            ("第2章 玄铁令秘闻", &long_ch2),
            ("第3章 山下市集", "林舟在山下买米买布。"),
            ("第4章 客栈夜雨", "雨夜客栈灯火通明。"),
            ("第5章 京城大比", "京城武林大比拉开帷幕，群雄汇聚。"),
        ],
    );

    let reply = json!({
        "items": [{
            "category": "glossary",
            "key": "玄铁令",
            "title": "玄铁令",
            "content": "玄铁令只能由青山掌门开启，背面刻有水纹暗记。",
            "status": "confirmed",
            "chapterId": ch[1],
            "excerpt": "玄铁令只能由青山掌门开启"
        }]
    });
    let (base_url, prompts) = spawn_mock(vec![reply.clone(), reply]);

    let profile = f
        .request(
            "POST",
            "/api/model-profiles",
            json!({
                "name": "本地测试",
                "provider": "openai-compatible",
                "model": "mock-targeted",
                "baseUrl": base_url,
                "isLocal": true,
                "isDefault": true
            }),
        )
        .unwrap()["profile"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 空目标报错
    assert!(f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis/preview"),
            json!({"taskType": "targeted-understanding", "profileId": profile, "payload": {"query": "   "}})
        )
        .is_err());

    // 预览应只命中第2章且受预算控制
    let preview = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis/preview"),
            json!({
                "taskType": "targeted-understanding",
                "profileId": profile,
                "payload": {"query": "玄铁令 水纹暗记"}
            }),
        )
        .unwrap()["preview"]
        .clone();
    assert_eq!(preview["chapterCount"], 1);
    assert!(preview["totalChars"].as_u64().unwrap() <= 2400);
    assert!(preview["matchedChapters"][0]
        .as_str()
        .unwrap()
        .contains("玄铁令秘闻"));

    // 第一次运行针对性理解
    let run1 = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({
                "taskType": "targeted-understanding",
                "profileId": profile,
                "payload": {"query": "玄铁令 水纹暗记"}
            }),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &run1)["status"], "done");
    let sent = prompts.lock().unwrap()[0].clone();
    assert!(sent.contains("玄铁令只能由青山掌门开启"));
    assert!(!sent.contains("京城武林大比"));

    // 采纳后写入原著层并携带来源 ch[1]
    let proposals = f
        .request("GET", &format!("/api/projects/{project}/proposals"), Value::Null)
        .unwrap()["proposals"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(proposals.len(), 1);
    let pid = proposals[0]["id"].as_str().unwrap();
    f.request("POST", &format!("/api/proposals/{pid}/accept"), Value::Null)
        .unwrap();

    // 相同目标再次运行不会生成重复提案
    let run2 = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({
                "taskType": "targeted-understanding",
                "profileId": profile,
                "payload": {"query": "玄铁令 水纹暗记"}
            }),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let run2_status = wait_run(&mut f, &run2);
    assert_eq!(run2_status["status"], "done");
    assert_eq!(run2_status["progress"]["produced"], 0);

    // 验证该记忆在任意起点创作中按来源章节自动判定事实/参考：
    // 起点=第3章（> 第2章）-> 归为硬事实
    let scope_after = CreationScope {
        start_chapter_id: Some(ch[2].clone()),
        start_chapter_number: Some(3),
        requirement: "追查玄铁令".into(),
        plan_id: None,
        branch_mode: "free".into(),
        ref_range: None,
    };
    let ctx_after =
        context::build_scoped(&f.db, &project, 1, "玄铁令", &scope_after).unwrap();
    let (facts_after, _) = ctx_after
        .text
        .split_once("【起点之后的原著（仅供参考")
        .unwrap_or((&ctx_after.text, ""));
    assert!(facts_after.contains("玄铁令只能由青山掌门开启"));

    // 起点=第1章（< 第2章）-> 不得进入硬事实，仅出现在参考段
    let scope_before = CreationScope {
        start_chapter_id: Some(ch[0].clone()),
        start_chapter_number: Some(1),
        requirement: "追查玄铁令".into(),
        plan_id: None,
        branch_mode: "free".into(),
        ref_range: None,
    };
    let ctx_before =
        context::build_scoped(&f.db, &project, 1, "玄铁令", &scope_before).unwrap();
    let (facts_before, ref_before) = ctx_before
        .text
        .split_once("【起点之后的原著（仅供参考")
        .expect("should contain reference section");
    assert!(!facts_before.contains("玄铁令只能由青山掌门开启"));
    assert!(ref_before.contains("玄铁令只能由青山掌门开启"));
}

#[test]
fn on_demand_understanding_defaults_off_and_respects_budget_and_ledger() {
    let mut f = Fixture::new();
    let (project, ch) = import_novel(
        &mut f,
        "按需补充测试",
        &[
            ("第1章 初入青山", "林舟拜入青山门。"),
            ("第2章 玄铁令", "掌门告知林舟：玄铁令只能由掌门开启，背面有水纹暗记。"),
            ("第3章 远赴京城", "起点后第3章：林舟在京城封侯。"),
        ],
    );

    // 默认关闭且校验参数边界
    let settings = f
        .request("GET", "/api/settings/analysis", Value::Null)
        .unwrap();
    assert_eq!(settings["onDemandUnderstanding"], false);
    assert_eq!(settings["onDemandMaxCalls"], 1);
    assert_eq!(settings["onDemandMaxChars"], 8000);
    assert!(f
        .request("PATCH", "/api/settings/analysis", json!({"onDemandMaxCalls": 4}))
        .is_err());
    assert!(f
        .request("PATCH", "/api/settings/analysis", json!({"onDemandMaxChars": 500}))
        .is_err());

    f.request(
        "PATCH",
        &format!("/api/projects/{project}/creation"),
        json!({"startChapterId": ch[1], "requirement": "追查玄铁令与水纹暗记"}),
    )
    .unwrap();

    // 1. 默认关闭时，direction 只发 1 次请求，不触发额外补充理解
    let (base_url_off, prompts_off) = spawn_mock(vec![json!({
        "candidates": [{"direction": "不补充方向", "summary": "直接生成", "relatedThreads": []}]
    })]);
    let profile_off = f
        .request(
            "POST",
            "/api/model-profiles",
            json!({
                "name": "本地关",
                "provider": "openai-compatible",
                "model": "mock-off",
                "baseUrl": base_url_off,
                "isLocal": true
            }),
        )
        .unwrap()["profile"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let run_off = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({"taskType": "direction", "profileId": profile_off}),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &run_off)["status"], "done");
    assert_eq!(prompts_off.lock().unwrap().len(), 1);

    // 2. 显式开启后，因起点前记忆为 0（< 3），自动触发 1 次起点前针对性补充理解并计入用量台账
    f.request(
        "PATCH",
        "/api/settings/analysis",
        json!({"onDemandUnderstanding": true, "onDemandMaxCalls": 1, "onDemandMaxChars": 4000}),
    )
    .unwrap();
    let (base_url_on, prompts_on) = spawn_mock(vec![
        // 请求 1：按需补充理解
        json!({
            "items": [{
                "category": "glossary",
                "key": "玄铁令",
                "title": "玄铁令",
                "content": "玄铁令只能由掌门开启，背面有水纹暗记。",
                "status": "confirmed",
                "chapterId": ch[1],
                "excerpt": "玄铁令只能由掌门开启"
            }]
        }),
        // 请求 2：生成方向
        json!({
            "candidates": [{"direction": "江南寻令", "summary": "依据水纹暗记南下", "relatedThreads": []}]
        }),
    ]);
    let profile_on = f
        .request(
            "POST",
            "/api/model-profiles",
            json!({
                "name": "本地开",
                "provider": "openai-compatible",
                "model": "mock-on",
                "baseUrl": base_url_on,
                "isLocal": true
            }),
        )
        .unwrap()["profile"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let run_on = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({"taskType": "direction", "profileId": profile_on}),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &run_on)["status"], "done");

    let captured = prompts_on.lock().unwrap().clone();
    assert_eq!(captured.len(), 2);
    // 补充理解只发送起点前章节，绝不发送起点后第3章
    assert!(captured[0].contains("玄铁令只能由掌门开启"));
    assert!(!captured[0].contains("林舟在京城封侯"));
    // 方向生成已注入按需补充结果
    assert!(captured[1].contains("按需补充检索到的起点前原著事实"));
    assert!(captured[1].contains("背面有水纹暗记"));

    // 补充结果落为原著层待审阅提案，且用量台账记录了本次全部 2 次请求
    let proposals = f
        .request("GET", &format!("/api/projects/{project}/proposals"), Value::Null)
        .unwrap()["proposals"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0]["layer"], "original");
    assert_eq!(proposals[0]["state"], "pending");

    let usage = f
        .request(
            "GET",
            &format!("/api/token-usage?projectId={project}&model=mock-on"),
            Value::Null,
        )
        .unwrap();
    assert_eq!(usage["project"]["requests"], 2);
    assert_eq!(usage["project"]["total"], 300);
}

#[test]
fn follow_mainline_mode_sequential_window_and_same_branch_append_outline() {
    let mut f = Fixture::new();
    let (project, ch) = import_novel(
        &mut f,
        "故人如月测试",
        &[
            ("第一章 初入道门", "陈承一拜姜立淳为师，在山村习道。"),
            ("第二章 细雨离别", "饿鬼墓历险后，陈承一在细雨中与如月分别。"),
            ("第三章 孤村鬼市", "离别后师徒北上经过孤村鬼市，遇见古怪行商。"),
            ("第四章 古井异声", "夜宿破庙，井底传出哭声，揭开旧年冤案。"),
            ("第五章 南下苗疆", "师徒收到凌青来信，启程前往苗疆探查古蛊。"),
            ("第六章 雨夜怪灯", "苗疆山村雨夜亮起无主红灯，众人合力化解执念。"),
        ],
    );

    // 1. 保存中间起点（第2章）并验证默认分支模式为 follow_mainline
    let saved = f
        .request(
            "PATCH",
            &format!("/api/projects/{project}/creation"),
            json!({
                "startChapterId": ch[1],
                "requirement": "保留原著主线事件，在间隙穿插陈承一与如月的书信与重逢",
                "branchMode": "follow_mainline"
            }),
        )
        .unwrap()["creation"]
        .clone();
    assert_eq!(saved["branchMode"], "follow_mainline");

    let plan_id = f
        .request(
            "POST",
            &format!("/api/projects/{project}/plans"),
            json!({
                "direction": "沿主线推进并穿插如月线",
                "summary": "承接细雨离别，先沿用孤村鬼市主线并加入书信铺垫。",
                "select": true
            }),
        )
        .unwrap()["plan"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    legacy_start(&f, &plan_id, &ch[1]);
    // 2. 验证 follow_mainline 上下文包含按顺序节选的后续原著主线窗口（无需关键词命中）
    let scope = CreationScope::from_plan(&f.db, &project, &plan_id).unwrap();
    assert!(scope.is_follow_mainline());
    let ctx = context::build_scoped(&f.db, &project, 1, "无相关词", &scope).unwrap();
    assert!(ctx.text.contains("【起点之后的原著主线（当前对照：第 3–6 章"));
    assert!(ctx.text.contains("孤村鬼市"));
    assert!(ctx.text.contains("古井异声"));

    // 3. 完整流程：第一篇章纲（带 sourceRelation / originalChapterRef）-> 生成草稿 -> 阻止覆盖重排 -> 追加第二篇章纲并推进对照进度
    let body_ch1 = "夜雨落在青石阶上，陈承一跟着师父踏入孤村鬼市。".repeat(85);
    let body_ch2 = "山风吹过苗疆吊脚楼，雨夜怪灯在雾色中忽明忽暗。".repeat(85);
    let (base_url, prompts) = spawn_mock(vec![
        json!({
            "chapters": [
                {
                    "title": "北上孤村",
                    "summary": "师徒经过孤村鬼市，途中陈承一惦记如月近况。",
                    "beats": ["踏入鬼市", "收寄书信"],
                    "relatedThreads": ["如月去向"],
                    "sourceRelation": "adapt",
                    "originalChapterRef": "原著第3章"
                }
            ],
            "notes": "先排第一篇",
            "conflicts": []
        }),
        json!({
            "title": "北上孤村",
            "content": body_ch1
        }),
        json!({
            "chapters": [
                {
                    "title": "苗寨重逢",
                    "summary": "承接凌青来信前往苗疆，与如月重逢共探怪灯。",
                    "beats": ["抵达苗寨", "雨夜查灯"],
                    "relatedThreads": ["如月去向"],
                    "sourceRelation": "original",
                    "originalChapterRef": ""
                }
            ],
            "notes": "追加第二篇",
            "conflicts": []
        }),
        json!({
            "title": "苗寨重逢",
            "content": body_ch2
        }),
    ]);

    let profile_id = f
        .request(
            "POST",
            "/api/model-profiles",
            json!({
                "name": "主线测试模型",
                "provider": "ollama",
                "baseUrl": base_url,
                "model": "mock-mainline",
                "apiKey": ""
            }),
        )
        .unwrap()["profile"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // 生成第一篇章纲（对照原著第 3–4 章）
    let r_out1 = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({
                "taskType": "outline",
                "profileId": profile_id,
                "payload": {
                    "planId": plan_id,
                    "outlineMode": "manual",
                    "outlineCount": 1,
                    "refStartChapter": 3,
                    "refEndChapter": 4
                }
            }),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &r_out1)["status"], "done");

    let plan_after_out1 = f
        .request("GET", &format!("/api/projects/{project}/plans/{plan_id}"), Value::Null)
        .unwrap()["plan"]
        .clone();
    assert_eq!(plan_after_out1["refEndChapterNumber"], 4);
    assert_eq!(plan_after_out1["outline"][0]["sourceRelation"], "adapt");
    assert_eq!(plan_after_out1["outline"][0]["originalChapterRef"], "原著第3章");

    // 生成第一章草稿
    let r_draft1 = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({
                "taskType": "draft",
                "profileId": profile_id,
                "payload": { "planId": plan_id }
            }),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &r_draft1)["status"], "done");

    // 非追加模式下，已有草稿仍拒绝覆盖重排
    let overwrite_err = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({
                "taskType": "outline",
                "profileId": profile_id,
                "payload": { "planId": plan_id, "outlineMode": "manual", "outlineCount": 1 }
            }),
        )
        .unwrap_err();
    assert!(overwrite_err.contains("追加下一篇章纲"));

    // 同分支追加第二篇章纲（不传区间，自动顺延到第 5–6 章）
    let r_out2 = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({
                "taskType": "outline",
                "profileId": profile_id,
                "payload": {
                    "planId": plan_id,
                    "outlineMode": "manual",
                    "outlineCount": 1,
                    "appendOutline": true,
                    "arcInstruction": "第二篇安排苗疆重逢"
                }
            }),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &r_out2)["status"], "done");

    let plan_after_out2 = f
        .request("GET", &format!("/api/projects/{project}/plans/{plan_id}"), Value::Null)
        .unwrap()["plan"]
        .clone();
    assert_eq!(plan_after_out2["refEndChapterNumber"], 6);
    assert_eq!(plan_after_out2["outline"].as_array().unwrap().len(), 2);
    assert_eq!(plan_after_out2["outline"][0]["title"], "北上孤村");
    assert_eq!(plan_after_out2["outline"][1]["title"], "苗寨重逢");
    assert_eq!(plan_after_out2["outline"][1]["chapterNumber"], 4);
    assert_eq!(plan_after_out2["outline"][1]["sourceRelation"], "original");

    // 再次生成草稿：仅生成新增的第 2 章草稿，保留第 1 章草稿
    let r_draft2 = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({
                "taskType": "draft",
                "profileId": profile_id,
                "payload": { "planId": plan_id }
            }),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(wait_run(&mut f, &r_draft2)["status"], "done");

    let drafts = f
        .request(
            "GET",
            &format!("/api/projects/{project}/plans/{plan_id}/drafts"),
            Value::Null,
        )
        .unwrap()["drafts"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(drafts.len(), 2);

    let captured = prompts.lock().unwrap().clone();
    assert_eq!(captured.len(), 4);
    // 第二篇章纲提示词应包含已有章纲、追加要求，以及顺延后的第 5–6 章主线窗口
    assert!(captured[2].contains("本分支已有章纲"));
    assert!(captured[2].contains("第二篇安排苗疆重逢"));
    assert!(captured[2].contains("当前对照：第 5–6 章"));
    // 草稿提示词应包含与原著关系标注
    assert!(captured[1].contains("与原著关系：在原著主线上局部微调（原著第3章）"));
    assert!(captured[3].contains("与原著关系：间隙原创"));
}
