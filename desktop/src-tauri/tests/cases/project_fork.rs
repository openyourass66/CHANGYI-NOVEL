use super::{import_novel, legacy_start, spawn_mock, wait_run, Fixture};
use changyi_desktop::database;
use serde_json::{json, Value};
use std::fs;

fn export(f: &mut Fixture, project: &str) -> Value {
    let res = f
        .request(
            "GET",
            &format!("/api/projects/{project}/export?format=json"),
            Value::Null,
        )
        .unwrap();
    let mut backup: Value = serde_json::from_str(res["text"].as_str().unwrap()).unwrap();
    backup.as_object_mut().unwrap().remove("exportedAt");
    backup
}

#[test]
fn historical_direction_copies_a_resumable_isolated_snapshot() {
    let mut f = Fixture::new();
    let (source, chapters) = import_novel(
        &mut f,
        "旧书",
        &[
            ("第一章 路口", "原著前情"),
            ("第二章 渡口", "🌙渡口"),
            ("第三章 封侯", "ORIGINAL_FUTURE"),
        ],
    );
    let source_path = format!("/api/projects/{source}");
    let result = f
        .request(
            "POST",
            &format!("{source_path}/plans"),
            json!({"direction":"江南旧稿","summary":"沿水路南下"}),
        )
        .unwrap();
    let plan = result["plan"]["id"].as_str().unwrap();
    legacy_start(&f, plan, &chapters[1]);
    let outline = json!({"index":1,"title":"过江","summary":"林舟过江","sourceRelation":"adapt","originalChapterRef":"LEGACY_REF","beats":[],"relatedThreads":[]});
    f.db.execute(
        "UPDATE ContinuationPlan SET creationRequirement='继续南下',refEndChapterNumber=3,outlineJson=? WHERE id=?",
        [json!([outline]).to_string(), plan.to_owned()],
    ).unwrap();
    let other = f
        .request(
            "POST",
            &format!("{source_path}/plans"),
            json!({"direction":"OTHER_PLAN","summary":"另一方向"}),
        )
        .unwrap();
    let other = other["plan"]["id"].as_str().unwrap();
    for (draft, owner, index, body) in [
        ("old-draft", plan, 1, "林舟过江。"),
        ("next-draft", plan, 2, "林舟下船。"),
        ("other-draft", other, 1, "OTHER_DRAFT"),
    ] {
        f.db.execute(
            "INSERT INTO DraftChapter(id,projectId,planId,\"index\",title,content,outlineItemJson,continuityCheckJson,memoryUpdateStatus,updatedAt)
             VALUES(?,?,?,?,'过江',?,?,?,'pending',1)",
            rusqlite::params![draft, source, owner, index, body, outline.to_string(), r#"{"runId":"old-run"}"#],
        ).unwrap();
    }
    for (entry, owner, content, current, previous) in [
        ("prior", plan, "旧版创作记忆", false, None),
        ("current", plan, "分支已在渡口找到信物", true, Some("prior")),
        ("unrelated", other, "OTHER_MEMORY", true, None),
    ] {
        f.db.execute(
            "INSERT INTO MemoryEntry(id,projectId,planId,layer,category,key,content,sourceChaptersJson,sourceCitationsJson,isUserEdited,isCurrent,supersedesId,updatedAt)
             VALUES(?,?,?,'creation','timeline','信物',?,?,?,1,?,?,1)",
            rusqlite::params![entry, source, owner, content, json!([chapters[1], chapters[2]]).to_string(),
                json!([{"chapterId":chapters[1]},{"chapterId":chapters[2]}]).to_string(), current, previous],
        ).unwrap();
    }
    let evidence = json!([
        {"kind":"draft","draftId":"old-draft","excerpt":"过江","startOffset":2,"endOffset":4},
        {"kind":"draft","draftId":"next-draft"},
        {"kind":"memory","entryId":"current"},
        {"kind":"chapter","chapterId":chapters[1]}
    ]);
    for (issue, status, refs) in [
        ("keep", "accepted", evidence.clone()),
        ("resolved", "resolved", evidence),
        (
            "future",
            "open",
            json!([{"kind":"chapter","chapterId":chapters[2]}]),
        ),
        (
            "foreign",
            "open",
            json!([{"kind":"draft","draftId":"other-draft"}]),
        ),
    ] {
        f.db.execute(
            "INSERT INTO ContinuityIssue(id,projectId,draftId,category,severity,description,evidenceJson,status,updatedAt)
             VALUES(?,?,'old-draft','时间','warning','过江时间不同',?,?,1)",
            rusqlite::params![issue, source, refs.to_string(), status],
        ).unwrap();
    }
    f.db.execute(
        "INSERT INTO NativeWorkflow(id,projectId,kind,stepsJson,configJson,createdAt,updatedAt)
         VALUES('history-workflow',?,'continue','[]','{}',1,1)",
        [&source],
    )
    .unwrap();
    let original = export(&mut f, &source);
    let endpoint = format!("{source_path}/plans/{plan}/fork");
    let body = json!({"name":"江南续稿","requestId":"copy"});
    let fork = f.request("POST", &endpoint, body.clone()).unwrap();
    assert_eq!(f.request("POST", &endpoint, body.clone()).unwrap(), fork);
    assert!(f
        .request(
            "POST",
            &endpoint,
            json!({"name":"修改名称","requestId":"copy"})
        )
        .is_err());
    assert_eq!(fork["stats"]["history"]["issuesSkipped"], 2);
    assert_eq!(fork["stats"]["history"]["draftCount"], 2);
    assert_eq!(export(&mut f, &source), original);
    let pending = database::one(
        &f.db,
        "SELECT projectId,status FROM NativeWorkflow WHERE id='history-workflow'",
        &[],
    )
    .unwrap();
    assert_eq!(pending, json!({"projectId":source,"status":"running"}));

    let project = fork["project"]["id"].as_str().unwrap();
    let copied = export(&mut f, project);
    let mut another = Fixture::new();
    let restored = another
        .request("POST", "/api/projects/restore", copied.clone())
        .unwrap();
    let recovered = export(&mut another, restored["project"]["id"].as_str().unwrap());
    for snapshot in [&copied, &recovered] {
        let text = snapshot.to_string();
        for excluded in [
            "ORIGINAL_FUTURE",
            "OTHER_PLAN",
            "OTHER_DRAFT",
            "OTHER_MEMORY",
            "LEGACY_REF",
            "old-run",
        ] {
            assert!(!text.contains(excluded), "{excluded} leaked");
        }
        assert_eq!(snapshot["chapters"].as_array().unwrap().len(), 2);
        assert_eq!(snapshot["continuationPlans"].as_array().unwrap().len(), 1);
        let plan = &snapshot["continuationPlans"][0];
        assert_eq!(plan["firstChapterNumber"], 3);
        assert_eq!(plan["branchMode"], "free");
        assert_eq!(plan["continuationScope"], "project_end");
        assert!(plan["refEndChapterNumber"].is_null());
        assert_eq!(plan["startChapterId"], snapshot["chapters"][1]["id"]);
        assert_eq!(plan["creationRequirement"], "继续南下");
        assert_eq!(snapshot["creationSettings"]["requirement"], "继续南下");
        let drafts = snapshot["draftChapters"].as_array().unwrap();
        assert_eq!(drafts.len(), 2);
        let first = drafts.iter().find(|row| row["index"] == 1).unwrap();
        let next = drafts.iter().find(|row| row["index"] == 2).unwrap();
        assert_ne!(first["id"], "old-draft");
        assert_eq!(first["content"], "林舟过江。");
        assert_eq!(next["content"], "林舟下船。");
        assert_eq!(first["planId"], plan["id"]);
        let entries = snapshot["memoryEntries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        let current = entries.iter().find(|row| row["isCurrent"] == true).unwrap();
        let prior = entries
            .iter()
            .find(|row| row["isCurrent"] == false)
            .unwrap();
        assert_eq!(current["planId"], plan["id"]);
        assert_eq!(current["supersedesId"], prior["id"]);
        assert_eq!(
            current["citations"],
            json!([{"chapterId":snapshot["chapters"][1]["id"]}])
        );
        let issues = snapshot["continuityIssues"].as_array().unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0]["status"], "accepted");
        assert_eq!(issues[0]["draftId"], first["id"]);
        assert_eq!(issues[0]["evidence"][0]["draftId"], first["id"]);
        assert_eq!(issues[0]["evidence"][0]["startOffset"], 2);
        assert_eq!(issues[0]["evidence"][1]["draftId"], next["id"]);
        assert_eq!(issues[0]["evidence"][2]["entryId"], current["id"]);
        assert_eq!(
            issues[0]["evidence"][3]["chapterId"],
            snapshot["chapters"][1]["id"]
        );
        assert_eq!(snapshot["memoryProposals"], json!([]));
    }

    let (base_url, prompts) = spawn_mock(vec![json!({"issues":[]})]);
    let profile = f.request("POST", "/api/model-profiles", json!({
        "name":"测试模型","provider":"openai-compatible","model":"mock","baseUrl":base_url,"isLocal":true
    })).unwrap();
    let run = f
        .request(
            "POST",
            &format!("/api/projects/{project}/analysis"),
            json!({
                "taskType":"continuity-check","profileId":profile["profile"]["id"],
                "planId":copied["continuationPlans"][0]["id"],
            }),
        )
        .unwrap();
    let finished = wait_run(&mut f, run["runId"].as_str().unwrap());
    assert_eq!(finished["status"], "done", "{finished}");
    let prompts = prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    for prompt in prompts.iter() {
        for included in [
            "继续南下",
            "分支已在渡口找到信物",
            "林舟过江。",
            "林舟下船。",
        ] {
            assert!(prompt.contains(included), "{included} missing");
        }
        for excluded in [
            "ORIGINAL_FUTURE",
            "OTHER_DRAFT",
            "OTHER_MEMORY",
            "LEGACY_REF",
        ] {
            assert!(!prompt.contains(excluded), "{excluded} leaked");
        }
    }
    assert_eq!(export(&mut f, &source), original);
}

#[test]
fn historical_copy_rejects_unconfirmed_start_and_numbering_and_rolls_back() {
    let mut f = Fixture::new();
    let (source, chapters) = import_novel(
        &mut f,
        "旧书",
        &[("第一章", "序"), ("第二章", "渡口"), ("第三章", "归途")],
    );
    let plans = format!("/api/projects/{source}/plans");
    let result = f
        .request(
            "POST",
            &plans,
            json!({"direction":"旧方向","summary":"旧构思"}),
        )
        .unwrap();
    let plan = result["plan"]["id"].as_str().unwrap();
    let endpoint = format!("{plans}/{plan}/fork");
    let body = json!({"name":"独立项目","requestId":"retry"});
    assert!(f
        .request("POST", &endpoint, body.clone())
        .unwrap_err()
        .contains("历史分支"));
    legacy_start(&f, plan, "missing");
    assert!(f
        .request("POST", &endpoint, body.clone())
        .unwrap_err()
        .contains("分叉章"));
    legacy_start(&f, plan, &chapters[0]);
    assert!(f
        .request("POST", &endpoint, body.clone())
        .unwrap_err()
        .contains("章号"));
    legacy_start(&f, plan, &chapters[1]);
    f.db.execute_batch(
        "CREATE TRIGGER reject_history BEFORE INSERT ON ContinuationPlan
         BEGIN SELECT RAISE(ABORT,'模拟复制失败'); END;",
    )
    .unwrap();
    assert!(f
        .request("POST", &endpoint, body.clone())
        .unwrap_err()
        .contains("模拟复制失败"));
    let projects = f.request("GET", "/api/projects", Value::Null).unwrap();
    assert_eq!(projects["projects"].as_array().unwrap().len(), 1);
    assert!(fs::read_dir(f.dir.path()).unwrap().all(|entry| !entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".fork-")));
    f.db.execute_batch("DROP TRIGGER reject_history;").unwrap();
    assert!(f.request("POST", &endpoint, body).is_ok());
}

#[test]
fn isolated_prefix_retries_evidence_and_restore() {
    let mut f = Fixture::new();
    let mut chapters = vec![("第一章", "🌙前情"); 30];
    chapters.push(("末章", "FUTURE_ONLY"));
    let (source, ids) = import_novel(&mut f, "原著", &chapters);
    let endpoint = format!("/api/projects/{source}/fork");
    let mut body = json!({"name":"支线","requestId":"first","startChapterId":ids[29],"expectedOrdinal":29,"requirement":"向北走"});
    assert!(f.request("POST", &endpoint, body.clone()).is_err());
    body["expectedOrdinal"] = json!(30);
    let citations =
        json!([{"chapterId":ids[29],"excerpt":"前情","startOffset":2,"endOffset":4}]).to_string();
    for (id, current, prev, refs, content) in [
        ("old", false, None, citations.clone(), "前情"),
        (
            "mixed",
            true,
            Some("old"),
            json!([{"chapterId":ids[30]}]).to_string(),
            "FUTURE_ONLY",
        ),
        ("bad", true, None, "invalid".to_string(), "FUTURE_ONLY"),
        (
            "offset",
            true,
            None,
            json!([{"chapterId":ids[29],"excerpt":"前情","startOffset":1,"endOffset":3}])
                .to_string(),
            "FUTURE_ONLY",
        ),
        (
            "invalid",
            true,
            None,
            json!([{"chapterId":ids[0],"excerpt":"FUTURE_ONLY"}]).to_string(),
            "FUTURE_ONLY",
        ),
    ] {
        f.db.execute("INSERT INTO MemoryEntry(id,projectId,category,content,sourceChaptersJson,sourceCitationsJson,isUserEdited,isCurrent,supersedesId,updatedAt) VALUES(?,?,'event',?,?,?,1,?,?,1)",rusqlite::params![id,source,content,json!([ids[29]]).to_string(),refs,current,prev]).unwrap();
    }
    f.db.execute("INSERT INTO CharacterKnowledge(id,projectId,characterName,infoItem,relation,sourceJson) VALUES('kn',?,'甲','前情','known',?)", [&source,&citations]).unwrap();
    let result = f.request("POST", &endpoint, body.clone()).unwrap();
    assert_eq!(result, f.request("POST", &endpoint, body.clone()).unwrap());
    assert_eq!(result["stats"]["memorySkipped"], 3);
    let project = result["project"]["id"].as_str().unwrap();
    assert_ne!(project, source);
    body["name"] = json!("另一支");
    assert!(f.request("POST", &endpoint, body.clone()).is_err());
    body["requestId"] = json!("second");
    assert_ne!(
        f.request("POST", &endpoint, body.clone()).unwrap()["project"]["id"],
        project
    );
    assert!(f
        .request("POST", &format!("/api/projects/{project}/fork"), body)
        .is_err());
    let doc = database::one(
        &f.db,
        "SELECT * FROM SourceDocument WHERE projectId=?",
        &[json!(project)],
    )
    .unwrap();
    let raw = fs::read_to_string(f.dir.path().join(doc["storedPath"].as_str().unwrap())).unwrap();
    assert!(!raw.contains("FUTURE_ONLY"));
    let utf16 = raw.encode_utf16().collect::<Vec<_>>();
    f.request("DELETE", &format!("/api/projects/{source}"), Value::Null)
        .unwrap();
    let backup = export(&mut f, project);
    assert!(!backup.to_string().contains("FUTURE_ONLY"));
    assert_eq!(backup["chapters"].as_array().unwrap().len(), 30);
    for (index, c) in backup["chapters"].as_array().unwrap().iter().enumerate() {
        assert_ne!(c["id"], ids[index]);
        assert_eq!(c["normalizedIndex"], index + 1);
        let range =
            c["startOffset"].as_u64().unwrap() as usize..c["endOffset"].as_u64().unwrap() as usize;
        assert_eq!(String::from_utf16(&utf16[range]).unwrap(), "🌙前情");
    }
    let mut other = Fixture::new();
    let restored = other
        .request("POST", "/api/projects/restore", backup.clone())
        .unwrap();
    let after = export(&mut other, restored["project"]["id"].as_str().unwrap());
    assert_ne!(backup["chapters"][29]["id"], after["chapters"][29]["id"]);
    for data in [&backup, &after] {
        assert_eq!(data["project"]["fork"]["ordinal"], 30);
        assert_eq!(data["creationSettings"]["requirement"], "向北走");
        assert_eq!(data["memoryEntries"].as_array().unwrap().len(), 1);
        let m = &data["memoryEntries"][0];
        assert!(m["supersedesId"].is_null());
        assert_eq!(m["isUserEdited"], true);
        assert_eq!(m["citations"][0]["startOffset"], 2);
        assert_eq!(m["citations"][0]["chapterId"], data["chapters"][29]["id"]);
        let refs: Value = serde_json::from_str(
            data["characterKnowledge"][0]["sourceJson"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(refs[0]["chapterId"], data["chapters"][29]["id"]);
    }
    let restored_id = restored["project"]["id"].as_str().unwrap();
    let planned = other
        .request(
            "POST",
            &format!("/api/projects/{restored_id}/plans"),
            json!({"direction":"北上探路","summary":"沿河前往北方"}),
        )
        .unwrap();
    assert_eq!(planned["plan"]["firstChapterNumber"], 31);
    assert_eq!(planned["plan"]["creationRequirement"], "向北走");
}

#[test]
fn failed_and_interrupted_creations_leave_no_project() {
    let mut f = Fixture::new();
    let (source, ids) = import_novel(&mut f, "原著", &[("一", "甲"), ("二", "乙")]);
    let endpoint = format!("/api/projects/{source}/fork");
    let mut body =
        json!({"name":"支线","requestId":"retry","startChapterId":ids[1],"expectedOrdinal":2});
    assert!(f.request("POST", &endpoint, body.clone()).is_err());
    body["startChapterId"] = json!(ids[0]);
    body["expectedOrdinal"] = json!(1);
    f.db.execute_batch("CREATE TRIGGER fail BEFORE INSERT ON NativeProjectFork BEGIN SELECT RAISE(ABORT,'stop'); END;").unwrap();
    assert!(f
        .request("POST", &endpoint, body.clone())
        .unwrap_err()
        .contains("stop"));
    assert_eq!(
        fs::read_dir(f.dir.path().join("projects")).unwrap().count(),
        1
    );
    f.db.execute_batch("DROP TRIGGER fail").unwrap();
    // A regular file in place of the project directory forces publication to fail.
    let blocked = tempfile::tempdir().unwrap();
    fs::write(blocked.path().join("projects"), "occupied").unwrap();
    let failed = super::api::request(
        &mut f.db,
        blocked.path(),
        super::ApiRequest {
            method: "POST".into(),
            path: endpoint.clone(),
            body: body.clone(),
        },
    );
    assert_ne!(failed.status, 200);
    assert_eq!(fs::read_dir(blocked.path()).unwrap().count(), 1);
    assert_eq!(super::api::list_projects(&f.db).unwrap().len(), 1);
    let success = f.request("POST", &endpoint, body).unwrap();
    let project = success["project"]["id"].as_str().unwrap();
    let orphan = database::id();
    for id in [project, &orphan] {
        fs::create_dir(f.dir.path().join(format!(".fork-{id}"))).unwrap();
    }
    let path = |id: &str| {
        f.dir
            .path()
            .join(format!("projects/{id}/sources/branch-{id}.txt"))
    };
    fs::create_dir_all(path(&orphan).parent().unwrap()).unwrap();
    fs::write(path(&orphan), "unfinished").unwrap();
    for _ in 0..2 {
        database::open(f.dir.path()).unwrap();
    }
    assert!(!path(&orphan).exists());
    assert!(path(project).exists());
}

#[test]
fn archived_branch_work_merges_once_and_rejects_stale_numbering() {
    let mut f = Fixture::new();
    let (source, ids) = import_novel(&mut f, "原著", &[("一", "甲"), ("二", "乙"), ("三", "丙")]);
    let response = f
        .request(
            "POST",
            &format!("/api/projects/{source}/fork"),
            json!({"name":"支线","requestId":"one","startChapterId":ids[0],"expectedOrdinal":1}),
        )
        .unwrap();
    let project = response["project"]["id"].as_str().unwrap();
    let plans = format!("/api/projects/{project}/plans");
    let mut archived = Vec::new();
    let mut plan_ids = Vec::new();
    for direction in ["西行", "东归"] {
        let res = f
            .request(
                "POST",
                &plans,
                json!({"direction":direction,"summary":"从渡口出发"}),
            )
            .unwrap();
        let plan = &res["plan"];
        assert_eq!(plan["firstChapterNumber"], 2);
        plan_ids.push(plan["id"].as_str().unwrap().to_owned());
        let at = database::now();
        database::execute(&f.db,r#"INSERT INTO DraftChapter(id,projectId,planId,"index",title,content,createdAt,updatedAt) VALUES(?,?,?,1,'启程',?,?,?)"#,
            &[json!(database::id()),json!(project),plan["id"].clone(),json!(direction),json!(at),json!(at)]).unwrap();
        let workflow_id = database::id();
        database::execute(
            &f.db,
            "INSERT INTO NativeWorkflow(id,projectId,kind,status,stepsJson,configJson,createdAt,updatedAt) VALUES(?,?,'continue','done','[]',?,?,?)",
            &[json!(workflow_id),json!(project),json!(json!({"planId":plan["id"]}).to_string()),json!(at),json!(at)],
        ).unwrap();
        changyi_desktop::works::backfill(&f.db).unwrap();
        let work = database::one(&f.db, "SELECT workId FROM NativeWorkflowWork WHERE workflowId=?", &[json!(workflow_id)]).unwrap();
        archived.push(work["workId"].as_str().unwrap().to_owned());
    }
    let first = format!("/api/works/{}/merge", archived[0]);
    let body = json!({"confirmed":true,"projectId":source});
    let merged = f.request("POST", &first, body.clone()).unwrap();
    assert_eq!(merged["merge"]["projectId"], project);
    assert_eq!(
        f.request("POST", &first, body.clone()).unwrap()["alreadyMerged"],
        true
    );
    let scope =
        changyi_desktop::context::CreationScope::from_plan(&f.db, project, &plan_ids[1]).unwrap();
    let ctx = changyi_desktop::context::build_scoped(&f.db, project, 3, "西行", &scope).unwrap();
    assert!(!ctx.is_middle_start);
    assert_eq!(ctx.chapter_count, 1);
    assert!(!ctx.text.contains("西行"));
    let second = format!("/api/works/{}", archived[1]);
    let detail = f.request("GET", &second, Value::Null).unwrap();
    assert_eq!(detail["work"]["continuationScope"], "fork_end");
    assert_eq!(detail["work"]["isBranch"], false);
    assert!(f
        .request("POST", &format!("{second}/fork-project"), body.clone())
        .is_err());
    assert!(f
        .request("POST", &format!("{second}/merge"), body)
        .unwrap_err()
        .contains("末章已变化"));
    assert_eq!(export(&mut f, project)["chapters"][1]["content"], "西行");
    assert_eq!(export(&mut f, &source)["chapters"][1]["content"], "乙");
    let next = f
        .request(
            "POST",
            &plans,
            json!({"direction":"再出发","summary":"继续西行"}),
        )
        .unwrap();
    assert_eq!(next["plan"]["firstChapterNumber"], 3);
    let list = f.request("GET", &plans, Value::Null).unwrap();
    assert!(list["plans"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["isBranch"] == false));
}

#[test]
fn upgrade_distinguishes_later_appends_from_historical_branches() {
    let mut f = Fixture::new();
    let (project, ids) = import_novel(&mut f, "旧书", &[("一", "甲"), ("二", "乙"), ("三", "丙")]);
    f.db.execute_batch(
        "DELETE FROM NativeCreationScopeMigration WHERE id=2;
        UPDATE Chapter SET createdAt=sortOrder*100;",
    )
    .unwrap();
    for (key, time, reference) in [
        ("ending", 250, None),
        ("middle", 350, None),
        ("reference", 250, Some(3)),
    ] {
        f.db.execute("INSERT INTO ContinuationPlan(id,projectId,direction,startChapterId,startChapterNumber,refEndChapterNumber,createdAt,updatedAt)
            VALUES(?,?,'旧方向',?,2,?,?,?)",rusqlite::params![key,project,ids[1],reference,time,time]).unwrap();
        f.db.execute("INSERT INTO NativeWork(id,workflowId,title,sourceProjectId,sourceProjectName,direction,generatedAt,startChapterId,startChapterNumber)
            VALUES(?,?,'旧作',?,'旧书','旧方向',?,?,2)",rusqlite::params![key,key,project,time,ids[1]]).unwrap();
    }
    for _ in 0..2 {
        f.db = database::open(f.dir.path()).unwrap();
    }
    let plans = f
        .request(
            "GET",
            &format!("/api/projects/{project}/plans"),
            Value::Null,
        )
        .unwrap();
    for plan in plans["plans"].as_array().unwrap() {
        assert_eq!(plan["isBranch"], plan["id"] != "ending");
    }
    let works = f.request("GET", "/api/works", Value::Null).unwrap();
    for work in works["works"].as_array().unwrap() {
        assert_eq!(work["isBranch"], work["id"] == "middle");
    }
}

#[test]
fn mock_direction_and_outline_use_only_fork_content_and_saved_requirements() {
    let mut f = Fixture::new();
    let mut chapters = vec![("前情", "沿岸有座旧灯塔。"); 30];
    chapters.extend(vec![("LATER_TITLE", "LATER_CONTENT"); 70]);
    let (source, ids) = import_novel(&mut f, "PARENT_ONLY", &chapters);
    let branch=f.request("POST",&format!("/api/projects/{source}/fork"),json!({
        "startChapterId":ids[29],"expectedOrdinal":30,"name":"海港","requestId":"novel","requirement":"INITIAL_INTENT"
    })).unwrap();
    let id = branch["project"]["id"].as_str().unwrap();
    let original = f
        .request(
            "POST",
            &format!("/api/projects/{source}/plans"),
            json!({"direction":"归乡","summary":"重返故里"}),
        )
        .unwrap();
    assert_eq!(original["plan"]["firstChapterNumber"], 101);
    let root = format!("/api/projects/{id}");
    let (url, requests) = super::spawn_mock(vec![
        json!({"candidates":[{"direction":"灯塔","summary":"查明灯塔的来历","relatedThreads":[]}]}),
        json!({"chapters":[{"title":"潮声","summary":"灯塔亮起","beats":[],"relatedThreads":[]}],"conflicts":[]}),
    ]);
    let profile=f.request("POST","/api/model-profiles",json!({"name":"模拟","provider":"openai-compatible","model":"mock","baseUrl":url,"isLocal":true})).unwrap();
    let run = |f: &mut Fixture, task: &str, payload: Value| {
        let started = f
            .request(
                "POST",
                &format!("{root}/analysis"),
                json!({"profileId":profile["profile"]["id"],"taskType":task,"payload":payload}),
            )
            .unwrap();
        let result = super::wait_run(f, started["runId"].as_str().unwrap());
        assert_eq!(result["status"], "done", "{result}");
    };
    run(&mut f, "direction", json!({}));
    let plans = f
        .request("GET", &format!("{root}/plans"), Value::Null)
        .unwrap();
    let plan = &plans["plans"][0];
    assert_eq!(plan["firstChapterNumber"], 31);
    f.request(
        "PATCH",
        &format!("{root}/creation"),
        json!({"requirement":"UPDATED_INTENT"}),
    )
    .unwrap();
    run(
        &mut f,
        "outline",
        json!({"planId":plan["id"],"outlineCount":1,"refStartChapter":31,"refEndChapter":100}),
    );
    let other = f
        .request(
            "POST",
            &format!("{root}/plans"),
            json!({"direction":"回港","summary":"返航"}),
        )
        .unwrap();
    assert_eq!(other["plan"]["creationRequirement"], "UPDATED_INTENT");
    let prompts = requests.lock().unwrap();
    assert_eq!(prompts.len(), 2);
    for prompt in prompts.iter() {
        assert!(prompt.contains("INITIAL_INTENT"));
        assert!(prompt.contains("沿岸有座旧灯塔"));
        for forbidden in [
            "PARENT_ONLY",
            "LATER_TITLE",
            "LATER_CONTENT",
            "UPDATED_INTENT",
            source.as_str(),
        ] {
            assert!(
                !prompt.contains(forbidden),
                "unexpected source data: {forbidden}"
            );
        }
    }
}
