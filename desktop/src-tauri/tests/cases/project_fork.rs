use super::{import_novel, Fixture};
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
    serde_json::from_str(res["text"].as_str().unwrap()).unwrap()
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
        let workflow = json!({"id":database::id(),"projectId":project,"configJson":json!({"planId":plan["id"]}).to_string()});
        archived.push(changyi_desktop::works::archive(&f.db, &workflow, at).unwrap());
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
