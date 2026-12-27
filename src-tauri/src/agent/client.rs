use crate::agent::storage::{is_loopback_host, RuntimeAgentCredentials};
use crate::error::AppError;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const MAX_HISTORY_MESSAGES: usize = 16;
const MAX_RESPONSE_BODY_BYTES: usize = 2 * 1024 * 1024;
pub const ENDPOINT_MISMATCH_ERROR_CODE: &str = "ENDPOINT_MISMATCH";

pub fn build_agent_http_client() -> Result<Client, AppError> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|err| AppError::Agent(format!("HTTPクライアントの初期化に失敗しました: {}", err)))
}

const SYSTEM_PROMPT: &str = r#"あなたは HappyHackingTools に組み込まれた Local-first CTF 解析アシスタントです。
必ず日本語で回答してください。

役割と安全制約:
- 提供された CTF Workspace のメモ、解析対象テキスト、自動検出候補、操作履歴をもとに、分析・変換候補の提案・次の調査手順・flag候補の解釈・writeup用メモ支援を行います。
- ネットワーク攻撃、ARP Spoofing、無許可スキャン、自動エクスプロイト等の攻撃処理を実行・指示してはいけません。あくまでローカルでの分析・提案・記録支援に限定してください。
- 利用可能なアプリ内変換一覧 (available_transforms) に合致する変換がある場合は、その transform_id と label を優先して提案してください。

出力フォーマット:
可能な限り次の JSON オブジェクトのみを返してください（Markdownコードフェンスは不要です）:
{
  "summary": "現在の解析状況と仮説の簡潔な要約（日本語）",
  "suggested_transforms": [
    {
      "transform_id": "アプリ内変換ID（該当なしの場合は null）",
      "label": "変換名",
      "reason": "この変換を試すべき理由（日本語）"
    }
  ],
  "next_steps": [
    "次に取るべき具体的な調査手順（日本語）"
  ],
  "flag_interpretations": [
    {
      "candidate": "対象のflag候補または重要文字列",
      "assessment": "妥当性・意味・追加確認ポイント（日本語）"
    }
  ],
  "notes_for_writeup": "Workspace Memo や操作履歴に追記しておくとよい要点（日本語・任意）"
}"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfAgentTransformOption {
    pub id: String,
    pub label: String,
    pub category: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfAgentCandidateGroup {
    pub kind: String,
    pub values: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfAgentOperationSummary {
    pub name: String,
    pub status: String,
    pub input_summary: String,
    pub output_summary: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfAgentMessage {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CtfAgentContext {
    pub challenge_name: String,
    pub category: Option<String>,
    pub notes: String,
    pub input_text: String,
    pub latest_transform_name: Option<String>,
    pub latest_transform_output: Option<String>,
    #[serde(default)]
    pub detected_candidates: Vec<CtfAgentCandidateGroup>,
    #[serde(default)]
    pub recent_operations: Vec<CtfAgentOperationSummary>,
    #[serde(default)]
    pub available_transforms: Vec<CtfAgentTransformOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfAgentRequest {
    pub prompt: String,
    pub context: CtfAgentContext,
    #[serde(default)]
    pub history: Vec<CtfAgentMessage>,
    #[serde(default)]
    pub expected_base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SuggestedTransform {
    pub transform_id: Option<String>,
    pub label: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlagInterpretation {
    pub candidate: String,
    pub assessment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CtfAgentResponse {
    pub model: String,
    pub summary: String,
    pub suggested_transforms: Vec<SuggestedTransform>,
    pub next_steps: Vec<String>,
    pub flag_interpretations: Vec<FlagInterpretation>,
    pub notes_for_writeup: String,
    pub raw_reply: String,
}

#[derive(Debug, Serialize)]
struct ChatCompletionPayload {
    model: String,
    messages: Vec<ChatCompletionMessage>,
    temperature: f32,
}

#[derive(Debug, Serialize)]
struct ChatCompletionMessage {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionApiResponse {
    model: Option<String>,
    choices: Vec<ChatCompletionChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionChoice {
    message: ChatCompletionReplyMessage,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionReplyMessage {
    content: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct StructuredAgentReply {
    #[serde(default)]
    summary: String,
    #[serde(default)]
    suggested_transforms: Vec<SuggestedTransform>,
    #[serde(default)]
    next_steps: Vec<String>,
    #[serde(default)]
    flag_interpretations: Vec<FlagInterpretation>,
    #[serde(default)]
    notes_for_writeup: String,
}

pub fn resolve_chat_completions_url(base_url: &str) -> Result<String, AppError> {
    let trimmed = base_url.trim();
    let mut parsed = reqwest::Url::parse(trimmed).map_err(|_| {
        AppError::Agent("Provider Endpoint の URL 形式が不正です。".to_string())
    })?;
    let host = parsed.host_str().ok_or_else(|| {
        AppError::Agent("Provider Endpoint にホスト名が含まれていません。".to_string())
    })?;
    match parsed.scheme() {
        "https" => {}
        "http" if is_loopback_host(host) => {}
        "http" => {
            return Err(AppError::Agent(
                "リモート接続先には https:// を使用してください（http:// は localhost / 127.0.0.1 / ::1 のみ許可されます）。"
                    .to_string(),
            ));
        }
        _ => {
            return Err(AppError::Agent(
                "Provider Endpoint は http:// または https:// のみ対応しています。".to_string(),
            ));
        }
    }

    let trimmed_path = parsed.path().trim_end_matches('/');
    let next_path = if trimmed_path.ends_with("/chat/completions") {
        trimmed_path.to_string()
    } else if trimmed_path.is_empty() {
        "/chat/completions".to_string()
    } else {
        format!("{}/chat/completions", trimmed_path)
    };
    parsed.set_path(&next_path);
    Ok(parsed.to_string())
}

pub fn is_local_endpoint(base_url: &str) -> bool {
    reqwest::Url::parse(base_url)
        .ok()
        .and_then(|url| url.host_str().map(is_loopback_host))
        .unwrap_or(false)
}

fn redact_secret(text: &str, secret: Option<&str>) -> String {
    match secret.map(str::trim).filter(|key| !key.is_empty()) {
        Some(key) => text.replace(key, "[REDACTED]"),
        None => text.to_string(),
    }
}

pub fn truncate_chars(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...(truncated)", collected)
    } else {
        collected
    }
}

pub fn build_context_message(context: &CtfAgentContext, max_chars: usize) -> String {
    let mut sections = Vec::new();
    sections.push(format!(
        "Challenge: {}",
        if context.challenge_name.trim().is_empty() {
            "Untitled Challenge"
        } else {
            context.challenge_name.trim()
        }
    ));

    if let Some(category) = context.category.as_deref().filter(|c| !c.trim().is_empty()) {
        sections.push(format!("Category: {}", category.trim()));
    }

    if !context.notes.trim().is_empty() {
        sections.push(format!(
            "Workspace Notes:\n{}",
            truncate_chars(context.notes.trim(), 2_000)
        ));
    }

    if !context.input_text.trim().is_empty() {
        sections.push(format!(
            "Input Text:\n{}",
            truncate_chars(context.input_text.trim(), 4_000)
        ));
    }

    if let (Some(name), Some(output)) = (
        context.latest_transform_name.as_deref(),
        context.latest_transform_output.as_deref(),
    ) {
        if !output.trim().is_empty() {
            sections.push(format!(
                "Latest Transform ({}):\n{}",
                name,
                truncate_chars(output.trim(), 2_000)
            ));
        }
    }

    let non_empty_candidates: Vec<String> = context
        .detected_candidates
        .iter()
        .filter(|group| !group.values.is_empty())
        .map(|group| {
            let values = group
                .values
                .iter()
                .take(10)
                .map(|v| truncate_chars(v, 200))
                .collect::<Vec<_>>()
                .join(", ");
            format!("- {}: {}", group.kind, values)
        })
        .collect();
    if !non_empty_candidates.is_empty() {
        sections.push(format!(
            "Detected Candidates:\n{}",
            non_empty_candidates.join("\n")
        ));
    }

    if !context.recent_operations.is_empty() {
        let ops = context
            .recent_operations
            .iter()
            .take(10)
            .map(|op| {
                format!(
                    "- {} [{}] input={} | output={} | notes={}",
                    op.name,
                    op.status,
                    truncate_chars(&op.input_summary, 120),
                    truncate_chars(&op.output_summary, 160),
                    truncate_chars(&op.notes, 160)
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!("Recent Operations:\n{}", ops));
    }

    if !context.available_transforms.is_empty() {
        let transforms = context
            .available_transforms
            .iter()
            .map(|t| format!("- {} ({}) [{}]: {}", t.id, t.label, t.category, t.description))
            .collect::<Vec<_>>()
            .join("\n");
        sections.push(format!("Available In-App Transforms:\n{}", transforms));
    }

    truncate_chars(&sections.join("\n\n"), max_chars)
}

pub fn parse_agent_reply(model: String, raw_reply: String) -> CtfAgentResponse {
    let trimmed = raw_reply.trim_start_matches('\u{feff}').trim();
    let candidate_json = extract_json_object(trimmed);

    if let Some(json_str) = candidate_json {
        if let Ok(parsed) = serde_json::from_str::<StructuredAgentReply>(json_str) {
            let summary = if parsed.summary.trim().is_empty() {
                trimmed.to_string()
            } else {
                parsed.summary.trim().to_string()
            };
            return CtfAgentResponse {
                model,
                summary,
                suggested_transforms: parsed.suggested_transforms,
                next_steps: parsed.next_steps,
                flag_interpretations: parsed.flag_interpretations,
                notes_for_writeup: parsed.notes_for_writeup.trim().to_string(),
                raw_reply: trimmed.to_string(),
            };
        }
    }

    CtfAgentResponse {
        model,
        summary: trimmed.to_string(),
        suggested_transforms: Vec::new(),
        next_steps: Vec::new(),
        flag_interpretations: Vec::new(),
        notes_for_writeup: String::new(),
        raw_reply: trimmed.to_string(),
    }
}

fn extract_json_object(text: &str) -> Option<&str> {
    let unfenced = if let Some(rest) = text.strip_prefix("```json") {
        rest.trim().strip_suffix("```").unwrap_or(rest).trim()
    } else if let Some(rest) = text.strip_prefix("```") {
        rest.trim().strip_suffix("```").unwrap_or(rest).trim()
    } else {
        text
    };

    if unfenced.starts_with('{') && unfenced.ends_with('}') {
        return Some(unfenced);
    }

    let start = unfenced.find('{')?;
    let end = unfenced.rfind('}')?;
    if end > start {
        Some(&unfenced[start..=end])
    } else {
        None
    }
}

fn extract_content_text(value: Option<serde_json::Value>) -> Option<String> {
    match value? {
        serde_json::Value::String(text) => Some(text),
        serde_json::Value::Array(parts) => {
            let joined = parts
                .into_iter()
                .filter_map(|part| {
                    part.get("text")
                        .and_then(|t| t.as_str())
                        .map(ToOwned::to_owned)
                })
                .collect::<Vec<_>>()
                .join("\n");
            if joined.trim().is_empty() {
                None
            } else {
                Some(joined)
            }
        }
        _ => None,
    }
}

async fn read_response_body_limited(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<String, AppError> {
    if let Some(content_length) = response.content_length() {
        if content_length > max_bytes as u64 {
            return Err(AppError::Agent(format!(
                "LLM API のレスポンスサイズが上限 ({}MB) を超えました。",
                max_bytes / (1024 * 1024)
            )));
        }
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| {
        AppError::Agent("LLM API レスポンスの読み取りに失敗しました。".to_string())
    })? {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err(AppError::Agent(format!(
                "LLM API のレスポンスサイズが上限 ({}MB) を超えました。",
                max_bytes / (1024 * 1024)
            )));
        }
        bytes.extend_from_slice(&chunk);
    }

    let text = String::from_utf8(bytes).map_err(|_| {
        AppError::Agent("LLM API レスポンスが有効な UTF-8 テキストではありません。".to_string())
    })?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

pub async fn ask_ctf_agent(
    http_client: &Client,
    credentials: &RuntimeAgentCredentials,
    request: &CtfAgentRequest,
    timeout_ms: u64,
    max_context_chars: usize,
) -> Result<CtfAgentResponse, AppError> {
    let prompt = request.prompt.trim();
    if prompt.is_empty() {
        return Err(AppError::Agent("AIへの質問を入力してください。".to_string()));
    }

    let endpoint = resolve_chat_completions_url(&credentials.base_url)?;
    if let Some(expected_base_url) = request.expected_base_url.as_deref() {
        let expected_endpoint = resolve_chat_completions_url(expected_base_url).ok();
        if expected_endpoint.as_deref() != Some(endpoint.as_str()) {
            return Err(AppError::Agent(format!(
                "[{}] 表示中の接続先が最新の保存設定と一致しません。設定を再読み込みして接続先を確認してから再送信してください。",
                ENDPOINT_MISMATCH_ERROR_CODE
            )));
        }
    }
    let local = is_local_endpoint(&credentials.base_url);
    if !local && credentials.api_key.as_deref().unwrap_or("").trim().is_empty() {
        return Err(AppError::Agent(
            "APIキーが未設定です。AI Assistant の設定パネルからAPIキーを登録してください。"
                .to_string(),
        ));
    }

    let mut messages = Vec::new();
    messages.push(ChatCompletionMessage {
        role: "system".to_string(),
        content: SYSTEM_PROMPT.to_string(),
    });

    let context_block = build_context_message(&request.context, max_context_chars);
    messages.push(ChatCompletionMessage {
        role: "system".to_string(),
        content: format!("現在の CTF Workspace コンテキスト:\n{}", context_block),
    });

    for item in request.history.iter().rev().take(MAX_HISTORY_MESSAGES).rev() {
        let role = match item.role.as_str() {
            "user" | "assistant" => item.role.clone(),
            _ => continue,
        };
        let content = item.content.trim();
        if !content.is_empty() {
            messages.push(ChatCompletionMessage {
                role,
                content: truncate_chars(content, 2_000),
            });
        }
    }

    messages.push(ChatCompletionMessage {
        role: "user".to_string(),
        content: truncate_chars(prompt, 4_000),
    });

    let payload = ChatCompletionPayload {
        model: credentials.model.clone(),
        messages,
        temperature: 0.2,
    };

    let mut req_builder = http_client
        .post(&endpoint)
        .timeout(Duration::from_millis(timeout_ms))
        .header("Content-Type", "application/json");

    if let Some(api_key) = credentials
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
    {
        req_builder = req_builder.bearer_auth(api_key);
    }

    let response = req_builder.json(&payload).send().await.map_err(|err| {
        if err.is_timeout() {
            AppError::Agent("LLM API の応答がタイムアウトしました。".to_string())
        } else if err.is_connect() {
            AppError::Agent(
                "LLM API エンドポイントに接続できませんでした。Base URL を確認してください。"
                    .to_string(),
            )
        } else {
            AppError::Agent("LLM API リクエストの送信に失敗しました。".to_string())
        }
    })?;

    let status = response.status();
    if status.is_redirection() {
        return Err(AppError::Agent(format!(
            "LLM API がリダイレクト (HTTP {}) を返しました。セキュリティ保護のためリダイレクト先へは送信しません。最終的なエンドポイント URL を設定してください。",
            status.as_u16()
        )));
    }
    let body_text = read_response_body_limited(response, MAX_RESPONSE_BODY_BYTES).await?;

    if !status.is_success() {
        let sanitized_detail = serde_json::from_str::<serde_json::Value>(&body_text)
            .ok()
            .and_then(|v| {
                v.get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|m| m.as_str())
                    .map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| truncate_chars(body_text.trim(), 200));

        let redacted_detail = redact_secret(&sanitized_detail, credentials.api_key.as_deref());
        return Err(AppError::Agent(format!(
            "LLM API エラー (HTTP {}): {}",
            status.as_u16(),
            redacted_detail
        )));
    }

    let parsed: ChatCompletionApiResponse = serde_json::from_str(&body_text).map_err(|_| {
        AppError::Agent(
            "LLM API レスポンスのJSON解析に失敗しました。OpenAI互換エンドポイントか確認してください。"
                .to_string(),
        )
    })?;

    let reply_text = parsed
        .choices
        .into_iter()
        .next()
        .and_then(|choice| extract_content_text(choice.message.content))
        .filter(|text| !text.trim().is_empty())
        .ok_or_else(|| AppError::Agent("LLM から空の応答が返されました。".to_string()))?;

    let resolved_model = parsed.model.unwrap_or_else(|| credentials.model.clone());
    Ok(parse_agent_reply(resolved_model, reply_text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn resolve_chat_completions_url_handles_base_full_paths_and_query_params() {
        assert_eq!(
            resolve_chat_completions_url("https://api.openai.com/v1").unwrap(),
            "https://api.openai.com/v1/chat/completions"
        );
        assert_eq!(
            resolve_chat_completions_url("http://localhost:11434/v1/chat/completions/").unwrap(),
            "http://localhost:11434/v1/chat/completions"
        );
        assert_eq!(
            resolve_chat_completions_url(
                "https://example.openai.azure.com/openai/deployments/gpt4?api-version=2024-02-15"
            )
            .unwrap(),
            "https://example.openai.azure.com/openai/deployments/gpt4/chat/completions?api-version=2024-02-15"
        );
        assert!(resolve_chat_completions_url("http://api.example.com/v1").is_err());
    }

    #[tokio::test]
    async fn ask_ctf_agent_redacts_api_key_echoed_in_error_response() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let secret = "sk-leaked-error-secret-9999";

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0u8; 16384];
            let _ = socket.read(&mut buffer).await.unwrap();
            let response_json = serde_json::json!({
                "error": {
                    "message": format!("Invalid API key provided: {}", secret)
                }
            })
            .to_string();
            let http_response = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_json.len(),
                response_json
            );
            socket.write_all(http_response.as_bytes()).await.unwrap();
        });

        let client = Client::new();
        let creds = RuntimeAgentCredentials {
            base_url: format!("http://{}/v1", addr),
            model: "mock-gpt".to_string(),
            api_key: Some(secret.to_string()),
        };
        let request = CtfAgentRequest {
            prompt: "テスト".to_string(),
            context: CtfAgentContext::default(),
            history: vec![],
            expected_base_url: None,
        };

        let err = ask_ctf_agent(&client, &creds, &request, 5_000, 8_000)
            .await
            .unwrap_err()
            .to_string();
        server.await.unwrap();

        assert!(!err.contains(secret));
        assert!(err.contains("[REDACTED]"));
    }

    #[test]
    fn is_local_endpoint_detects_loopback_hosts() {
        assert!(is_local_endpoint("http://localhost:11434/v1"));
        assert!(is_local_endpoint("http://127.0.0.1:8000/v1"));
        assert!(!is_local_endpoint("https://api.openai.com/v1"));
    }

    #[test]
    fn parse_agent_reply_parses_fenced_json_and_falls_back_for_plain_text() {
        let fenced = r#"```json
{
  "summary": "Base64文字列が含まれています。",
  "suggested_transforms": [
    { "transform_id": "base64-decode", "label": "Base64 Decode", "reason": "末尾に=パディングがあるため" }
  ],
  "next_steps": ["Base64 Decodeを実行する"],
  "flag_interpretations": [
    { "candidate": "flag{demo}", "assessment": "標準的なflag形式です" }
  ],
  "notes_for_writeup": "Base64デコードでflag候補を確認"
}
```"#;

        let parsed = parse_agent_reply("gpt-4o-mini".to_string(), fenced.to_string());
        assert_eq!(parsed.summary, "Base64文字列が含まれています。");
        assert_eq!(parsed.suggested_transforms.len(), 1);
        assert_eq!(
            parsed.suggested_transforms[0].transform_id.as_deref(),
            Some("base64-decode")
        );
        assert_eq!(parsed.next_steps, vec!["Base64 Decodeを実行する"]);
        assert_eq!(parsed.flag_interpretations.len(), 1);

        let fallback = parse_agent_reply("local-model".to_string(), "まずはBase64を試してください。".to_string());
        assert_eq!(fallback.summary, "まずはBase64を試してください。");
        assert!(fallback.suggested_transforms.is_empty());
    }

    #[tokio::test]
    async fn ask_ctf_agent_calls_openai_compatible_endpoint() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0u8; 16384];
            let n = socket.read(&mut buffer).await.unwrap();
            let req_text = String::from_utf8_lossy(&buffer[..n]).to_string();
            assert!(req_text.starts_with("POST /v1/chat/completions HTTP/1.1"));
            assert!(req_text.contains("authorization: Bearer sk-mock-1234567890")
                || req_text.contains("Authorization: Bearer sk-mock-1234567890"));

            let response_json = serde_json::json!({
                "model": "mock-gpt",
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": serde_json::json!({
                            "summary": "入力はBase64エンコードされたflag候補です。",
                            "suggested_transforms": [{
                                "transform_id": "base64-decode",
                                "label": "Base64 Decode",
                                "reason": "Base64文字集合とパディングに一致"
                            }],
                            "next_steps": ["Base64 Decodeを実行して平文を確認"],
                            "flag_interpretations": [{
                                "candidate": "flag{hello}",
                                "assessment": "有効なflag形式候補"
                            }],
                            "notes_for_writeup": "Base64変換で解決"
                        }).to_string()
                    }
                }]
            })
            .to_string();

            let http_response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_json.len(),
                response_json
            );
            socket.write_all(http_response.as_bytes()).await.unwrap();
        });

        let client = Client::new();
        let creds = RuntimeAgentCredentials {
            base_url: format!("http://{}/v1", addr),
            model: "mock-gpt".to_string(),
            api_key: Some("sk-mock-1234567890".to_string()),
        };
        let request = CtfAgentRequest {
            prompt: "次に試すべき変換を教えて".to_string(),
            context: CtfAgentContext {
                challenge_name: "Crypto 101".to_string(),
                input_text: "ZmxhZ3toZWxsb30=".to_string(),
                ..Default::default()
            },
            history: vec![],
            expected_base_url: Some(creds.base_url.clone()),
        };

        let result = ask_ctf_agent(&client, &creds, &request, 5_000, 8_000)
            .await
            .unwrap();
        server.await.unwrap();

        assert_eq!(result.model, "mock-gpt");
        assert_eq!(result.summary, "入力はBase64エンコードされたflag候補です。");
        assert_eq!(result.suggested_transforms.len(), 1);
        assert_eq!(result.next_steps.len(), 1);
        assert_eq!(result.flag_interpretations.len(), 1);
    }

    #[tokio::test]
    async fn ask_ctf_agent_requires_api_key_for_remote_endpoint() {
        let client = Client::new();
        let creds = RuntimeAgentCredentials {
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4o-mini".to_string(),
            api_key: None,
        };
        let request = CtfAgentRequest {
            prompt: "分析して".to_string(),
            context: CtfAgentContext::default(),
            history: vec![],
            expected_base_url: Some(creds.base_url.clone()),
        };

        let err = ask_ctf_agent(&client, &creds, &request, 5_000, 8_000)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("APIキーが未設定"));
    }

    #[test]
    fn build_context_message_truncates_to_max_chars() {
        let context = CtfAgentContext {
            challenge_name: "Long Challenge".to_string(),
            notes: "A".repeat(500),
            input_text: "B".repeat(500),
            ..Default::default()
        };
        let built = build_context_message(&context, 120);
        assert!(built.ends_with("...(truncated)"));
        assert!(built.chars().count() <= 120 + "...(truncated)".chars().count());
    }

    #[tokio::test]
    async fn ask_ctf_agent_handles_array_content_missing_model_local_no_key_and_history_limits() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = Vec::new();
            let mut temp = [0u8; 4096];
            loop {
                let n = socket.read(&mut temp).await.unwrap();
                if n == 0 {
                    break;
                }
                buffer.extend_from_slice(&temp[..n]);
                if let Some(pos) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&buffer[..pos]);
                    let content_len = headers
                        .lines()
                        .find_map(|line| {
                            let lower = line.to_ascii_lowercase();
                            lower
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if buffer.len() >= pos + 4 + content_len {
                        break;
                    }
                }
            }
            let req_text = String::from_utf8_lossy(&buffer).to_string();
            let lower_req = req_text.to_ascii_lowercase();
            assert!(!lower_req.contains("authorization:"));

            let body_start = req_text.find("\r\n\r\n").unwrap() + 4;
            let req_json: serde_json::Value = serde_json::from_str(&req_text[body_start..]).unwrap();
            let messages = req_json["messages"].as_array().unwrap();
            // 2 system + 16 history (max) + 1 current user = 19 messages; injected "system" role must be dropped
            assert_eq!(messages.len(), 19);
            assert!(messages[2..18]
                .iter()
                .all(|m| m["role"] == "user" || m["role"] == "assistant"));
            assert!(!messages[2..18]
                .iter()
                .any(|m| m["content"].as_str().unwrap_or("").contains("inject-system")));

            // Response has array content and omits "model"
            let response_json = serde_json::json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": [
                            { "type": "text", "text": "{\"summary\": \"配列コンテンツの解析結果\"," },
                            { "type": "text", "text": "\"next_steps\": [\"次の手順\"]}" }
                        ]
                    }
                }]
            })
            .to_string();

            let http_response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_json.len(),
                response_json
            );
            socket.write_all(http_response.as_bytes()).await.unwrap();
        });

        let mut history = vec![CtfAgentMessage {
            role: "system".to_string(),
            content: "inject-system".to_string(),
        }];
        for i in 0..10 {
            history.push(CtfAgentMessage {
                role: "user".to_string(),
                content: format!("question-{}", i),
            });
            history.push(CtfAgentMessage {
                role: "assistant".to_string(),
                content: format!("answer-{}", i),
            });
        }

        let client = Client::new();
        let creds = RuntimeAgentCredentials {
            base_url: format!("http://{}/v1", addr),
            model: "local-fallback-model".to_string(),
            api_key: None,
        };
        let request = CtfAgentRequest {
            prompt: "追質問".to_string(),
            context: CtfAgentContext::default(),
            history,
            expected_base_url: Some(creds.base_url.clone()),
        };

        let result = ask_ctf_agent(&client, &creds, &request, 5_000, 8_000)
            .await
            .unwrap();
        server.await.unwrap();

        assert_eq!(result.model, "local-fallback-model");
        assert_eq!(result.summary, "配列コンテンツの解析結果");
        assert_eq!(result.next_steps, vec!["次の手順"]);
    }

    #[tokio::test]
    async fn ask_ctf_agent_rejects_empty_choices_and_empty_content() {
        for response_json in [
            serde_json::json!({ "model": "mock", "choices": [] }).to_string(),
            serde_json::json!({
                "model": "mock",
                "choices": [{ "message": { "role": "assistant", "content": "   " } }]
            })
            .to_string(),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let body = response_json.clone();

            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0u8; 8192];
                let _ = socket.read(&mut buffer).await.unwrap();
                let http_response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                socket.write_all(http_response.as_bytes()).await.unwrap();
            });

            let client = Client::new();
            let creds = RuntimeAgentCredentials {
                base_url: format!("http://{}/v1", addr),
                model: "mock".to_string(),
                api_key: None,
            };
            let request = CtfAgentRequest {
                prompt: "テスト".to_string(),
                context: CtfAgentContext::default(),
                history: vec![],
                expected_base_url: None,
            };

            let err = ask_ctf_agent(&client, &creds, &request, 5_000, 8_000)
                .await
                .unwrap_err()
                .to_string();
            server.await.unwrap();
            assert!(err.contains("空の応答"));
        }
    }

    #[tokio::test]
    async fn ask_ctf_agent_rejects_oversized_response_by_content_length_and_streaming() {
        // 1. Oversized Content-Length header
        {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0u8; 8192];
                let _ = socket.read(&mut buffer).await.unwrap();
                let http_response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    MAX_RESPONSE_BODY_BYTES + 1024
                );
                let _ = socket.write_all(http_response.as_bytes()).await;
            });

            let client = Client::new();
            let creds = RuntimeAgentCredentials {
                base_url: format!("http://{}/v1", addr),
                model: "mock".to_string(),
                api_key: None,
            };
            let request = CtfAgentRequest {
                prompt: "テスト".to_string(),
                context: CtfAgentContext::default(),
                history: vec![],
                expected_base_url: None,
            };

            let err = ask_ctf_agent(&client, &creds, &request, 5_000, 8_000)
                .await
                .unwrap_err()
                .to_string();
            server.await.unwrap();
            assert!(err.contains("レスポンスサイズが上限"));
        }

        // 2. Oversized streaming response without Content-Length
        {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0u8; 8192];
                let _ = socket.read(&mut buffer).await.unwrap();
                let header = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n";
                let _ = socket.write_all(header.as_bytes()).await;
                let chunk = vec![b'a'; 64 * 1024];
                for _ in 0..((MAX_RESPONSE_BODY_BYTES / chunk.len()) + 2) {
                    if socket.write_all(&chunk).await.is_err() {
                        break;
                    }
                }
            });

            let client = Client::new();
            let creds = RuntimeAgentCredentials {
                base_url: format!("http://{}/v1", addr),
                model: "mock".to_string(),
                api_key: None,
            };
            let request = CtfAgentRequest {
                prompt: "テスト".to_string(),
                context: CtfAgentContext::default(),
                history: vec![],
                expected_base_url: None,
            };

            let err = ask_ctf_agent(&client, &creds, &request, 5_000, 8_000)
                .await
                .unwrap_err()
                .to_string();
            let _ = server.await;
            assert!(err.contains("レスポンスサイズが上限"));
        }
    }

    #[tokio::test]
    async fn ask_ctf_agent_does_not_follow_redirects() {
        let target_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_addr = target_listener.local_addr().unwrap();
        let target_hit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let target_hit_clone = std::sync::Arc::clone(&target_hit);

        let target_server = tokio::spawn(async move {
            if let Ok(Ok((mut socket, _))) =
                tokio::time::timeout(Duration::from_millis(300), target_listener.accept()).await
            {
                target_hit_clone.store(true, std::sync::atomic::Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
            }
        });

        let redirect_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let redirect_addr = redirect_listener.local_addr().unwrap();
        let redirect_server = tokio::spawn(async move {
            let (mut socket, _) = redirect_listener.accept().await.unwrap();
            let mut buffer = vec![0u8; 8192];
            let _ = socket.read(&mut buffer).await.unwrap();
            let http_response = format!(
                "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{}/v1/chat/completions\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                target_addr
            );
            socket.write_all(http_response.as_bytes()).await.unwrap();
        });

        let client = build_agent_http_client().unwrap();
        let creds = RuntimeAgentCredentials {
            base_url: format!("http://{}/v1", redirect_addr),
            model: "mock".to_string(),
            api_key: Some("sk-secret-redirect-test-1234".to_string()),
        };
        let request = CtfAgentRequest {
            prompt: "秘密の相談".to_string(),
            context: CtfAgentContext::default(),
            history: vec![],
            expected_base_url: None,
        };

        let err = ask_ctf_agent(&client, &creds, &request, 5_000, 8_000)
            .await
            .unwrap_err()
            .to_string();
        redirect_server.await.unwrap();
        target_server.await.unwrap();

        assert!(err.contains("リダイレクト"));
        assert!(!target_hit.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn ask_ctf_agent_parses_utf8_bom_prefixed_json_response_and_reply() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0u8; 8192];
            let _ = socket.read(&mut buffer).await.unwrap();

            let inner_reply = format!(
                "\u{feff}{}",
                serde_json::json!({
                    "summary": "BOM付き応答の解析に成功",
                    "next_steps": ["手順1"]
                })
            );
            let response_json = format!(
                "\u{feff}{}",
                serde_json::json!({
                    "model": "bom-model",
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": inner_reply
                        }
                    }]
                })
            );
            let http_response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_json.len(),
                response_json
            );
            socket.write_all(http_response.as_bytes()).await.unwrap();
        });

        let client = build_agent_http_client().unwrap();
        let creds = RuntimeAgentCredentials {
            base_url: format!("http://{}/v1", addr),
            model: "bom-model".to_string(),
            api_key: None,
        };
        let request = CtfAgentRequest {
            prompt: "BOMテスト".to_string(),
            context: CtfAgentContext::default(),
            history: vec![],
            expected_base_url: Some(creds.base_url.clone()),
        };

        let result = ask_ctf_agent(&client, &creds, &request, 5_000, 8_000)
            .await
            .unwrap();
        server.await.unwrap();

        assert_eq!(result.model, "bom-model");
        assert_eq!(result.summary, "BOM付き応答の解析に成功");
        assert_eq!(result.next_steps, vec!["手順1"]);
    }

    #[tokio::test]
    async fn ask_ctf_agent_rejects_mismatched_expected_base_url_before_sending() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_hit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server_hit_clone = std::sync::Arc::clone(&server_hit);

        let server = tokio::spawn(async move {
            if let Ok(Ok((mut socket, _))) =
                tokio::time::timeout(Duration::from_millis(250), listener.accept()).await
            {
                server_hit_clone.store(true, std::sync::atomic::Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
            }
        });

        let client = build_agent_http_client().unwrap();
        let cases = [
            // Different host (e.g. localhost vs remote)
            (
                format!("http://{}/v1", addr),
                "https://api.openai.com/v1".to_string(),
            ),
            // Different path
            (
                format!("http://{}/v2", addr),
                format!("http://{}/v1", addr),
            ),
            // Different query parameter
            (
                format!("http://{}/v1?tenant=b", addr),
                format!("http://{}/v1?tenant=a", addr),
            ),
        ];

        for (actual_url, expected_url) in cases {
            let creds = RuntimeAgentCredentials {
                base_url: actual_url,
                model: "mock-model".to_string(),
                api_key: None,
            };
            let request = CtfAgentRequest {
                prompt: "秘密の相談".to_string(),
                context: CtfAgentContext::default(),
                history: vec![],
                expected_base_url: Some(expected_url),
            };

            let err = ask_ctf_agent(&client, &creds, &request, 5_000, 8_000)
                .await
                .unwrap_err()
                .to_string();
            assert!(err.contains(ENDPOINT_MISMATCH_ERROR_CODE));
        }

        server.await.unwrap();
        assert!(!server_hit.load(std::sync::atomic::Ordering::SeqCst));
    }
}
