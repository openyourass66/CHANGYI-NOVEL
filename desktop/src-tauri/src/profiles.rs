use crate::{
    database::{execute, id, now, one, query, Result},
    secrets,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

const PROVIDERS: &[&str] = &["openai-compatible", "anthropic", "ollama", "lmstudio"];

pub fn route(
    db: &mut Connection,
    root: &Path,
    method: &str,
    parts: &[&str],
    body: &Value,
) -> Option<Result<Value>> {
    let result = match (method, parts) {
        ("GET", ["api", "model-profiles"]) => list(db, root),
        ("POST", ["api", "model-profiles"]) => create(db, root, body),
        ("POST", ["api", "model-profiles", "key"]) => set_key(db, root, body),
        ("PATCH", ["api", "model-profiles", profile_id]) => update(db, root, profile_id, body),
        ("DELETE", ["api", "model-profiles", profile_id]) => delete(db, profile_id),
        ("POST", ["api", "model-profiles", profile_id, "default"]) => default(db, profile_id),
        ("POST", ["api", "model-profiles", profile_id, "test"]) => {
            test_connection(db, root, profile_id)
        }
        _ => return None,
    };
    Some(result)
}

fn field(value: &Value, name: &str, min: usize, max: usize) -> Result<String> {
    let text = value[name]
        .as_str()
        .ok_or_else(|| format!("字段格式无效：{name}"))?
        .trim();
    if !(min..=max).contains(&text.encode_utf16().count()) {
        return Err(format!("字段长度无效：{name}"));
    }
    Ok(text.to_string())
}

fn base_url(value: &Value) -> Result<Option<String>> {
    if value.is_null() {
        return Ok(None);
    }
    let text = value.as_str().ok_or("服务地址格式不正确。")?.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.encode_utf16().count() > 300 {
        return Err("服务地址过长。".into());
    }
    let parsed = url::Url::parse(text).map_err(|_| "服务地址格式不正确。")?;
    if !["http", "https"].contains(&parsed.scheme())
        || parsed.host_str().is_none()
        || parsed.username() != ""
        || parsed.password().is_some()
    {
        return Err("服务地址必须是有效的 HTTP 或 HTTPS 地址。".into());
    }
    Ok(Some(text.trim_end_matches('/').to_string()))
}

fn profile(db: &Connection, profile_id: &str) -> Result<Value> {
    one(
        db,
        "SELECT * FROM ModelProfile WHERE id=?",
        &[json!(profile_id)],
    )
}

fn view(row: &Value, key: Option<&[u8; 32]>) -> Value {
    let encrypted = row["apiKeyEncrypted"].as_str();
    let masked = encrypted.map(|value| {
        key.and_then(|key| secrets::decrypt(key, value).ok())
            .map(|secret| {
                if secret.encode_utf16().count() <= 4 {
                    "••••".to_string()
                } else {
                    format!(
                        "••••••{}",
                        secret
                            .chars()
                            .rev()
                            .take(4)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect::<String>()
                    )
                }
            })
            .unwrap_or_else(|| "••••••(无法解密)".into())
    });
    json!({
        "id":row["id"],"name":row["name"],"provider":row["provider"],"model":row["model"],
        "baseUrl":row["baseUrl"],"isLocal":row["isLocal"],"isDefault":row["isDefault"],
        "hasKey":encrypted.is_some(),"maskedKey":masked,"statusNote":row["statusNote"],
        "lastCheckedAt":row["lastCheckedAt"],"updatedAt":row["updatedAt"]
    })
}

fn list(db: &Connection, root: &Path) -> Result<Value> {
    let status = secrets::status(root, db);
    let key = secrets::read_key(root).ok().flatten();
    let rows = query(
        db,
        "SELECT * FROM ModelProfile ORDER BY isDefault DESC,updatedAt DESC",
        &[],
    )?;
    Ok(
        json!({"profiles":rows.iter().map(|row|view(row,key.as_ref())).collect::<Vec<_>>(),
        "encryptionReady":status["encryptionReady"],"keyError":status["keyError"]}),
    )
}

fn key(root: &Path, db: &Connection) -> Result<[u8; 32]> {
    secrets::ensure_key(root, db)
}

fn get_provider(body: &Value, fallback: Option<&str>) -> Result<String> {
    let provider = body["provider"]
        .as_str()
        .or(fallback)
        .ok_or("请选择模型供应商。")?;
    if !PROVIDERS.contains(&provider) {
        return Err("模型供应商无效。".into());
    }
    Ok(provider.into())
}

fn is_local(provider: &str, explicit: Option<bool>) -> bool {
    explicit.unwrap_or(matches!(provider, "ollama" | "lmstudio"))
}

fn create(db: &mut Connection, root: &Path, body: &Value) -> Result<Value> {
    let key = key(root, db)?;
    let name = field(body, "name", 1, 80)?;
    let provider = get_provider(body, None)?;
    let model = field(body, "model", 1, 120)?;
    let url = base_url(&body["baseUrl"])?;
    let local = is_local(&provider, body["isLocal"].as_bool());
    if local {
        if let Some(url) = &url {
            crate::model::validate_local_endpoint(url)?;
        }
    }
    let secret = body["apiKey"].as_str().unwrap_or("").trim();
    if secret.encode_utf16().count() > 400 {
        return Err("API 密钥过长。".into());
    }
    if !local && secret.is_empty() {
        return Err("该供应商需要 API 密钥。".into());
    }
    let encrypted = if secret.is_empty() {
        None
    } else {
        Some(secrets::encrypt(&key, secret)?)
    };
    let first = query(db, "SELECT id FROM ModelProfile LIMIT 1", &[])?.is_empty();
    let profile_id = id();
    let at = now();
    execute(db,"INSERT INTO ModelProfile(id,name,provider,model,baseUrl,apiKeyEncrypted,isLocal,isDefault,taskUsageJson,createdAt,updatedAt) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
        &[json!(profile_id),json!(name),json!(provider),json!(model),json!(url),json!(encrypted),json!(local),json!(first),json!("{}"),json!(at),json!(at)])?;
    Ok(json!({"profile":view(&profile(db,&profile_id)?,Some(&key))}))
}

fn update(db: &mut Connection, root: &Path, profile_id: &str, body: &Value) -> Result<Value> {
    let key = key(root, db)?;
    let old = profile(db, profile_id)?;
    let name = if body.get("name").is_some() {
        field(body, "name", 1, 80)?
    } else {
        old["name"].as_str().unwrap_or("").into()
    };
    let provider = get_provider(body, old["provider"].as_str())?;
    let model = if body.get("model").is_some() {
        field(body, "model", 1, 120)?
    } else {
        old["model"].as_str().unwrap_or("").into()
    };
    let url = if let Some(value) = body.get("baseUrl") {
        base_url(value)?
    } else {
        old["baseUrl"].as_str().map(str::to_string)
    };
    let local = is_local(&provider, body["isLocal"].as_bool());
    if local {
        if let Some(url) = &url {
            crate::model::validate_local_endpoint(url)?;
        }
    }
    let secret = body["apiKey"].as_str().unwrap_or("").trim();
    if secret.encode_utf16().count() > 400 {
        return Err("API 密钥过长。".into());
    }
    let encrypted = if body["clearApiKey"] == true {
        None
    } else if !secret.is_empty() {
        Some(secrets::encrypt(&key, secret)?)
    } else {
        old["apiKeyEncrypted"].as_str().map(str::to_string)
    };
    if !local && encrypted.is_none() {
        return Err("该供应商需要 API 密钥。".into());
    }
    execute(db,"UPDATE ModelProfile SET name=?,provider=?,model=?,baseUrl=?,apiKeyEncrypted=?,isLocal=?,updatedAt=? WHERE id=?",
        &[json!(name),json!(provider),json!(model),json!(url),json!(encrypted),json!(local),json!(now()),json!(profile_id)])?;
    Ok(json!({"profile":view(&profile(db,profile_id)?,Some(&key))}))
}

fn delete(db: &mut Connection, profile_id: &str) -> Result<Value> {
    let old = query(
        db,
        "SELECT * FROM ModelProfile WHERE id=?",
        &[json!(profile_id)],
    )?
    .into_iter()
    .next();
    let Some(old) = old else {
        return Ok(json!({"ok":true}));
    };
    let tx = db.transaction().map_err(|e| e.to_string())?;
    execute(
        &tx,
        "DELETE FROM ModelProfile WHERE id=?",
        &[json!(profile_id)],
    )?;
    if old["isDefault"] == true {
        let next = query(
            &tx,
            "SELECT id FROM ModelProfile ORDER BY updatedAt DESC LIMIT 1",
            &[],
        )?
        .into_iter()
        .next();
        if let Some(next) = next {
            execute(
                &tx,
                "UPDATE ModelProfile SET isDefault=1,updatedAt=? WHERE id=?",
                &[json!(now()), next["id"].clone()],
            )?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(json!({"ok":true}))
}

fn default(db: &mut Connection, profile_id: &str) -> Result<Value> {
    profile(db, profile_id)?;
    let tx = db.transaction().map_err(|e| e.to_string())?;
    execute(&tx, "UPDATE ModelProfile SET isDefault=0", &[])?;
    execute(
        &tx,
        "UPDATE ModelProfile SET isDefault=1,updatedAt=? WHERE id=?",
        &[json!(now()), json!(profile_id)],
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(json!({"ok":true}))
}

fn set_key(db: &Connection, root: &Path, body: &Value) -> Result<Value> {
    let hex_key = field(body, "key", 64, 64)?;
    secrets::restore_key(root, db, &hex_key)?;
    Ok(json!({"ok":true}))
}

fn test_connection(db: &Connection, root: &Path, profile_id: &str) -> Result<Value> {
    let row = profile(db, profile_id)?;
    let key = key(root, db)?;
    let provider = row["provider"].as_str().ok_or("供应商无效。")?;
    let model = row["model"].as_str().ok_or("模型无效。")?;
    let secret = row["apiKeyEncrypted"]
        .as_str()
        .map(|value| secrets::decrypt(&key, value))
        .transpose()?;
    let local = row["isLocal"]
        .as_bool()
        .unwrap_or(matches!(provider, "ollama" | "lmstudio"));
    let base = row["baseUrl"]
        .as_str()
        .filter(|value| !value.is_empty())
        .unwrap_or(match provider {
            "ollama" => "http://localhost:11434/v1",
            "lmstudio" => "http://localhost:1234/v1",
            "anthropic" => "https://api.anthropic.com",
            _ => "https://api.openai.com/v1",
        });
    if local {
        crate::model::validate_local_endpoint(base)?;
    }
    if !local && secret.is_none() {
        return Err("该供应商需要 API 密钥。".into());
    }
    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("无法初始化网络请求：{e}"))?;
    let prompt = "回复“ok”两个字符即可。";
    let result = probe_connection(db, &client, provider, model, base, secret.as_deref(), prompt);
    let note = match &result {
        Ok(_) => format!("✓ 正常：{model} 响应正常"),
        Err(error) => format!("✗ 失败：{error}"),
    };
    execute(
        db,
        "UPDATE ModelProfile SET statusNote=?,lastCheckedAt=?,updatedAt=? WHERE id=?",
        &[
            json!(note.chars().take(200).collect::<String>()),
            json!(now()),
            json!(now()),
            json!(profile_id),
        ],
    )?;
    result.map(|sample| json!({"ok":true,"sample":sample.chars().take(120).collect::<String>()}))
}

fn send_probe(
    db: &Connection,
    client: &reqwest::blocking::Client,
    provider: &str,
    model: &str,
    base: &str,
    secret: Option<&str>,
    prompt: &str,
    max_tokens: u32,
    disable_thinking: bool,
) -> std::result::Result<(reqwest::StatusCode, String), String> {
    let usage_id = crate::token_usage::unscoped(db, model)?;
    let request = if provider == "anthropic" {
        client
            .post(format!("{}/v1/messages", base.trim_end_matches('/')))
            .header("x-api-key", secret.unwrap_or(""))
            .header("anthropic-version", "2023-06-01")
            .json(&json!({
                "model": model,
                "max_tokens": max_tokens,
                "messages": [{"role": "user", "content": prompt}],
                "temperature": 0
            }))
    } else {
        let mut body = json!({
            "model": model,
            "messages": [{"role": "user", "content": prompt}],
            "max_tokens": max_tokens,
            "temperature": 0
        });
        if disable_thinking {
            body["thinking"] = json!({"type": "disabled"});
        }
        let request = client
            .post(format!("{}/chat/completions", base.trim_end_matches('/')))
            .json(&body);
        if let Some(secret) = secret {
            request.bearer_auth(secret)
        } else {
            request
        }
    };
    let response = match request.send() {
        Ok(response) => response,
        Err(e) => {
            crate::token_usage::finish(db, &usage_id, &Value::Null, provider)?;
            return Err(format!("无法连接模型接口：{e}"));
        }
    };
    let status = response.status();
    let content = response
        .text()
        .map_err(|e| format!("读取模型响应失败：{e}"))?;
    let usage_data = serde_json::from_str::<Value>(&content).unwrap_or(Value::Null);
    crate::token_usage::finish(db, &usage_id, &usage_data, provider)?;
    Ok((status, content))
}

fn empty_probe_error(provider: &str, data: &Value, finish_reason: &str) -> String {
    if crate::model::is_truncated_reason(finish_reason) {
        "模型输出达到长度上限，未返回正文内容（若使用推理模型，可能思考过程耗尽了输出上限）。"
    } else if finish_reason == "content_filter" {
        "模型未返回内容：内容被模型服务过滤。"
    } else if crate::model::has_reasoning_content(provider, data) {
        "模型仅返回了思考过程，未输出正文内容。"
    } else {
        "模型响应缺少内容。"
    }
    .into()
}

fn probe_connection(
    db: &Connection,
    client: &reqwest::blocking::Client,
    provider: &str,
    model: &str,
    base: &str,
    secret: Option<&str>,
    prompt: &str,
) -> Result<String> {
    let official_deepseek = crate::model::is_official_deepseek(base);
    let deepseek_like = official_deepseek || crate::model::is_deepseek_model(model);
    let (status, content) = send_probe(db, client, provider, model, base, secret, prompt, 512, false)?;
    if !status.is_success() {
        return Err(format!(
            "模型接口返回 {}：{}",
            status.as_u16(),
            content.chars().take(300).collect::<String>()
        ));
    }
    let data: Value = serde_json::from_str(&content).map_err(|_| "模型响应不是有效 JSON。")?;
    let (sample, finish_reason) = crate::model::response_content(provider, &data);
    if let Some(sample) = sample {
        return Ok(sample.to_string());
    }
    let first_error = empty_probe_error(provider, &data, finish_reason);
    let should_retry = !["content_filter", "aborted"].contains(&finish_reason)
        && (crate::model::is_truncated_reason(finish_reason)
            || crate::model::has_reasoning_content(provider, &data)
            || deepseek_like);
    if !should_retry {
        return Err(first_error);
    }

    let disable_thinking = provider != "anthropic" && deepseek_like;
    let (status, content) =
        send_probe(db, client, provider, model, base, secret, prompt, 2048, disable_thinking)?;
    let (status, content) =
        if !status.is_success() && disable_thinking && !official_deepseek && matches!(status.as_u16(), 400 | 422) {
            send_probe(db, client, provider, model, base, secret, prompt, 2048, false)?
        } else {
            (status, content)
        };
    if !status.is_success() {
        return Err(if disable_thinking && !official_deepseek && matches!(status.as_u16(), 400 | 422) {
            first_error
        } else {
            format!(
                "模型接口返回 {}：{}",
                status.as_u16(),
                content.chars().take(300).collect::<String>()
            )
        });
    }
    let data: Value = serde_json::from_str(&content).map_err(|_| "模型响应不是有效 JSON。")?;
    let (sample, finish_reason) = crate::model::response_content(provider, &data);
    sample
        .map(str::to_string)
        .ok_or_else(|| empty_probe_error(provider, &data, finish_reason))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    fn read_http_body(stream: &mut std::net::TcpStream) -> Value {
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut input = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let count = stream.read(&mut chunk).unwrap();
            assert!(count > 0);
            input.extend_from_slice(&chunk[..count]);
            if let Some(end) = input.windows(4).position(|value| value == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&input[..end]).to_lowercase();
                let length = headers
                    .lines()
                    .find_map(|line| {
                        line.strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap();
                if input.len() < end + 4 + length {
                    continue;
                }
                return serde_json::from_slice(&input[end + 4..end + 4 + length]).unwrap();
            }
        }
    }

    fn write_http(stream: &mut std::net::TcpStream, status: &str, payload: &Value) {
        let body = payload.to_string();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
    }

    #[test]
    fn probe_gives_reasoning_models_headroom_and_retries_without_thinking_or_falls_back_on_400() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("schema.sql")).unwrap();
        crate::token_usage::migrate(&db).unwrap();
        let client = reqwest::blocking::Client::new();

        // Case 1: DeepSeek model exhausts 512 tokens thinking, then succeeds when thinking is disabled on retry.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s1, _) = listener.accept().unwrap();
            let req1 = read_http_body(&mut s1);
            assert_eq!(req1["max_tokens"], 512);
            assert!(req1.get("thinking").is_none());
            write_http(
                &mut s1,
                "200 OK",
                &json!({
                    "choices": [{
                        "message": {"content": "", "reasoning_content": "先想一下……"},
                        "finish_reason": "length"
                    }],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 512, "total_tokens": 522}
                }),
            );

            let (mut s2, _) = listener.accept().unwrap();
            let req2 = read_http_body(&mut s2);
            assert_eq!(req2["max_tokens"], 2048);
            assert_eq!(req2["thinking"], json!({"type": "disabled"}));
            write_http(
                &mut s2,
                "200 OK",
                &json!({
                    "choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 2, "total_tokens": 12}
                }),
            );
        });
        let sample = probe_connection(
            &db,
            &client,
            "openai-compatible",
            "deepseek-v4.1-flash",
            &format!("http://{address}"),
            Some("key"),
            "回复“ok”两个字符即可。",
        )
        .unwrap();
        assert_eq!(sample, "ok");
        server.join().unwrap();

        // Case 2: Relay rejects `thinking` with HTTP 400; fallback retries at 2048 without `thinking` and succeeds.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s1, _) = listener.accept().unwrap();
            let _ = read_http_body(&mut s1);
            write_http(
                &mut s1,
                "200 OK",
                &json!({
                    "choices": [{
                        "message": {"content": "", "reasoning_content": "思考中"},
                        "finish_reason": "length"
                    }]
                }),
            );

            let (mut s2, _) = listener.accept().unwrap();
            let req2 = read_http_body(&mut s2);
            assert_eq!(req2["thinking"], json!({"type": "disabled"}));
            write_http(&mut s2, "400 Bad Request", &json!({"error": "unknown field: thinking"}));

            let (mut s3, _) = listener.accept().unwrap();
            let req3 = read_http_body(&mut s3);
            assert_eq!(req3["max_tokens"], 2048);
            assert!(req3.get("thinking").is_none());
            write_http(
                &mut s3,
                "200 OK",
                &json!({"choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}]}),
            );
        });
        let sample = probe_connection(
            &db,
            &client,
            "openai-compatible",
            "deepseek-v4.1-flash",
            &format!("http://{address}"),
            Some("key"),
            "回复“ok”两个字符即可。",
        )
        .unwrap();
        assert_eq!(sample, "ok");
        server.join().unwrap();
    }
}
