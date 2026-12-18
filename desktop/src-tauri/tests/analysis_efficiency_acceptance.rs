use base64::{engine::general_purpose::STANDARD, Engine};
use changyi_desktop::{
    api::{dispatch, ApiRequest},
    database,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const CHAPTERS: usize = 30;
const BATCH_SIZE: usize = 3;
const CONCURRENCY: usize = 2;
const LATENCY_MS: u64 = 80;

struct Fixture {
    dir: TempDir,
    db: Connection,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = database::open(dir.path()).unwrap();
        Self { dir, db }
    }

    fn request(&mut self, method: &str, path: &str, body: Value) -> Result<Value, String> {
        dispatch(
            &mut self.db,
            self.dir.path(),
            &ApiRequest {
                method: method.into(),
                path: path.into(),
                body,
            },
        )
    }

    fn create_project(&mut self, name: &str) -> String {
        self.request(
            "POST",
            "/api/projects",
            json!({"name": name, "language": "zh"}),
        )
        .unwrap()["project"]["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn create_profile(&mut self, base_url: &str) -> String {
        self.request(
            "POST",
            "/api/model-profiles",
            json!({
                "name": "验收模拟模型", "provider": "ollama", "model": "acceptance-mock",
                "baseUrl": base_url, "isLocal": true
            }),
        )
        .unwrap()["profile"]["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn chapters(&mut self, project: &str) -> Vec<Value> {
        self.request(
            "GET",
            &format!("/api/projects/{project}/chapters"),
            Value::Null,
        )
        .unwrap()["chapters"]
            .as_array()
            .unwrap()
            .clone()
    }
}

fn chapter_content(number: usize) -> String {
    format!(
        "第{number}章正文。他回到故乡。归乡的钟声敲响。旧友在渡口等候。山谷里的风穿过旧宅。{}",
        "山谷里的风穿过旧宅，村口的钟声在暮色中回荡。".repeat(110)
    )
}

fn import_chapters(f: &mut Fixture, project: &str) {
    let contents: Vec<String> = (1..=CHAPTERS).map(chapter_content).collect();
    let joined = contents.join("");
    let chapters: Vec<Value> = contents
        .iter()
        .enumerate()
        .map(|(index, content)| {
            json!({
                "volumeNumber": null, "volumeTitle": null,
                "rawTitle": format!("第{}章 实测章节", index + 1),
                "normalizedIndex": index + 1,
                "content": content,
                "startOffset": 0, "endOffset": content.encode_utf16().count(),
                "confidence": 1.0, "flags": []
            })
        })
        .collect();
    f.request(
        "POST",
        &format!("/api/projects/{project}/import"),
        json!({
            "fileName": "实测.txt", "format": "txt", "encoding": "UTF-8",
            "bytes": STANDARD.encode(joined.as_bytes()), "warnings": [], "chapters": chapters
        }),
    )
    .unwrap();
}

fn estimate_tokens(text: &str) -> u64 {
    let mut cjk = 0u64;
    let mut other = 0u64;
    for ch in text.chars() {
        if ch.is_whitespace() {
            continue;
        }
        let code = ch as u32;
        if (0x4E00..=0x9FFF).contains(&code)
            || (0x3400..=0x4DBF).contains(&code)
            || (0x3000..=0x303F).contains(&code)
            || (0xFF00..=0xFFEF).contains(&code)
        {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    (cjk as f64 + other as f64 / 3.0).ceil() as u64
}

#[derive(Clone, Debug)]
struct ReqStat {
    chapters: usize,
    prompt_chars: usize,
    max_tokens: u64,
    prompt_tokens: u64,
    completion_tokens: u64,
}

struct Mock {
    url: String,
    stats: Arc<Mutex<Vec<ReqStat>>>,
    stop: Arc<AtomicBool>,
    max_active: Arc<AtomicUsize>,
    handle: Option<JoinHandle<()>>,
}

impl Mock {
    fn start(latency_ms: u64) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stats = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let max_active = Arc::new(AtomicUsize::new(0));
        let active = Arc::new(AtomicUsize::new(0));
        let stats_thread = stats.clone();
        let stop_thread = stop.clone();
        let max_thread = max_active.clone();
        let handle = std::thread::spawn(move || {
            let mut handlers = Vec::new();
            loop {
                if stop_thread.load(Ordering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        let stats = stats_thread.clone();
                        let active = active.clone();
                        let max_active = max_thread.clone();
                        handlers.push(std::thread::spawn(move || {
                            handle_connection(stream, latency_ms, stats, active, max_active);
                        }));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
            for handle in handlers {
                let _ = handle.join();
            }
        });
        Self {
            url: format!("http://{address}/v1"),
            stats,
            stop,
            max_active,
            handle: Some(handle),
        }
    }

    fn finish(mut self) -> (Vec<ReqStat>, usize) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            handle.join().unwrap();
        }
        let stats = self.stats.lock().unwrap().clone();
        (stats, self.max_active.load(Ordering::SeqCst))
    }
}

fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16384];
    let mut header_end = None;
    let mut content_length = 0usize;
    loop {
        let size = stream.read(&mut chunk).unwrap();
        if size == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..size]);
        if header_end.is_none() {
            if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                header_end = Some(end);
                let headers = String::from_utf8_lossy(&bytes[..end]);
                content_length = headers
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
            }
        }
        if let Some(end) = header_end {
            if bytes.len() >= end + 4 + content_length {
                break;
            }
        }
    }
    bytes
}

fn handle_connection(
    mut stream: TcpStream,
    latency_ms: u64,
    stats: Arc<Mutex<Vec<ReqStat>>>,
    active: Arc<AtomicUsize>,
    max_active: Arc<AtomicUsize>,
) {
    stream.set_nonblocking(false).unwrap();
    let bytes = read_request(&mut stream);
    let head_end = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap_or(0);
    let body = String::from_utf8_lossy(&bytes[head_end + 4..]).into_owned();
    let request: Value = serde_json::from_str(body.trim()).unwrap();
    let messages = request["messages"].as_array().cloned().unwrap_or_default();
    let system = messages
        .first()
        .and_then(|row| row["content"].as_str())
        .unwrap_or("");
    let user = messages
        .get(1)
        .and_then(|row| row["content"].as_str())
        .unwrap_or("");
    let all_text = messages
        .iter()
        .filter_map(|row| row["content"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let is_batch = all_text.contains("请分析以下");
    let chapters = if is_batch {
        user.find("请分析以下 ")
            .and_then(|start| {
                let rest = &user[start + "请分析以下 ".len()..];
                let end = rest.find(' ')?;
                rest[..end].parse::<usize>().ok()
            })
            .unwrap_or(1)
    } else {
        1
    };

    let summary = format!(
        "本章关键进展：主角回到故乡并与旧友会面，得知渡口已被封锁；旧宅的钟声暗示村中仍有隐情。{}",
        "局势逐步展开，人物关系发生变化。".repeat(6)
    );
    let state = format!(
        "回到故乡后暂居旧宅，开始调查渡口封锁的原因。{}",
        "人物状态与动机发生变化。".repeat(4)
    );
    let info = format!(
        "故乡位于北方，渡口已被封锁。{}",
        "认知信息。".repeat(3)
    );
    let setting = format!(
        "旧宅位于村口，钟声用于报时；村中长辈对旧宅讳莫如深。{}",
        "设定补充说明。".repeat(5)
    );
    let thread = format!(
        "旧友在渡口等候主角，似乎知道渡口封锁的真相。{}",
        "线索有待展开。".repeat(5)
    );
    let glossary = format!(
        "故乡：主角成长的地方，也是本次归来的目的地。{}",
        "术语解释。".repeat(4)
    );
    let event = format!(
        "主角回到故乡并与旧友交谈。{}",
        "事件推进细节。".repeat(8)
    );
    let characters = json!([
        {
            "name": "主角", "state": state, "excerpt": "他回到故乡。",
            "knowledge": [{"infoItem": info, "relation": "known", "excerpt": "归乡的钟声敲响。"}]
        },
        {
            "name": "旧友", "state": "在渡口等候主角，态度谨慎。", "excerpt": "旧友在渡口等候。",
            "knowledge": [{"infoItem": "知道渡口封锁的内情", "relation": "misbelieved", "excerpt": "旧友在渡口等候。"}]
        }
    ]);
    let setting_row = json!({"name": "旧宅", "detail": setting, "excerpt": "山谷里的风穿过旧宅。"});
    let thread_row = json!({"title": "渡口封锁", "detail": thread, "state": "open", "excerpt": "旧友在渡口等候。"});
    let glossary_row = json!({"term": "归乡", "definition": glossary, "excerpt": "他回到故乡。"});
    let batch_characters = json!([
        {
            "name": "主角", "state": state,
            "knowledge": [{"infoItem": info, "relation": "known"}]
        },
        {
            "name": "旧友", "state": "在渡口等候主角，态度谨慎。",
            "knowledge": [{"infoItem": "知道渡口封锁的内情", "relation": "misbelieved"}]
        }
    ]);
    let batch_setting_row = json!({"name": "旧宅", "detail": setting});
    let batch_thread_row = json!({"title": "渡口封锁", "detail": thread, "state": "open"});
    let batch_glossary_row = json!({"term": "归乡", "definition": glossary});

    let answer = if is_batch {
        let items: Vec<Value> = (0..chapters)
            .map(|_| {
                json!({
                    "summary": summary, "excerpt": "他回到故乡。",
                    "characters": batch_characters,
                    "settings": [batch_setting_row],
                    "threads": [batch_thread_row],
                    "glossary": [batch_glossary_row]
                })
            })
            .collect();
        json!({"chapters": items})
    } else {
        json!({
            "chapterNote": {"summary": summary, "excerpt": "他回到故乡。"},
            "events": [
                {"description": event, "excerpt": "旧友在渡口等候。"},
                {"description": event, "excerpt": "归乡的钟声敲响。"}
            ],
            "characters": characters,
            "settings": [setting_row],
            "threads": [thread_row],
            "glossary": [glossary_row]
        })
    };
    let answer_text = answer.to_string();
    let prompt_tokens = estimate_tokens(system) + estimate_tokens(user);
    let completion_tokens = estimate_tokens(&answer_text);

    let current = active.fetch_add(1, Ordering::SeqCst) + 1;
    let mut previous = max_active.load(Ordering::SeqCst);
    while current > previous {
        match max_active.compare_exchange(previous, current, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => break,
            Err(actual) => previous = actual,
        }
    }
    std::thread::sleep(Duration::from_millis(latency_ms));
    active.fetch_sub(1, Ordering::SeqCst);

    stats.lock().unwrap().push(ReqStat {
        chapters,
        prompt_chars: system.chars().count() + user.chars().count(),
        max_tokens: request["max_tokens"].as_u64().unwrap_or(0),
        prompt_tokens,
        completion_tokens,
    });

    let payload = json!({
        "choices": [{"message": {"content": answer_text}}],
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt_tokens + completion_tokens
        }
    })
    .to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        payload.len(),
        payload
    );
}

#[derive(Debug, Default)]
struct Summary {
    requests: usize,
    chapters: usize,
    prompt_chars: usize,
    prompt_tokens: u64,
    completion_tokens: u64,
    total_tokens: u64,
    max_tokens: u64,
}

fn summarize(stats: &[ReqStat]) -> Summary {
    let mut summary = Summary::default();
    for row in stats {
        summary.requests += 1;
        summary.chapters += row.chapters;
        summary.prompt_chars += row.prompt_chars;
        summary.prompt_tokens += row.prompt_tokens;
        summary.completion_tokens += row.completion_tokens;
        summary.total_tokens += row.prompt_tokens + row.completion_tokens;
        summary.max_tokens += row.max_tokens;
    }
    summary
}

fn wait_run(f: &mut Fixture, run: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        let view = f
            .request("GET", &format!("/api/analysis/{run}"), Value::Null)
            .unwrap();
        let state = view["run"].clone();
        let status = state["status"].as_str().unwrap_or("");
        if status == "done" && !changyi_desktop::analysis::is_processing(run) {
            return state;
        }
        if status == "failed" || status == "canceled" {
            panic!("analysis {run} ended as {status}: {}", state["error"]);
        }
        assert!(Instant::now() < deadline, "analysis timed out: {state}");
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn start_legacy_run(f: &mut Fixture, project: &str, profile: &str, chapter_ids: &[String]) -> (String, Duration, Value) {
    let run_id = database::id();
    f.db.execute(
        "INSERT INTO AnalysisRun(id,projectId,taskType,inputRangeJson,modelProfileId,promptVersion,status,progressJson,usageJson,createdAt,updatedAt) VALUES(?,?,'chapter-extract',?,?,?,'running','{}','{}',?,?)",
        rusqlite::params![
            run_id, project, json!({"chapterIds": chapter_ids}).to_string(), profile,
            "chapter-extract@1", database::now(), database::now()
        ],
    )
    .unwrap();
    let start = Instant::now();
    f.request(
        "POST",
        &format!("/api/analysis/{run_id}/resume"),
        Value::Null,
    )
    .unwrap();
    let state = wait_run(f, &run_id);
    (run_id, start.elapsed(), state)
}

fn print_row(label: &str, summary: &Summary, elapsed: Duration, max_active: usize) {
    println!(
        "{label}: 请求={} 批次数={} 输入字符={} 估算输入tokens={} 估算输出tokens={} 合计tokens={} 用时={:.0}ms 并发峰值={}",
        summary.requests,
        summary.chapters,
        summary.prompt_chars,
        summary.prompt_tokens,
        summary.completion_tokens,
        summary.total_tokens,
        elapsed.as_secs_f64() * 1000.0,
        max_active
    );
}

fn pct(before: u64, after: u64) -> String {
    if before == 0 {
        return "0%".into();
    }
    format!("{:.1}%", (before as f64 - after as f64) / before as f64 * 100.0)
}

#[test]
#[ignore = "人工运行的端到端效率验收，使用本地模拟模型，约 8 秒"]
fn acceptance_analysis_efficiency_and_quota_savings() {
    let mut f = Fixture::new();
    f.request(
        "PATCH",
        "/api/settings/automation",
        json!({"autoAccept": false, "autoSynthesis": false}),
    )
    .unwrap();

    // ---- 旧版基准：逐章、串行、每章 max_tokens=4096 ----
    let old_project = f.create_project("旧版基准");
    import_chapters(&mut f, &old_project);
    let old_chapter_ids: Vec<String> = f
        .chapters(&old_project)
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_string())
        .collect();
    let old_mock = Mock::start(LATENCY_MS);
    let old_profile = f.create_profile(&old_mock.url);
    let (_old_run_id, old_elapsed, old_run) =
        start_legacy_run(&mut f, &old_project, &old_profile, &old_chapter_ids);
    let (old_stats, old_active) = old_mock.finish();
    let old_sum = summarize(&old_stats);

    // ---- 新版全量：批量=3、并发=2、跳过已分析=开、v2 精简结构 ----
    let new_project = f.create_project("新版批量");
    import_chapters(&mut f, &new_project);
    let new_mock = Mock::start(LATENCY_MS);
    let new_profile = f.create_profile(&new_mock.url);
    f.request(
        "PATCH",
        "/api/settings/analysis",
        json!({
            "modelProfileId": new_profile, "batchSize": BATCH_SIZE,
            "concurrency": CONCURRENCY, "skipAnalyzed": true
        }),
    )
    .unwrap();
    let preview = f
        .request(
            "POST",
            &format!("/api/projects/{new_project}/analysis/preview"),
            json!({"taskType": "chapter-extract"}),
        )
        .unwrap();
    assert_eq!(preview["preview"]["unitCount"], CHAPTERS / BATCH_SIZE);
    assert_eq!(preview["preview"]["chapterCount"], CHAPTERS);
    assert_eq!(preview["preview"]["skippedCount"], 0);
    let start = Instant::now();
    let new_run_id = f
        .request(
            "POST",
            &format!("/api/projects/{new_project}/analysis"),
            json!({"taskType": "chapter-extract"}),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let new_run = wait_run(&mut f, &new_run_id);
    let new_elapsed = start.elapsed();
    let (new_stats, new_active) = new_mock.finish();
    let new_sum = summarize(&new_stats);

    // ---- 增量：30 章里只有 3 章需要重新分析 ----
    // 旧版会重新发送全部 30 章
    database::execute(
        &f.db,
        "UPDATE Chapter SET analysisStatus='pending' WHERE id IN (SELECT id FROM Chapter WHERE projectId=? ORDER BY sortOrder LIMIT 3)",
        &[json!(old_project)],
    )
    .unwrap();
    let old_inc_mock = Mock::start(LATENCY_MS);
    let old_inc_profile = f.create_profile(&old_inc_mock.url);
    let (_old_inc_run_id, old_inc_elapsed, old_inc_run) =
        start_legacy_run(&mut f, &old_project, &old_inc_profile, &old_chapter_ids);
    let (old_inc_stats, old_inc_active) = old_inc_mock.finish();
    let old_inc_sum = summarize(&old_inc_stats);

    // 新版只分析待处理的 3 章，合成 1 个批次
    database::execute(
        &f.db,
        "UPDATE Chapter SET analysisStatus='pending' WHERE id IN (SELECT id FROM Chapter WHERE projectId=? ORDER BY sortOrder LIMIT 3)",
        &[json!(new_project)],
    )
    .unwrap();
    let new_inc_mock = Mock::start(LATENCY_MS);
    let new_inc_profile = f.create_profile(&new_inc_mock.url);
    f.request(
        "PATCH",
        "/api/settings/analysis",
        json!({"modelProfileId": new_inc_profile}),
    )
    .unwrap();
    let start = Instant::now();
    let new_inc_id = f
        .request(
            "POST",
            &format!("/api/projects/{new_project}/analysis"),
            json!({"taskType": "chapter-extract"}),
        )
        .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let new_inc_run = wait_run(&mut f, &new_inc_id);
    let new_inc_elapsed = start.elapsed();
    let (new_inc_stats, new_inc_active) = new_inc_mock.finish();
    let new_inc_sum = summarize(&new_inc_stats);

    // ---- 章节全部完成时：新版直接跳过，不发请求 ----
    let skip_mock = Mock::start(LATENCY_MS);
    let skip_profile = f.create_profile(&skip_mock.url);
    f.request(
        "PATCH",
        "/api/settings/analysis",
        json!({"modelProfileId": skip_profile}),
    )
    .unwrap();
    let error = f
        .request(
            "POST",
            &format!("/api/projects/{new_project}/analysis"),
            json!({"taskType": "chapter-extract"}),
        )
        .unwrap_err();
    assert!(error.contains("跳过已分析"), "{error}");
    std::thread::sleep(Duration::from_millis(120));
    let (skip_stats, _) = skip_mock.finish();
    assert_eq!(skip_stats.len(), 0);

    println!("\n=== 分析效率验收（本地模拟模型） ===");
    println!(
        "样本：{CHAPTERS} 章 × {} 字；batchSize={BATCH_SIZE}，concurrency={CONCURRENCY}，每请求模拟延迟 {LATENCY_MS}ms",
        chapter_content(1).chars().count()
    );
    println!("token 估算：中文字符≈1 token，其他非空白字符≈1/3 token（同一口径对比前后）");
    print_row("全量-旧版逐章串行", &old_sum, old_elapsed, old_active);
    print_row("全量-新版批量并发", &new_sum, new_elapsed, new_active);
    println!(
        "全量降幅：请求 {}，输入字符 {}，合计tokens {}，用时 {}",
        pct(old_sum.requests as u64, new_sum.requests as u64),
        pct(old_sum.prompt_chars as u64, new_sum.prompt_chars as u64),
        pct(old_sum.total_tokens, new_sum.total_tokens),
        pct(old_elapsed.as_millis() as u64, new_elapsed.as_millis() as u64)
    );
    print_row("增量-旧版全量重跑", &old_inc_sum, old_inc_elapsed, old_inc_active);
    print_row("增量-新版仅3章", &new_inc_sum, new_inc_elapsed, new_inc_active);
    println!(
        "增量降幅：请求 {}，输入字符 {}，合计tokens {}，用时 {}",
        pct(old_inc_sum.requests as u64, new_inc_sum.requests as u64),
        pct(old_inc_sum.prompt_chars as u64, new_inc_sum.prompt_chars as u64),
        pct(old_inc_sum.total_tokens, new_inc_sum.total_tokens),
        pct(old_inc_elapsed.as_millis() as u64, new_inc_elapsed.as_millis() as u64)
    );
    println!(
        "每请求 max_tokens：旧版 {}；新版批量请求 {}；折算每章上限：旧版 {:.0} → 新版 {:.0}",
        old_stats.first().map(|row| row.max_tokens).unwrap_or(0),
        new_stats.first().map(|row| row.max_tokens).unwrap_or(0),
        4096.0,
        new_stats.first().map(|row| row.max_tokens).unwrap_or(0) as f64 / BATCH_SIZE as f64
    );
    println!(
        "跳过已分析：全部完成后再次启动 -> 0 请求，直接返回：{error}"
    );

    assert_eq!(old_sum.requests, CHAPTERS);
    assert_eq!(new_sum.requests, CHAPTERS / BATCH_SIZE);
    assert_eq!(old_inc_sum.requests, CHAPTERS);
    assert_eq!(new_inc_sum.requests, 1);
    assert!(new_inc_sum.chapters == 3);
    assert_eq!(old_stats[0].max_tokens, 4096);
    assert_eq!(new_stats[0].max_tokens, 6300);
    assert!(new_sum.prompt_chars < old_sum.prompt_chars);
    assert!(new_sum.total_tokens < old_sum.total_tokens);
    assert!(new_elapsed < old_elapsed);
    assert!(new_inc_sum.total_tokens < old_inc_sum.total_tokens);
    assert!(new_inc_elapsed < old_inc_elapsed);
    assert_eq!(new_active, CONCURRENCY);
    assert_eq!(old_active, 1);

    // 应用内记录的任务用量应与模拟服务返回用量一致
    assert_eq!(old_run["usage"]["totalTokens"].as_u64(), Some(old_sum.total_tokens));
    assert_eq!(new_run["usage"]["totalTokens"].as_u64(), Some(new_sum.total_tokens));
    assert_eq!(old_inc_run["usage"]["totalTokens"].as_u64(), Some(old_inc_sum.total_tokens));
    assert_eq!(new_inc_run["usage"]["totalTokens"].as_u64(), Some(new_inc_sum.total_tokens));
    let chapters = f.chapters(&new_project);
    assert!(chapters.iter().all(|row| row["analysisStatus"] == "done"));
}
