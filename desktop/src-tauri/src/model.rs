use crate::{
    database::{one, Result},
    secrets,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

pub struct Profile {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub is_local: bool,
    pub api_key: Option<String>,
}

pub fn validate_local_endpoint(base_url: &str) -> Result<()> {
    let url = url::Url::parse(base_url).map_err(|_| "服务地址格式无效。")?;
    let local = match url.host() {
        Some(url::Host::Domain(host)) => host == "localhost" || host.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Some(url::Host::Ipv6(ip)) => {
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
        }
        None => false,
    };
    if !local {
        return Err("本地端点只能使用本机或内网地址；远端服务请关闭「本地端点」。".into());
    }
    Ok(())
}

pub fn resolve(db: &Connection, root: &Path, id: &str) -> Result<Profile> {
    let row = one(db, "SELECT * FROM ModelProfile WHERE id=?", &[json!(id)])?;
    let provider = row["provider"]
        .as_str()
        .ok_or("模型供应商无效。")?
        .to_string();
    let base_url = row["baseUrl"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(match provider.as_str() {
            "ollama" => "http://localhost:11434/v1",
            "lmstudio" => "http://localhost:1234/v1",
            "anthropic" => "https://api.anthropic.com",
            _ => "https://api.openai.com/v1",
        })
        .trim_end_matches('/')
        .to_string();
    let api_key = row["apiKeyEncrypted"]
        .as_str()
        .map(|ciphertext| secrets::decrypt(&secrets::ensure_key(root, db)?, ciphertext))
        .transpose()?;
    let is_local = row["isLocal"]
        .as_bool()
        .unwrap_or(matches!(provider.as_str(), "ollama" | "lmstudio"));
    if is_local {
        validate_local_endpoint(&base_url)?;
    }
    if !is_local && api_key.is_none() {
        return Err("该供应商需要 API 密钥。".into());
    }
    Ok(Profile {
        provider,
        model: row["model"].as_str().ok_or("模型名无效。")?.into(),
        base_url,
        is_local,
        api_key,
    })
}

fn extract_json(text: &str) -> Result<Value> {
    let trimmed = text.trim();
    let body = if trimmed.starts_with("```") {
        trimmed
            .strip_prefix("```json")
            .or_else(|| trimmed.strip_prefix("```"))
            .and_then(|s| s.strip_suffix("```"))
            .unwrap_or(trimmed)
            .trim()
    } else {
        trimmed
    };
    let start = body.find('{').ok_or("模型未返回 JSON 对象。")?;
    let end = body.rfind('}').ok_or("模型未返回完整 JSON 对象。")?;
    serde_json::from_str(&body[start..=end]).map_err(|_| "模型输出不是有效 JSON。".into())
}

pub fn request_json(
    profile: &Profile,
    system: &str,
    prompt: &str,
    max_tokens: u32,
    task: &str,
) -> Result<(Value, Value)> {
    request_inner(profile, system, prompt, max_tokens, task, None)
}

pub fn request_tracked(
    db: &Connection,
    run_id: &str,
    profile: &Profile,
    system: &str,
    prompt: &str,
    max_tokens: u32,
    task: &str,
) -> Result<(Value, Value)> {
    request_inner(
        profile,
        system,
        prompt,
        max_tokens,
        task,
        Some((db, run_id)),
    )
}

pub(crate) fn is_official_deepseek(base_url: &str) -> bool {
    url::Url::parse(base_url)
        .ok()
        .is_some_and(|url| url.host_str() == Some("api.deepseek.com"))
}

pub(crate) fn is_deepseek_model(model: &str) -> bool {
    model.to_ascii_lowercase().contains("deepseek")
}

pub(crate) fn is_truncated_reason(reason: &str) -> bool {
    matches!(reason, "length" | "max_tokens")
}

pub(crate) fn response_content<'a>(provider: &str, data: &'a Value) -> (Option<&'a str>, &'a str) {
    let finish_reason = if provider == "anthropic" {
        data["stop_reason"].as_str().unwrap_or("")
    } else {
        data["choices"][0]["finish_reason"].as_str().unwrap_or("")
    };
    let content = if provider == "anthropic" {
        data["content"]
            .as_array()
            .and_then(|items| items.iter().find_map(|item| item["text"].as_str()))
    } else {
        data["choices"][0]["message"]["content"].as_str()
    }
    .filter(|value| !value.trim().is_empty());
    (content, finish_reason)
}

pub(crate) fn has_reasoning_content(provider: &str, data: &Value) -> bool {
    if provider == "anthropic" {
        data["content"].as_array().is_some_and(|items| {
            items.iter().any(|item| {
                item["type"] == "thinking"
                    && item["thinking"]
                        .as_str()
                        .is_some_and(|s| !s.trim().is_empty())
            })
        })
    } else {
        ["reasoning_content", "reasoning"].iter().any(|key| {
            data["choices"][0]["message"][key]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
        })
    }
}

fn outline_output_limits(profile: &Profile, official_deepseek: bool, max_tokens: u32) -> (u32, u32) {
    if official_deepseek
        && matches!(
            profile.model.as_str(),
            "deepseek-flash" | "deepseek-v4-pro" | "deepseek-v4.1-flash"
        )
    {
        (max_tokens.max(16_384), max_tokens.max(32_768))
    } else {
        (max_tokens, max_tokens)
    }
}

fn truncation_error(task: &str, empty_content: bool) -> &'static str {
    match (task, empty_content) {
        ("draft", true) => "模型输出达到长度上限，未返回本章正文。请重试，或在模型配置中切换输出上限更高的模型（若使用推理模型，请关闭思考模式后重试）。",
        ("draft", false) => "模型输出达到长度上限，本章草稿被截断。请重试，或在模型配置中切换输出上限更高的模型（若使用推理模型，请关闭思考模式后重试）。",
        ("continuity-fix", true) => "模型输出达到长度上限，未返回修订后的正文。请重试，或切换输出上限更高的模型。",
        ("continuity-fix", false) => "模型输出达到长度上限，修订后的正文被截断，已保留原草稿。请重试，或切换输出上限更高的模型。",
        ("outline", _) => "章纲输出达到模型长度上限，未保存不完整的章纲。请缩短每章概要，或使用输出上限更高的模型。",
        ("chapter-extract-v2", true) => "模型输出达到长度上限，未返回正文。请减小每批章节数或缩小任务范围。",
        ("chapter-extract-v2", false) => "模型输出达到长度上限，任务被截断。请减小每批章节数或缩小任务范围。",
        (_, true) => "模型输出达到长度上限，未返回正文。请重试或缩小任务范围。",
        (_, false) => "模型输出达到长度上限，结果被截断。请重试或缩小任务范围。",
    }
}

fn request_inner(
    profile: &Profile,
    system: &str,
    prompt: &str,
    max_tokens: u32,
    task: &str,
    tracking: Option<(&Connection, &str)>,
) -> Result<(Value, Value)> {
    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| format!("无法初始化模型请求：{e}"))?;
    let mut messages = vec![
        json!({"role":"system","content":format!("{system}\n\n只输出一个 JSON 对象；不要输出解释、不要使用 Markdown 代码块。")}),
        json!({"role":"user","content":prompt}),
    ];
    let official_deepseek = is_official_deepseek(&profile.base_url);
    let deepseek_like = official_deepseek || is_deepseek_model(&profile.model);
    let (initial_tokens, retry_tokens) = match task {
        "outline" => outline_output_limits(profile, official_deepseek, max_tokens),
        "draft" | "continuity-fix" => (
            max_tokens,
            if deepseek_like {
                max_tokens.max(16_384)
            } else {
                max_tokens.max(8192)
            },
        ),
        _ if deepseek_like => (max_tokens.max(8192), max_tokens.max(16_384)),
        _ => (max_tokens, max_tokens.max(8192)),
    };
    // 仅对官方 DeepSeek 非纯推理模型在结构化抽取/检查任务上首轮关闭思考，避免未知字段导致第三方网关 400。
    let is_pure_reasoner = profile.model.to_ascii_lowercase().contains("reasoner");
    let mut disable_thinking = official_deepseek
        && !is_pure_reasoner
        && matches!(
            task,
            "chapter-extract"
                | "chapter-extract-v2"
                | "targeted-understanding"
                | "continuity-check"
                | "draft-memory"
        );
    let mut thinking_fallback_used = false;
    let mut effective_max_tokens = initial_tokens;
    let mut last_error = String::new();
    let mut attempt = 0;
    while attempt < 2 {
        let may_retry = task != "style-sample" && attempt == 0;
        let request = if profile.provider == "anthropic" {
            client
                .post(format!("{}/v1/messages", profile.base_url))
                .header("x-api-key", profile.api_key.as_deref().unwrap_or(""))
                .header("anthropic-version", "2023-06-01")
                .json(&json!({"model":profile.model,"max_tokens":effective_max_tokens,
                    "system":messages[0]["content"],"messages":messages[1..],"temperature":0.2}))
        } else {
            let mut body = json!({"model":profile.model,"messages":messages,"temperature":0.2,
                "max_tokens":effective_max_tokens,"response_format":{"type":"json_object"}});
            if disable_thinking {
                body["thinking"] = json!({"type":"disabled"});
            }
            let request = client
                .post(format!("{}/chat/completions", profile.base_url))
                .json(&body);
            if let Some(api_key) = &profile.api_key {
                request.bearer_auth(api_key)
            } else {
                request
            }
        };
        let request_id = tracking
            .map(|(db, run)| crate::token_usage::begin(db, run, &profile.model))
            .transpose()?;
        let response = match request.send() {
            Ok(response) => response,
            Err(e) => {
                if let (Some((db, _)), Some(id)) = (tracking, request_id.as_deref()) {
                    crate::token_usage::finish(db, id, &Value::Null, &profile.provider)?;
                }
                return Err(format!("无法连接模型接口：{e}"));
            }
        };
        let status = response.status();
        let text_result = response.text();
        let data = text_result
            .as_ref()
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(text).ok())
            .unwrap_or(Value::Null);
        if let (Some((db, _)), Some(id)) = (tracking, request_id.as_deref()) {
            crate::token_usage::finish(db, id, &data, &profile.provider)?;
        }
        let text = text_result.map_err(|e| format!("读取模型响应失败：{e}"))?;
        if !status.is_success() {
            if disable_thinking
                && !thinking_fallback_used
                && matches!(status.as_u16(), 400 | 422)
            {
                disable_thinking = false;
                thinking_fallback_used = true;
                continue;
            }
            return Err(format!(
                "模型接口返回 {}：{}",
                status.as_u16(),
                text.chars().take(300).collect::<String>()
            ));
        }
        let data: Value = serde_json::from_str(&text).map_err(|_| "模型响应不是有效 JSON。")?;
        let (content, finish_reason) = response_content(&profile.provider, &data);
        let truncated = is_truncated_reason(finish_reason);
        if truncated && may_retry {
            effective_max_tokens = retry_tokens;
            disable_thinking = deepseek_like;
            let instruction = match task {
                "outline" => "保留原要求的本篇范围、指定章数和原著对照关系。精简每章概要和关键节拍，去掉解释与重复描述。直接返回完整的章纲 JSON，不写正文。",
                "draft" => "请精简思考，参考原要求的目标字数，在完整呈现本章情节后自然收束。直接输出完整且合法的 JSON 对象 {\"title\":string,\"content\":string}。",
                "continuity-fix" => "请精简思考，直接基于原草稿定向修订矛盾并保持完整篇幅，输出完整且合法的 JSON 对象 {\"title\":string,\"content\":string}，不要输出任何额外说明。",
                _ => "请精简思考与表述，只保留关键结论并控制条目精简，直接输出完整且合法的 JSON 对象，不要输出额外解释。",
            };
            messages[1]["content"] = json!(format!(
                "{prompt}\n\n【重试要求】上一次输出达到长度上限。{instruction}"
            ));
            attempt += 1;
            continue;
        }
        let Some(content) = content else {
            let empty_err = if truncated {
                truncation_error(task, true)
            } else if finish_reason == "content_filter" {
                "模型未返回正文：内容被模型服务过滤。"
            } else if has_reasoning_content(&profile.provider, &data) {
                "模型仅返回了思考过程，未输出正文内容；请重试或切换非推理模型。"
            } else {
                "模型响应缺少内容。"
            };
            if may_retry && deepseek_like && !["content_filter", "aborted"].contains(&finish_reason)
            {
                last_error = empty_err.into();
                disable_thinking = true;
                effective_max_tokens = effective_max_tokens.max(8192);
                messages[1]["content"] = json!(format!(
                    "{prompt}\n\n请直接输出非空 JSON 对象，以 {{ 开始、以 }} 结束；不要解释。"
                ));
                attempt += 1;
                continue;
            }
            return Err(empty_err.into());
        };
        if truncated {
            return Err(truncation_error(task, false).into());
        }
        match extract_json(content).and_then(|parsed| {
            crate::model_schema::validate(task, &parsed)?;
            Ok(parsed)
        }) {
            Ok(parsed) => {
                let usage = if profile.provider == "anthropic" {
                    json!({"promptTokens":data["usage"]["input_tokens"],"completionTokens":data["usage"]["output_tokens"],
                        "totalTokens":data["usage"]["input_tokens"].as_u64().unwrap_or(0)+data["usage"]["output_tokens"].as_u64().unwrap_or(0)})
                } else {
                    json!({"promptTokens":data["usage"]["prompt_tokens"],"completionTokens":data["usage"]["completion_tokens"],
                        "totalTokens":data["usage"]["total_tokens"]})
                };
                return Ok((parsed, usage));
            }
            Err(error) => {
                if task == "style-sample" {
                    return Err(error);
                }
                last_error = error;
                if attempt == 0 {
                    messages.push(json!({"role":"assistant","content":content.chars().take(4000).collect::<String>()}));
                    messages.push(json!({"role":"user","content":format!("上一次输出无法解析：{last_error}。请仅重新输出符合要求的 JSON 对象。")}));
                }
                attempt += 1;
            }
        }
    }
    Err(last_error)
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

    fn write_json(stream: &mut std::net::TcpStream, payload: &Value) {
        let body = payload.to_string();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
        .unwrap();
    }

    fn mock_profile(provider: &str, address: std::net::SocketAddr) -> Profile {
        Profile {
            provider: provider.into(),
            model: "mock-model".into(),
            base_url: format!("http://{address}"),
            is_local: true,
            api_key: Some("test-key".into()),
        }
    }

    #[test]
    fn outline_budget_is_raised_for_supported_deepseek_models() {
        let address = "127.0.0.1:1".parse().unwrap();
        let mut profile = mock_profile("openai-compatible", address);
        assert_eq!(outline_output_limits(&profile, true, 8192), (8192, 8192));
        for model in ["deepseek-flash", "deepseek-v4-pro", "deepseek-v4.1-flash"] {
            profile.model = model.into();
            assert_eq!(outline_output_limits(&profile, false, 8192), (8192, 8192));
            assert_eq!(outline_output_limits(&profile, true, 8192), (16_384, 32_768));
        }
    }

    #[test]
    fn outline_retries_truncation_with_the_original_scope_and_a_complete_response() {
        let prompt = "为「故人来信」排出 2 章，保留原著对照关系。";
        let chapters = json!([
            {"title": "故人来信", "summary": "收到故人来信", "sourceRelation": "original"},
            {"title": "灯火谜底", "summary": "解开灯火之谜", "sourceRelation": "adapt", "originalChapterRef": "原著第145章"}
        ]);
        for truncated in ["", "{\"chapters\":[{\"title\":\"故人来信"] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let complete = json!({"chapters": chapters, "notes": "", "conflicts": []}).to_string();
            let server = std::thread::spawn(move || {
                for (retry, content, finish_reason) in [
                    (false, truncated, "length"),
                    (true, complete.as_str(), "stop"),
                ] {
                    let (mut stream, _) = listener.accept().unwrap();
                    let req = read_http_body(&mut stream);
                    assert_eq!(req["max_tokens"], 8192);
                    let messages = req["messages"].as_array().unwrap();
                    assert_eq!(messages.len(), 2);
                    let user = messages[1]["content"].as_str().unwrap();
                    assert!(user.starts_with(prompt));
                    assert_eq!(user.contains("保留原要求的本篇范围、指定章数和原著对照关系"), retry);
                    write_json(
                        &mut stream,
                        &json!({"choices":[{"message":{"content":content},"finish_reason":finish_reason}]}),
                    );
                }
            });
            let profile = mock_profile("openai-compatible", address);
            let (output, _) = request_json(&profile, "system", prompt, 8192, "outline").unwrap();
            assert_eq!(output["chapters"], chapters);
            server.join().unwrap();
        }
    }

    #[test]
    fn style_sample_returns_validation_failure_on_its_only_request() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_http_body(&mut stream);
            write_json(
                &mut stream,
                &json!({"choices":[{"message":{"content":"{}"},"finish_reason":"stop"}]}),
            );
        });
        let profile = mock_profile("openai", address);
        let error = request_json(&profile, "system", "prompt", 2400, "style-sample").unwrap_err();
        assert_eq!(error, "guide 必须是字符串");
        server.join().unwrap();
    }

    #[test]
    fn draft_retries_once_after_partial_truncation_and_succeeds() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s1, _) = listener.accept().unwrap();
            let req1 = read_http_body(&mut s1);
            assert_eq!(req1["max_tokens"], 4096);
            write_json(
                &mut s1,
                &json!({
                    "choices": [{
                        "message": {"content": "{\"title\":\"银色符箓\",\"content\":\"截断前"},
                        "finish_reason": "length"
                    }],
                    "usage": {"prompt_tokens": 100, "completion_tokens": 4096, "total_tokens": 4196}
                }),
            );

            let (mut s2, _) = listener.accept().unwrap();
            let req2 = read_http_body(&mut s2);
            assert_eq!(req2["max_tokens"], 8192);
            assert_eq!(req2["messages"].as_array().unwrap().len(), 2);
            assert!(req2["messages"][1]["content"]
                .as_str()
                .unwrap()
                .contains("参考原要求的目标字数"));
            let output = json!({"title": "银色符箓", "content": "正".repeat(1650)}).to_string();
            write_json(
                &mut s2,
                &json!({
                    "choices": [{
                        "message": {"content": output},
                        "finish_reason": "stop"
                    }],
                    "usage": {"prompt_tokens": 120, "completion_tokens": 2100, "total_tokens": 2220}
                }),
            );
        });

        let profile = mock_profile("openai", address);
        let (output, usage) =
            request_json(&profile, "system", "prompt", 4096, "draft").unwrap();
        assert_eq!(output["title"], "银色符箓");
        assert_eq!(usage["totalTokens"], 2220);
        server.join().unwrap();
    }

    #[test]
    fn draft_retries_after_empty_length_truncation_and_reports_accurate_error_if_repeated() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for expected_max in [4096, 8192] {
                let (mut stream, _) = listener.accept().unwrap();
                let req = read_http_body(&mut stream);
                assert_eq!(req["max_tokens"], expected_max);
                write_json(
                    &mut stream,
                    &json!({
                        "choices": [{
                            "message": {"content": ""},
                            "finish_reason": "length"
                        }],
                        "usage": {"prompt_tokens": 100, "completion_tokens": expected_max, "total_tokens": 100 + expected_max}
                    }),
                );
            }
        });

        let profile = mock_profile("openai", address);
        let err = request_json(&profile, "system", "prompt", 4096, "draft").unwrap_err();
        assert!(err.contains("未返回本章正文"), "unexpected error: {err}");
        assert!(!err.contains("每批章节数"), "unexpected error: {err}");
        server.join().unwrap();
    }

    #[test]
    fn anthropic_draft_truncation_retries_with_valid_single_user_message() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s1, _) = listener.accept().unwrap();
            let req1 = read_http_body(&mut s1);
            assert_eq!(req1["messages"].as_array().unwrap().len(), 1);
            write_json(
                &mut s1,
                &json!({
                    "content": [{"type": "text", "text": "{\"title\":\"银色符箓\",\"content\":\"未完"}],
                    "stop_reason": "max_tokens",
                    "usage": {"input_tokens": 50, "output_tokens": 4096}
                }),
            );

            let (mut s2, _) = listener.accept().unwrap();
            let req2 = read_http_body(&mut s2);
            assert_eq!(req2["messages"].as_array().unwrap().len(), 1);
            assert_eq!(req2["messages"][0]["role"], "user");
            assert_eq!(req2["max_tokens"], 8192);
            let output = json!({"title": "银色符箓", "content": "文".repeat(1900)}).to_string();
            write_json(
                &mut s2,
                &json!({
                    "content": [{"type": "text", "text": output}],
                    "stop_reason": "end_turn",
                    "usage": {"input_tokens": 60, "output_tokens": 1950}
                }),
            );
        });

        let profile = mock_profile("anthropic", address);
        let (output, _) = request_json(&profile, "system", "prompt", 4096, "draft").unwrap();
        assert_eq!(output["title"], "银色符箓");
        server.join().unwrap();
    }

    #[test]
    fn truncation_error_messages_match_task_scope() {
        let batch_err = truncation_error("chapter-extract-v2", false);
        assert!(batch_err.contains("每批章节数"));

        let draft_err = truncation_error("draft", false);
        assert!(draft_err.contains("本章草稿被截断"));
        assert!(!draft_err.contains("每批章节数"));

        let outline_err = truncation_error("outline", false);
        assert!(outline_err.contains("未保存不完整的章纲"));
        assert!(!outline_err.contains("每批章节数"));
    }

    #[test]
    fn analysis_task_truncation_raises_budget_and_retries_for_deepseek() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s1, _) = listener.accept().unwrap();
            let req1 = read_http_body(&mut s1);
            assert_eq!(req1["max_tokens"], 8192);
            assert!(req1.get("thinking").is_none());
            write_json(
                &mut s1,
                &json!({
                    "choices": [{
                        "message": {"content": "{\"items\":[{\"category\":\"character\""},
                        "finish_reason": "length"
                    }]
                }),
            );

            let (mut s2, _) = listener.accept().unwrap();
            let req2 = read_http_body(&mut s2);
            assert_eq!(req2["max_tokens"], 16384);
            assert_eq!(req2["thinking"], json!({"type": "disabled"}));
            assert!(req2["messages"][1]["content"]
                .as_str()
                .unwrap()
                .contains("请精简思考与表述"));
            write_json(
                &mut s2,
                &json!({
                    "choices": [{
                        "message": {"content": "{\"items\":[]}"},
                        "finish_reason": "stop"
                    }]
                }),
            );
        });

        let mut profile = mock_profile("openai-compatible", address);
        profile.model = "deepseek-v4.1-flash".into();
        let (output, _) = request_json(&profile, "system", "prompt", 4096, "draft-memory").unwrap();
        assert_eq!(output, json!({"items": []}));
        server.join().unwrap();
    }
}
