use crate::storage::{
  now_ms, normalize_uuid, AccountKey, ExternalAgentKind, ExternalAgentRecord, McpServerConfig,
  McpToolMode,
};
use url::Url;
use uuid::Uuid;

use serde_json::Value;
#[cfg(desktop)]
use std::io::{Read, Write};
#[cfg(desktop)]
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tauri::Emitter;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ResolvedMemberTransport {
  WebView { key: AccountKey },
  OpenAiApi { agent: ExternalAgentRecord },
  LocalCli { agent: ExternalAgentRecord },
}

#[allow(clippy::too_many_arguments)]
pub fn normalize_external_agent_input(
  id: Option<&str>,
  kind: ExternalAgentKind,
  name: &str,
  base_url: &str,
  api_key: &str,
  model: &str,
  command: &str,
  args: Vec<String>,
  workdir: Option<&str>,
  created_at_ms: Option<u64>,
) -> Result<ExternalAgentRecord, String> {
  let clean_id = match id.map(str::trim).filter(|s| !s.is_empty()) {
    Some(raw) => normalize_uuid(raw).ok_or_else(|| "外部成员 ID 格式非法".to_string())?,
    None => Uuid::new_v4().hyphenated().to_string(),
  };
  let clean_name: String = name.trim().chars().take(40).collect();
  if clean_name.is_empty() {
    return Err("成员名称不能为空".to_string());
  }

  match kind {
    ExternalAgentKind::OpenaiApi => {
      let raw_url = base_url.trim();
      if raw_url.is_empty() {
        return Err("API Base URL 不能为空".to_string());
      }
      let candidate = if raw_url.contains("://") {
        raw_url.to_string()
      } else {
        format!("https://{raw_url}")
      };
      let parsed = Url::parse(&candidate).map_err(|_| "API Base URL 格式无效".to_string())?;
      let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
      let is_local_http = parsed.scheme() == "http"
        && matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]" | "::1");
      if parsed.scheme() != "https" && !is_local_http {
        return Err("API Base URL 仅支持 https:// 或本机 http://localhost".to_string());
      }
      if host.is_empty() {
        return Err("API Base URL 缺少有效主机名".to_string());
      }
      let clean_model: String = model.trim().chars().take(120).collect();
      if clean_model.is_empty() {
        return Err("请填写模型名称（Model）".to_string());
      }
      Ok(ExternalAgentRecord {
        id: clean_id,
        kind,
        name: clean_name,
        base_url: parsed.to_string().trim_end_matches('/').to_string(),
        api_key: api_key.trim().chars().take(512).collect(),
        model: clean_model,
        command: String::new(),
        args: Vec::new(),
        workdir: None,
        created_at_ms: created_at_ms.unwrap_or_else(now_ms),
      })
    }
    ExternalAgentKind::LocalCli => {
      let clean_cmd = command.trim();
      if clean_cmd.is_empty() {
        return Err("CLI 命令不能为空（例如 claude 或 codex）".to_string());
      }
      if clean_cmd.contains('\n') || clean_cmd.contains('\r') || clean_cmd.contains('\0') {
        return Err("CLI 命令包含非法控制字符".to_string());
      }
      if clean_cmd.chars().count() > 260 {
        return Err("CLI 命令长度不能超过 260 个字符".to_string());
      }
      let clean_args: Vec<String> = args
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(24)
        .collect();
      let clean_workdir = workdir
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(260).collect());
      Ok(ExternalAgentRecord {
        id: clean_id,
        kind,
        name: clean_name,
        base_url: String::new(),
        api_key: String::new(),
        model: String::new(),
        command: clean_cmd.to_string(),
        args: clean_args,
        workdir: clean_workdir,
        created_at_ms: created_at_ms.unwrap_or_else(now_ms),
      })
    }
  }
}

#[cfg_attr(not(desktop), allow(dead_code))]
pub fn build_openai_endpoint(base_url: &str) -> String {
  let clean = base_url.trim().trim_end_matches('/');
  if clean.ends_with("/chat/completions") {
    clean.to_string()
  } else {
    format!("{clean}/chat/completions")
  }
}

pub fn extract_openai_sse_delta(line: &str) -> Option<String> {
  let trimmed = line.trim();
  let payload = trimmed.strip_prefix("data:")?.trim();
  if payload.is_empty() || payload == "[DONE]" {
    return None;
  }
  let parsed: Value = serde_json::from_str(payload).ok()?;
  let choice = parsed.get("choices")?.get(0)?;
  if let Some(text) = choice
    .get("delta")
    .and_then(|d| d.get("content"))
    .and_then(|v| v.as_str())
  {
    if !text.is_empty() {
      return Some(text.to_string());
    }
  }
  if let Some(text) = choice
    .get("message")
    .and_then(|m| m.get("content"))
    .and_then(|v| v.as_str())
  {
    if !text.is_empty() {
      return Some(text.to_string());
    }
  }
  if let Some(text) = choice.get("text").and_then(|v| v.as_str()) {
    if !text.is_empty() {
      return Some(text.to_string());
    }
  }
  None
}

#[cfg_attr(not(desktop), allow(dead_code))]
pub fn build_cli_args_and_stdin(args: &[String], prompt: &str) -> (Vec<String>, Option<String>) {
  let uses_placeholder = args.iter().any(|a| a.contains("{prompt}"));
  if uses_placeholder {
    let resolved = args
      .iter()
      .map(|a| a.replace("{prompt}", prompt))
      .collect::<Vec<_>>();
    (resolved, None)
  } else {
    (args.to_vec(), Some(prompt.to_string()))
  }
}

// ---- Pemetaan error provider (v0.7.9) ----
// Regresi live 2026-12-15: HTTP 429 kuota Gemini tampil mentah bahasa
// Inggris di tengah loop tool MCP. Error kuota/rate-limit dipetakan ke
// pesan Indonesia yang jelas; rate-limit sesaat dicoba ulang sekali.
fn is_quota_error(status: u16, msg: &str) -> bool {
  if status == 429 { return true; }
  let m = msg.to_ascii_lowercase();
  m.contains("quota") || m.contains("rate limit") || m.contains("rate-limit")
    || m.contains("resource_exhausted") || m.contains("resource exhausted")
    || m.contains("too many requests")
}

fn provider_error_message_id(status: u16, msg: &str) -> String {
  if is_quota_error(status, msg) {
    "Kuota API habis/terbatas (HTTP 429). Tunggu beberapa saat lalu coba lagi,      atau ganti model/key API yang kuotanya masih tersedia."
      .to_string()
  } else {
    format!("HTTP {}: {}", status, msg.trim())
  }
}

// Detik tunggu sebelum retry sekali; None = jangan retry (kuota harian/
// paket habis, retry hanya membakar waktu). retryDelay Gemini (mis. "37s")
// dihormati bila <= 30 detik; tanpa petunjuk, tunggu 5 detik.
fn quota_retry_delay_secs(raw: &str, msg: &str) -> Option<u64> {
  let m = msg.to_ascii_lowercase();
  if m.contains("per day") || m.contains("daily") || m.contains("billing") {
    return None;
  }
  if let Some(pos) = raw.find("retryDelay") {
    let tail = &raw[pos..];
    let digits: String = tail.chars().skip_while(|c| !c.is_ascii_digit())
      .take_while(|c| c.is_ascii_digit()).collect();
    if let Ok(secs) = digits.parse::<u64>() {
      return if secs <= 30 { Some(secs.max(1)) } else { None };
    }
  }
  Some(5)
}

fn extract_provider_error_msg(raw: &str) -> String {
  serde_json::from_str::<Value>(raw).ok()
    .and_then(|v| v.get("error").and_then(|e| e.get("message"))
      .and_then(|m| m.as_str()).map(|s| s.to_string()))
    .unwrap_or_else(|| raw.chars().take(240).collect())
}

// Ringkas hasil tool lama agar riwayat loop tidak membengkak dan membakar
// kuota token tiap putaran: hanya hasil tool terakhir yang utuh (<=8000
// char), yang lebih lama dipangkas ke 1200 char.
const MCP_OLD_TOOL_RESULT_MAX_CHARS: usize = 1_200;
fn compact_old_tool_messages(messages: &mut [Value], keep_last: usize) {
  let tool_idx: Vec<usize> = messages.iter().enumerate()
    .filter(|(_, m)| m.get("role").and_then(|v| v.as_str()) == Some("tool"))
    .map(|(i, _)| i).collect();
  if tool_idx.len() <= keep_last { return; }
  for &i in &tool_idx[..tool_idx.len() - keep_last] {
    if let Some(content) = messages[i].get("content").and_then(|v| v.as_str()) {
      if content.chars().count() > MCP_OLD_TOOL_RESULT_MAX_CHARS {
        let cut: String = content.chars().take(MCP_OLD_TOOL_RESULT_MAX_CHARS).collect();
        messages[i]["content"] = Value::String(format!(
          "{cut}\n[hasil tool lama diringkas untuk menghemat kuota]"));
      }
    }
  }
}

async fn execute_openai_api_turn_plain<F>(
  agent: &ExternalAgentRecord,
  system_prompt: &str,
  user_prompt: &str,
  mut on_progress: F,
) -> Result<String, String>
where
  F: FnMut(String),
{
  let endpoint = build_openai_endpoint(&agent.base_url);
  let client = crate::platform::new_reqwest_client_builder()
    .connect_timeout(Duration::from_secs(15))
    .timeout(Duration::from_secs(120))
    .build()
    .map_err(|e| format!("初始化 API HTTP 客户端失败: {e}"))?;

  let mut messages = Vec::new();
  if !system_prompt.trim().is_empty() {
    messages.push(serde_json::json!({
      "role": "system",
      "content": system_prompt.trim()
    }));
  }
  messages.push(serde_json::json!({
    "role": "user",
    "content": user_prompt
  }));

  let body = serde_json::json!({
    "model": agent.model,
    "stream": true,
    "messages": messages,
  });

  let body_bytes = serde_json::to_vec(&body).map_err(|e| format!("序列化 API 请求失败: {e}"))?;
  let mut resp;
  let mut attempt = 0u8;
  loop {
    let mut req = client
      .post(&endpoint)
      .header(reqwest::header::CONTENT_TYPE, "application/json")
      .body(body_bytes.clone());
    if !agent.api_key.trim().is_empty() {
      req = req.bearer_auth(agent.api_key.trim());
    }
    resp = req.send().await.map_err(|e| format!("请求模型 API 失败: {e}"))?;
    let status = resp.status();
    if status.is_success() { break; }
    let raw_err = resp.text().await.unwrap_or_default();
    let msg = extract_provider_error_msg(&raw_err);
    if attempt == 0 && is_quota_error(status.as_u16(), &msg) {
      if let Some(secs) = quota_retry_delay_secs(&raw_err, &msg) {
        attempt += 1;
        on_progress(format!(
          "Kuota/rate-limit API tercapai, mencoba lagi dalam {secs} detik…"));
        tokio::time::sleep(Duration::from_secs(secs)).await;
        continue;
      }
    }
    return Err(provider_error_message_id(status.as_u16(), &msg));
  }

  let content_type = resp
    .headers()
    .get(reqwest::header::CONTENT_TYPE)
    .and_then(|v| v.to_str().ok())
    .unwrap_or("")
    .to_ascii_lowercase();

  if !content_type.contains("text/event-stream") && content_type.contains("json") {
    let raw_json = resp
      .text()
      .await
      .map_err(|e| format!("读取模型响应失败: {e}"))?;
    let parsed: Value =
      serde_json::from_str(&raw_json).map_err(|e| format!("解析模型 JSON 失败: {e}"))?;
    let reply = parsed
      .get("choices")
      .and_then(|c| c.get(0))
      .and_then(|c0| c0.get("message"))
      .and_then(|m| m.get("content"))
      .and_then(|v| v.as_str())
      .map(|s| s.trim().to_string())
      .filter(|s| !s.is_empty())
      .ok_or_else(|| "API 返回的 JSON 中缺少回复内容".to_string())?;
    return Ok(reply);
  }

  let mut accumulated = String::new();
  let mut line_buf: Vec<u8> = Vec::new();
  let mut raw_fallback: Vec<u8> = Vec::new();
  let mut last_emit = Instant::now() - Duration::from_secs(1);

  while let Some(chunk) = resp
    .chunk()
    .await
    .map_err(|e| format!("流式读取 API 响应中断: {e}"))?
  {
    if raw_fallback.len() < 16384 {
      let take = (16384 - raw_fallback.len()).min(chunk.len());
      raw_fallback.extend_from_slice(&chunk[..take]);
    }
    line_buf.extend_from_slice(&chunk);
    while let Some(pos) = line_buf.iter().position(|&b| b == b'\n') {
      let line_bytes: Vec<u8> = line_buf.drain(..=pos).collect();
      let line = String::from_utf8_lossy(&line_bytes);
      if let Some(delta) = extract_openai_sse_delta(&line) {
        accumulated.push_str(&delta);
      }
    }
    if !accumulated.is_empty() && last_emit.elapsed() >= Duration::from_millis(180) {
      last_emit = Instant::now();
      on_progress(accumulated.trim().to_string());
    }
  }

  if !line_buf.is_empty() {
    let line = String::from_utf8_lossy(&line_buf);
    if let Some(delta) = extract_openai_sse_delta(&line) {
      accumulated.push_str(&delta);
    }
  }

  if accumulated.trim().is_empty() && !raw_fallback.is_empty() {
    let text_fallback = String::from_utf8_lossy(&raw_fallback);
    if let Ok(parsed) = serde_json::from_str::<Value>(text_fallback.trim()) {
      if let Some(content) = parsed
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c0| c0.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())
      {
        accumulated = content.to_string();
      }
    }
  }

  let final_text = accumulated.trim().to_string();
  if final_text.is_empty() {
    return Err("模型 API 未返回有效回复文本".to_string());
  }
  Ok(final_text)
}

// ---- MCP tool-calling untuk chat API OpenAI-compatible (v0.7.3) ----
// Batasan jujur: maks 64 tool diekspos ke model (server seperti REA punya
// 274 tool; sisanya tidak dikirim agar request tidak meledak), maks 5 putaran
// tool per pesan, hasil tool dipotong 8.000 karakter (v0.7.9; hasil lama diringkas 1.200). Model harus mendukung
// tool calling; bila provider menolak parameter tools, jatuh ke chat biasa.
// Seleksi 64 tool (v0.7.8): kuota adil per server aktif (64 dibagi rata,
// sisa slot server kecil dibagikan ulang) + skor relevansi kata kunci pesan
// pengguna terhadap nama/deskripsi tool, agar server pertama (REA 274 tool)
// tidak memonopoli cap dan tool server lain (MT Manager 89 tool) tetap
// sampai ke model.
const MCP_MAX_TOOLS: usize = 64;
const MCP_MAX_ROUNDS: usize = 5;
const MCP_TOOL_RESULT_MAX_CHARS: usize = 8_000;

type McpToolCache = std::sync::Mutex<
  std::collections::HashMap<String, (Instant, Vec<Value>)>,
>;

fn mcp_tool_cache() -> &'static McpToolCache {
  static CACHE: std::sync::OnceLock<McpToolCache> = std::sync::OnceLock::new();
  CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn sanitize_tool_name(raw: &str) -> String {
  let cleaned: String = raw
    .chars()
    .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
    .collect();
  let trimmed = cleaned.trim_matches('_');
  if trimmed.is_empty() { "tool".to_string() } else { trimmed.to_string() }
}

fn clean_tool_schema(schema: &Value) -> Value {
  match schema {
    Value::Object(map) => {
      let mut out = serde_json::Map::new();
      for (k, v) in map {
        if k == "$schema" || k == "$id" {
          continue;
        }
        out.insert(k.clone(), clean_tool_schema(v));
      }
      Value::Object(out)
    }
    Value::Array(items) => Value::Array(items.iter().map(clean_tool_schema).collect()),
    other => other.clone(),
  }
}

fn normalize_tool_parameters(schema: Option<&Value>) -> Value {
  let cleaned = schema.map(clean_tool_schema).unwrap_or(Value::Null);
  if let Value::Object(mut map) = cleaned {
    map.entry("type".to_string())
      .or_insert_with(|| Value::String("object".to_string()));
    map.entry("properties".to_string())
      .or_insert_with(|| Value::Object(serde_json::Map::new()));
    Value::Object(map)
  } else {
    serde_json::json!({"type": "object", "properties": {}})
  }
}

fn tool_read_only(tool: &Value) -> bool {
  // Anotasi MCP readOnlyHint; tanpa anotasi anggap non-read-only.
  tool
    .get("annotations")
    .and_then(|a| a.get("readOnlyHint"))
    .and_then(|v| v.as_bool())
    .unwrap_or(false)
}

struct ExposedMcpTool {
  cfg: McpServerConfig,
  original_name: String,
  read_only: bool,
}

// Registry persetujuan tool MCP: frontend menjawab event
// "mcp-tool-approval-request" lewat command resolve_mcp_tool_approval.
type McpApprovalRegistry =
  std::sync::Mutex<std::collections::HashMap<String, tokio::sync::oneshot::Sender<bool>>>;

fn mcp_approval_registry() -> &'static McpApprovalRegistry {
  static REG: std::sync::OnceLock<McpApprovalRegistry> = std::sync::OnceLock::new();
  REG.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

pub fn resolve_mcp_tool_approval(request_id: &str, approved: bool) -> bool {
  let sender = mcp_approval_registry()
    .lock()
    .unwrap_or_else(|e| e.into_inner())
    .remove(request_id);
  match sender {
    Some(tx) => tx.send(approved).is_ok(),
    None => false,
  }
}

async fn request_mcp_tool_approval(
  app: &tauri::AppHandle,
  server_name: &str,
  tool_name: &str,
  arguments: &Value,
) -> bool {
  let request_id = Uuid::new_v4().to_string();
  let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
  mcp_approval_registry()
    .lock()
    .unwrap_or_else(|e| e.into_inner())
    .insert(request_id.clone(), tx);
  let args_preview: String = arguments.to_string().chars().take(600).collect();
  let emitted = app.emit(
    "mcp-tool-approval-request",
    serde_json::json!({
      "requestId": request_id,
      "serverName": server_name,
      "toolName": tool_name,
      "argumentsPreview": args_preview,
    }),
  );
  if emitted.is_err() {
    resolve_mcp_tool_approval(&request_id, false);
    return false;
  }
  // Default tolak bila timeout 120 detik / channel putus.
  match tokio::time::timeout(Duration::from_secs(120), rx).await {
    Ok(Ok(approved)) => approved,
    _ => {
      resolve_mcp_tool_approval(&request_id, false);
      false
    }
  }
}

// Kata henti Indonesia/Inggris yang tidak membedakan tool.
const MCP_STOPWORDS: &[&str] = &[
  "yang", "dan", "untuk", "dengan", "pakai", "gunakan", "menggunakan",
  "tool", "tools", "saya", "anda", "tolong", "dari", "pada", "adalah",
  "bisa", "tidak", "dalam", "atau", "ini", "itu", "ada", "mau", "ingin",
  "the", "and", "for", "with", "use", "using", "please", "this", "that",
  "from", "your", "you", "are", "can", "all", "any",
];

// Sinonim Indonesia -> istilah Inggris yang lazim di nama/deskripsi tool,
// agar "info perangkat" cocok dengan mt_device_get_info.
fn mcp_synonyms(token: &str) -> &'static [&'static str] {
  match token {
    "perangkat" | "ponsel" | "hp" | "telepon" => &["device", "phone"],
    "aplikasi" => &["app", "application", "package"],
    "berkas" => &["file"],
    "daftar" | "tampilkan" => &["list", "show", "get"],
    "cari" | "temukan" => &["search", "find"],
    "buka" => &["open"],
    "hapus" => &["delete", "remove"],
    "ubah" | "edit" => &["edit", "modify", "update"],
    "buat" => &["create", "make"],
    "analisis" | "analisa" => &["analyze", "analysis", "inspect"],
    "biner" => &["binary"],
    "versi" => &["version"],
    "info" | "informasi" => &["info", "information"],
    "jaringan" => &["network"],
    "unduh" => &["download"],
    "pasang" | "instal" => &["install"],
    "layar" => &["screen", "display"],
    "gambar" => &["image", "picture"],
    "teks" => &["text"],
    "memori" => &["memory"],
    "proses" => &["process"],
    "sistem" => &["system"],
    "folder" | "direktori" => &["directory", "folder"],
    "salin" => &["copy"],
    "pindah" => &["move"],
    "baca" => &["read"],
    "tulis" => &["write"],
    "jalankan" => &["run", "execute"],
    "cek" | "periksa" => &["check", "get", "inspect"],
    "ambil" => &["get", "fetch"],
    "simpan" => &["save", "store"],
    "model" => &["model"],
    _ => &[],
  }
}

fn mcp_tokens(text: &str) -> Vec<String> {
  text
    .to_ascii_lowercase()
    .split(|c: char| !c.is_ascii_alphanumeric())
    .filter(|t| t.len() >= 2 && !MCP_STOPWORDS.contains(t))
    .map(|t| t.to_string())
    .collect()
}

// Token kueri pesan pengguna, diperluas sinonim, tanpa duplikat.
fn mcp_query_tokens(user_prompt: &str) -> Vec<String> {
  let mut out: Vec<String> = Vec::new();
  for token in mcp_tokens(user_prompt) {
    if !out.contains(&token) {
      out.push(token.clone());
    }
    for syn in mcp_synonyms(&token) {
      let syn = syn.to_string();
      if !out.contains(&syn) {
        out.push(syn);
      }
    }
  }
  out
}

// Skor relevansi satu tool terhadap kueri: kecocokan nama tool berbobot
// paling besar, lalu nama server (pengguna menyebut "MT Manager"), lalu
// deskripsi.
fn mcp_tool_score(query: &[String], server_name: &str, tool: &Value) -> i64 {
  if query.is_empty() {
    return 0;
  }
  let name = tool.get("name").and_then(|v| v.as_str()).unwrap_or("");
  let name_tokens = mcp_tokens(name);
  let name_lower = name.to_ascii_lowercase();
  let server_tokens = mcp_tokens(server_name);
  let desc_tokens = mcp_tokens(
    tool.get("description").and_then(|v| v.as_str()).unwrap_or(""),
  );
  let mut score: i64 = 0;
  for q in query {
    if name_tokens.iter().any(|t| t == q) {
      score += 4;
    } else if q.len() >= 3 && name_lower.contains(q.as_str()) {
      score += 2;
    }
    if server_tokens.iter().any(|t| t == q) {
      score += 2;
    }
    if desc_tokens.iter().any(|t| t == q) {
      score += 1;
    }
  }
  score
}

// Pilih maks `max` tool dari semua server: kuota dasar adil per server
// (max dibagi rata; sisa pembagian ke server dengan tool teratas paling
// relevan), tiap server menyumbang tool paling relevannya dulu, lalu slot
// yang tidak terpakai (server kecil) diisi tool tersisa paling relevan
// lintas server. Hasil terurut relevansi menurun. Mengembalikan pasangan
// (posisi server, posisi tool) ke daftar masukan.
fn select_mcp_tool_indices(
  server_names: &[String],
  per_server_tools: &[Vec<Value>],
  user_prompt: &str,
  max: usize,
) -> Vec<(usize, usize)> {
  let query = mcp_query_tokens(user_prompt);
  // (skor, posisi tool) per server, terurut skor menurun lalu urutan asli.
  let ranked: Vec<Vec<(i64, usize)>> = per_server_tools
    .iter()
    .enumerate()
    .map(|(s, tools)| {
      let mut scored: Vec<(i64, usize)> = tools
        .iter()
        .enumerate()
        .filter(|(_, t)| t.get("name").and_then(|v| v.as_str()).is_some())
        .map(|(i, t)| {
          (
            mcp_tool_score(&query, server_names.get(s).map(|n| n.as_str()).unwrap_or(""), t),
            i,
          )
        })
        .collect();
      scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
      scored
    })
    .collect();
  let active: Vec<usize> = ranked
    .iter()
    .enumerate()
    .filter(|(_, r)| !r.is_empty())
    .map(|(s, _)| s)
    .collect();
  if active.is_empty() || max == 0 {
    return Vec::new();
  }
  let base = max / active.len();
  let remainder = max % active.len();
  // Sisa slot pembagian rata ke server dengan tool teratas paling relevan.
  let mut by_top: Vec<usize> = active.clone();
  by_top.sort_by(|&a, &b| {
    ranked[b][0]
      .0
      .cmp(&ranked[a][0].0)
      .then(a.cmp(&b))
  });
  let bonus: std::collections::HashSet<usize> =
    by_top.into_iter().take(remainder).collect();

  let mut selected: Vec<(i64, usize, usize)> = Vec::new(); // (skor, server, tool)
  let mut taken: Vec<usize> = vec![0; ranked.len()];
  for &s in &active {
    let quota = base + usize::from(bonus.contains(&s));
    for &(score, tool_idx) in ranked[s].iter().take(quota) {
      selected.push((score, s, tool_idx));
      taken[s] += 1;
    }
  }
  // Isi slot sisa dari tool belum terpilih paling relevan lintas server.
  if selected.len() < max {
    let mut rest: Vec<(i64, usize, usize)> = Vec::new();
    for &s in &active {
      for &(score, tool_idx) in ranked[s].iter().skip(taken[s]) {
        rest.push((score, s, tool_idx));
      }
    }
    rest.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for item in rest.into_iter().take(max - selected.len()) {
      selected.push(item);
    }
  }
  selected.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
  selected.into_iter().map(|(_, s, t)| (s, t)).collect()
}

async fn discover_mcp_tools(
  servers: &[McpServerConfig],
  user_prompt: &str,
) -> (Vec<Value>, std::collections::HashMap<String, ExposedMcpTool>) {
  // Ambil daftar tool SEMUA server aktif dulu (tanpa berhenti di cap),
  // baru seleksi adil+relevan; server yang gagal discovery dilewati.
  let mut fetched: Vec<(usize, McpServerConfig, Vec<Value>)> = Vec::new();
  for (idx, cfg) in servers.iter().filter(|c| c.enabled).enumerate() {
    let cache_key = format!("{}|{}|{}|{}", cfg.id, cfg.url, cfg.command, cfg.args.join(" "));
    let cached = {
      let guard = mcp_tool_cache().lock().unwrap_or_else(|e| e.into_inner());
      guard.get(&cache_key).and_then(|(at, tools)| {
        if at.elapsed() < Duration::from_secs(300) {
          Some(tools.clone())
        } else {
          None
        }
      })
    };
    let raw_tools = match cached {
      Some(t) => t,
      None => match crate::mcp_bridge::list_server_tools_raw(cfg).await {
        Ok(t) => {
          let mut guard = mcp_tool_cache().lock().unwrap_or_else(|e| e.into_inner());
          guard.insert(cache_key, (Instant::now(), t.clone()));
          t
        }
        Err(_) => continue,
      },
    };
    fetched.push((idx, cfg.clone(), raw_tools));
  }

  let server_names: Vec<String> = fetched.iter().map(|(_, cfg, _)| cfg.name.clone()).collect();
  let per_server_tools: Vec<Vec<Value>> =
    fetched.iter().map(|(_, _, tools)| tools.clone()).collect();
  let chosen = select_mcp_tool_indices(&server_names, &per_server_tools, user_prompt, MCP_MAX_TOOLS);

  let mut openai_tools: Vec<Value> = Vec::new();
  let mut exposed: std::collections::HashMap<String, ExposedMcpTool> =
    std::collections::HashMap::new();
  for (server_pos, tool_pos) in chosen {
    let (idx, cfg, raw_tools) = &fetched[server_pos];
    let tool = &raw_tools[tool_pos];
    let Some(original_name) = tool.get("name").and_then(|v| v.as_str()) else {
      continue;
    };
    let base = sanitize_tool_name(original_name);
    let mut exposed_name = format!("mcp{idx}_{base}");
    exposed_name.truncate(64);
    let mut suffix = 2;
    while exposed.contains_key(&exposed_name) {
      let tail = format!("_{suffix}");
      let keep = 64usize.saturating_sub(tail.len());
      exposed_name = format!("{}{}", &format!("mcp{idx}_{base}")[..keep.min(format!("mcp{idx}_{base}").len())], tail);
      suffix += 1;
    }
    // Nama server di deskripsi agar model tahu tool ini milik server mana
    // (mis. pengguna menyebut "MT Manager").
    let description: String = format!(
      "[Server MCP: {}] {}",
      cfg.name,
      tool.get("description").and_then(|v| v.as_str()).unwrap_or("")
    )
    .chars()
    .take(1024)
    .collect();
    openai_tools.push(serde_json::json!({
      "type": "function",
      "function": {
        "name": exposed_name,
        "description": description,
        "parameters": normalize_tool_parameters(tool.get("inputSchema")),
      }
    }));
    let read_only = tool_read_only(tool);
    exposed.insert(
      exposed_name,
      ExposedMcpTool {
        cfg: cfg.clone(),
        original_name: original_name.to_string(),
        read_only,
      },
    );
  }
  (openai_tools, exposed)
}

pub async fn execute_openai_api_turn<F>(
  agent: &ExternalAgentRecord,
  system_prompt: &str,
  user_prompt: &str,
  mcp_servers: &[McpServerConfig],
  mcp_tool_mode: McpToolMode,
  app: Option<&tauri::AppHandle>,
  mut on_progress: F,
) -> Result<String, String>
where
  F: FnMut(String),
{
  if mcp_tool_mode == McpToolMode::Off || !mcp_servers.iter().any(|c| c.enabled) {
    return execute_openai_api_turn_plain(agent, system_prompt, user_prompt, on_progress).await;
  }
  let (openai_tools, exposed) = discover_mcp_tools(mcp_servers, user_prompt).await;
  if openai_tools.is_empty() {
    return execute_openai_api_turn_plain(agent, system_prompt, user_prompt, on_progress).await;
  }

  let endpoint = build_openai_endpoint(&agent.base_url);
  let client = crate::platform::new_reqwest_client_builder()
    .connect_timeout(Duration::from_secs(15))
    .timeout(Duration::from_secs(180))
    .build()
    .map_err(|e| format!("Gagal inisialisasi klien API: {e}"))?;

  // Tegaskan tool MCP benar-benar terhubung dan dijalankan aplikasi:
  // model (Gemini) pernah menolak memakai MT Manager dengan alasan tidak
  // punya akses perangkat, padahal tool-nya tersedia untuk dipanggil.
  let mcp_instruction = "Tool MCP yang tersedia di percakapan ini benar-benar terhubung dan \
    dapat Anda jalankan lewat function calling; aplikasi yang mengeksekusinya untuk Anda, \
    termasuk tool yang mengakses perangkat pengguna (mis. MT Manager) atau server eksternal \
    (mis. REA). Bila permintaan pengguna dapat dikerjakan dengan tool yang tersedia, PANGGIL \
    tool tersebut; jangan menolak dengan alasan tidak punya akses langsung ke perangkat, \
    aplikasi, atau sistem pengguna, dan jangan hanya menjelaskan cara manualnya. Nama server \
    asal tool tercantum di awal deskripsi tool. Bila panggilan tool gagal, laporkan error-nya \
    apa adanya.";
  let system_content = if system_prompt.trim().is_empty() {
    mcp_instruction.to_string()
  } else {
    format!("{}\n\n{}", system_prompt.trim(), mcp_instruction)
  };
  let mut messages: Vec<Value> = Vec::new();
  messages.push(serde_json::json!({"role": "system", "content": system_content}));
  messages.push(serde_json::json!({"role": "user", "content": user_prompt}));

  for round in 0..=MCP_MAX_ROUNDS {
    let last_round = round == MCP_MAX_ROUNDS;
    let mut body = serde_json::json!({
      "model": agent.model,
      "stream": false,
      "messages": messages,
    });
    if !last_round {
      body["tools"] = Value::Array(openai_tools.clone());
      body["tool_choice"] = Value::String("auto".to_string());
    }
    compact_old_tool_messages(&mut messages, 1);
    let (status, raw) = {
      let mut attempt = 0u8;
      loop {
        let mut req = client
          .post(&endpoint)
          .header(reqwest::header::CONTENT_TYPE, "application/json")
          .json(&body);
        if !agent.api_key.trim().is_empty() {
          req = req.bearer_auth(agent.api_key.trim());
        }
        let resp = req.send().await.map_err(|e| format!("Permintaan API model gagal: {e}"))?;
        let status = resp.status();
        let raw = resp.text().await.map_err(|e| format!("Gagal membaca respons model: {e}"))?;
        if !status.is_success() && attempt == 0 {
          let msg = extract_provider_error_msg(&raw);
          if is_quota_error(status.as_u16(), &msg) {
            if let Some(secs) = quota_retry_delay_secs(&raw, &msg) {
              attempt += 1;
              on_progress(format!(
                "Kuota/rate-limit API tercapai, mencoba lagi dalam {secs} detik…"));
              tokio::time::sleep(Duration::from_secs(secs)).await;
              continue;
            }
          }
        }
        break (status, raw);
      }
    };
    if !status.is_success() {
      let msg = extract_provider_error_msg(&raw);
      // Provider/model tidak mendukung tools: jatuh ke chat biasa sekali.
      if round == 0 && !is_quota_error(status.as_u16(), &msg)
        && msg.to_ascii_lowercase().contains("tool") {
        return execute_openai_api_turn_plain(agent, system_prompt, user_prompt, on_progress)
          .await;
      }
      return Err(provider_error_message_id(status.as_u16(), &msg));
    }
    let parsed: Value =
      serde_json::from_str(&raw).map_err(|e| format!("Gagal mengurai JSON model: {e}"))?;
    let message = parsed
      .get("choices")
      .and_then(|c| c.get(0))
      .and_then(|c0| c0.get("message"))
      .cloned()
      .ok_or_else(|| "Respons API tidak berisi pesan".to_string())?;
    let tool_calls = message
      .get("tool_calls")
      .and_then(|v| v.as_array())
      .cloned()
      .unwrap_or_default();
    if tool_calls.is_empty() || last_round {
      let reply = message
        .get("content")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "API tidak mengembalikan teks jawaban".to_string())?;
      return Ok(reply);
    }
    messages.push(message);
    for call in &tool_calls {
      let call_id = call.get("id").and_then(|v| v.as_str()).unwrap_or("call_0").to_string();
      let fn_name = call
        .get("function")
        .and_then(|f| f.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
      let args_raw = call
        .get("function")
        .and_then(|f| f.get("arguments"))
        .and_then(|v| v.as_str())
        .unwrap_or("{}");
      let arguments: Value = serde_json::from_str(args_raw).unwrap_or_else(|_| serde_json::json!({}));
      let result_text = match exposed.get(&fn_name) {
        Some(tool) => {
          // Mode Tanya dulu (default): tool non-read-only butuh persetujuan
          // pengguna per panggilan; read-only boleh otomatis.
          let approved = if tool.read_only || mcp_tool_mode == McpToolMode::Auto {
            true
          } else {
            match app {
              Some(app) => {
                on_progress(format!(
                  "Menunggu persetujuan untuk tool MCP {} dari server {}…",
                  tool.original_name, tool.cfg.name
                ));
                request_mcp_tool_approval(app, &tool.cfg.name, &tool.original_name, &arguments)
                  .await
              }
              None => false,
            }
          };
          if !approved {
            "ERROR: pengguna menolak atau tidak menyetujui menjalankan tool ini".to_string()
          } else {
            on_progress(format!(
              "Menjalankan tool MCP {} dari server {}…",
              tool.original_name, tool.cfg.name
            ));
            match crate::mcp_bridge::call_server_tool(&tool.cfg, &tool.original_name, arguments)
              .await
            {
              Ok(text) => text,
              Err(e) => format!("ERROR: {e}"),
            }
          }
        }
        None => format!("ERROR: tool tidak dikenal: {fn_name}"),
      };
      let truncated: String = result_text.chars().take(MCP_TOOL_RESULT_MAX_CHARS).collect();
      messages.push(serde_json::json!({
        "role": "tool",
        "tool_call_id": call_id,
        "content": truncated,
      }));
    }
  }
  Err("Putaran tool MCP melebihi batas".to_string())
}


#[cfg(desktop)]
fn build_augmented_path() -> Option<String> {
  #[cfg(unix)]
  {
    let cur = std::env::var("PATH").unwrap_or_default();
    let home = std::env::var("HOME").unwrap_or_default();
    let mut parts: Vec<String> = if cur.is_empty() {
      Vec::new()
    } else {
      cur.split(':').map(|s| s.to_string()).collect()
    };
    let mut extras = vec![
      "/opt/homebrew/bin".to_string(),
      "/usr/local/bin".to_string(),
      "/usr/bin".to_string(),
      "/bin".to_string(),
    ];
    if !home.is_empty() {
      extras.push(format!("{home}/.local/bin"));
      extras.push(format!("{home}/.npm-global/bin"));
      extras.push(format!("{home}/.cargo/bin"));
    }
    for ex in extras {
      if !parts.iter().any(|p| p == &ex) {
        parts.push(ex);
      }
    }
    Some(parts.join(":"))
  }
  #[cfg(not(unix))]
  {
    None
  }
}

#[cfg(desktop)]
enum CliStreamEvent {
  Stdout(String),
  Stderr(String),
  Finished(Result<Option<i32>, String>),
}

#[cfg(desktop)]
pub async fn execute_local_cli_turn<F>(
  agent: &ExternalAgentRecord,
  full_prompt: &str,
  mut on_progress: F,
) -> Result<String, String>
where
  F: FnMut(String),
{
  let (final_args, stdin_payload) = build_cli_args_and_stdin(&agent.args, full_prompt);
  let mut cmd = Command::new(&agent.command);
  cmd.args(&final_args);
  if let Some(dir) = agent.workdir.as_deref().filter(|d| !d.trim().is_empty()) {
    cmd.current_dir(dir);
  }
  if let Some(path_val) = build_augmented_path() {
    cmd.env("PATH", path_val);
  }
  if stdin_payload.is_some() {
    cmd.stdin(Stdio::piped());
  } else {
    cmd.stdin(Stdio::null());
  }
  cmd.stdout(Stdio::piped());
  cmd.stderr(Stdio::piped());

  #[cfg(windows)]
  {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    cmd.creation_flags(CREATE_NO_WINDOW);
  }

  let mut child = cmd
    .spawn()
    .map_err(|e| format!("启动本地 CLI「{}」失败: {e}", agent.command))?;

  if let (Some(mut stdin_handle), Some(input_text)) = (child.stdin.take(), stdin_payload) {
    std::thread::spawn(move || {
      let _ = stdin_handle.write_all(input_text.as_bytes());
      let _ = stdin_handle.flush();
    });
  }

  let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<CliStreamEvent>();

  if let Some(mut stdout) = child.stdout.take() {
    let tx_out = tx.clone();
    std::thread::spawn(move || {
      let mut buf = [0u8; 4096];
      while let Ok(n) = stdout.read(&mut buf) {
        if n == 0 {
          break;
        }
        let s = String::from_utf8_lossy(&buf[..n]).to_string();
        let _ = tx_out.send(CliStreamEvent::Stdout(s));
      }
    });
  }

  if let Some(mut stderr) = child.stderr.take() {
    let tx_err = tx.clone();
    std::thread::spawn(move || {
      let mut buf = [0u8; 2048];
      while let Ok(n) = stderr.read(&mut buf) {
        if n == 0 {
          break;
        }
        let s = String::from_utf8_lossy(&buf[..n]).to_string();
        let _ = tx_err.send(CliStreamEvent::Stderr(s));
      }
    });
  }

  let (kill_tx, kill_rx) = std::sync::mpsc::channel::<()>();
  let tx_done = tx.clone();
  drop(tx);
  std::thread::spawn(move || {
    loop {
      match child.try_wait() {
        Ok(Some(status)) => {
          let _ = tx_done.send(CliStreamEvent::Finished(Ok(status.code())));
          return;
        }
        Ok(None) => {
          if kill_rx.try_recv().is_ok() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = tx_done.send(CliStreamEvent::Finished(Err(
              "本地 CLI 执行超时（120 秒）".to_string(),
            )));
            return;
          }
          std::thread::sleep(Duration::from_millis(80));
        }
        Err(err) => {
          let _ = tx_done.send(CliStreamEvent::Finished(Err(format!(
            "等待 CLI 进程退出失败: {err}"
          ))));
          return;
        }
      }
    }
  });

  let mut stdout_acc = String::new();
  let mut stderr_acc = String::new();
  let mut exit_result: Option<Result<Option<i32>, String>> = None;
  let mut last_emit = Instant::now() - Duration::from_secs(1);
  let deadline = tokio::time::Instant::now() + Duration::from_secs(120);

  loop {
    let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remain.is_zero() {
      let _ = kill_tx.send(());
      return Err("本地 CLI 执行超时（120 秒）".to_string());
    }
    match tokio::time::timeout(remain, rx.recv()).await {
      Ok(Some(CliStreamEvent::Stdout(chunk))) => {
        stdout_acc.push_str(&chunk);
        if last_emit.elapsed() >= Duration::from_millis(180) && !stdout_acc.trim().is_empty() {
          last_emit = Instant::now();
          on_progress(stdout_acc.trim().to_string());
        }
      }
      Ok(Some(CliStreamEvent::Stderr(chunk))) => {
        if stderr_acc.len() < 2048 {
          stderr_acc.push_str(&chunk);
        }
      }
      Ok(Some(CliStreamEvent::Finished(res))) => {
        exit_result = Some(res);
      }
      Ok(None) => break,
      Err(_) => {
        let _ = kill_tx.send(());
        return Err("本地 CLI 执行超时（120 秒）".to_string());
      }
    }
  }

  let final_out = stdout_acc.trim().to_string();
  match exit_result {
    Some(Err(timeout_err)) => Err(timeout_err),
    Some(Ok(Some(code))) if code != 0 && final_out.is_empty() => {
      let err_detail: String = stderr_acc.trim().chars().take(240).collect();
      if err_detail.is_empty() {
        Err(format!("本地 CLI 退出码 {code}，未返回内容"))
      } else {
        Err(format!("CLI 错误({code}): {err_detail}"))
      }
    }
    _ => {
      if final_out.is_empty() {
        let err_detail: String = stderr_acc.trim().chars().take(240).collect();
        if err_detail.is_empty() {
          Err("本地 CLI 未输出有效内容".to_string())
        } else {
          Err(err_detail)
        }
      } else {
        Ok(final_out)
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::{
    build_cli_args_and_stdin, build_openai_endpoint, extract_openai_sse_delta,
    compact_old_tool_messages, is_quota_error, normalize_external_agent_input,
    normalize_tool_parameters, provider_error_message_id, quota_retry_delay_secs,
    sanitize_tool_name, select_mcp_tool_indices, tool_read_only,
  };
  use crate::storage::ExternalAgentKind;

  #[test]
  fn mcp_tool_read_only_requires_annotation() {
    assert!(tool_read_only(
      &serde_json::json!({"annotations": {"readOnlyHint": true}})
    ));
    assert!(!tool_read_only(&serde_json::json!({"name": "x"})));
    assert!(!tool_read_only(
      &serde_json::json!({"annotations": {"readOnlyHint": false}})
    ));
  }

  fn dummy_tools(prefix: &str, count: usize) -> Vec<serde_json::Value> {
    (0..count)
      .map(|i| serde_json::json!({"name": format!("{prefix}_tool_{i}"), "description": "dummy"}))
      .collect()
  }

  // Regresi live 2026-12-15: REA (274 tool, server pertama) memonopoli cap
  // 64 sehingga 89 tool MT Manager tidak pernah sampai ke model dan Gemini
  // menolak memakai MT Manager. Kuota harus adil per server.
  #[test]
  fn mcp_tool_selection_fair_quota_per_server() {
    let names = vec!["MCP VPS".to_string(), "MCP MANAGER".to_string()];
    let per_server = vec![dummy_tools("rea", 274), dummy_tools("mt", 89)];
    let chosen = select_mcp_tool_indices(&names, &per_server, "halo apa kabar", 64);
    assert_eq!(chosen.len(), 64);
    assert_eq!(chosen.iter().filter(|(s, _)| *s == 0).count(), 32);
    assert_eq!(chosen.iter().filter(|(s, _)| *s == 1).count(), 32);
  }

  #[test]
  fn mcp_tool_selection_relevant_tool_rises() {
    let names = vec!["MCP VPS".to_string(), "MCP MANAGER".to_string()];
    let mut mt = dummy_tools("mt", 89);
    // Tool relevan ditaruh paling akhir: tanpa skor relevansi ia tidak akan
    // masuk kuota 32 server-nya.
    mt[88] = serde_json::json!({
      "name": "mt_device_get_info",
      "description": "Get device information: model, Android version, manufacturer"
    });
    let per_server = vec![dummy_tools("rea", 274), mt];
    let chosen = select_mcp_tool_indices(
      &names,
      &per_server,
      "Pakai tool MT Manager untuk cek info perangkat saya, sebutkan model dan versi Android-nya",
      64,
    );
    assert!(chosen.contains(&(1, 88)), "mt_device_get_info harus terpilih: {chosen:?}");
    assert_eq!(chosen[0], (1, 88), "tool paling relevan harus di urutan pertama");
  }

  #[test]
  fn mcp_tool_selection_redistributes_unused_quota() {
    let names = vec!["Kecil".to_string(), "Besar".to_string()];
    let per_server = vec![dummy_tools("a", 2), dummy_tools("b", 100)];
    let chosen = select_mcp_tool_indices(&names, &per_server, "halo", 64);
    assert_eq!(chosen.len(), 64);
    assert_eq!(chosen.iter().filter(|(s, _)| *s == 0).count(), 2);
    assert_eq!(chosen.iter().filter(|(s, _)| *s == 1).count(), 62);
  }


  // Regresi live 2026-12-15: 429 kuota Gemini tampil mentah Inggris.
  #[test]
  fn quota_error_maps_to_indonesian() {
    let gemini = "You exceeded your current quota, please check your plan and billing details.";
    assert!(is_quota_error(429, gemini));
    assert!(is_quota_error(400, "RESOURCE_EXHAUSTED"));
    assert!(!is_quota_error(401, "invalid api key"));
    let mapped = provider_error_message_id(429, gemini);
    assert!(mapped.contains("Kuota API habis/terbatas"), "{mapped}");
    assert!(!mapped.contains("exceeded"), "{mapped}");
    assert_eq!(provider_error_message_id(500, "boom"), "HTTP 500: boom");
  }

  #[test]
  fn quota_retry_only_for_transient_limit() {
    // Kuota paket/harian: jangan retry.
    assert_eq!(quota_retry_delay_secs("", "check your plan and billing details"), None);
    assert_eq!(quota_retry_delay_secs("", "quota exceeded per day"), None);
    // retryDelay singkat dihormati, yang panjang tidak ditunggu.
    assert_eq!(quota_retry_delay_secs("{\"retryDelay\": \"7s\"}", "rate limit"), Some(7));
    assert_eq!(quota_retry_delay_secs("{\"retryDelay\": \"54s\"}", "rate limit"), None);
    assert_eq!(quota_retry_delay_secs("", "rate limit"), Some(5));
  }

  #[test]
  fn old_tool_results_are_compacted() {
    let big = "x".repeat(8000);
    let mut msgs = vec![
      serde_json::json!({"role": "user", "content": "halo"}),
      serde_json::json!({"role": "tool", "tool_call_id": "a", "content": big}),
      serde_json::json!({"role": "tool", "tool_call_id": "b", "content": big}),
    ];
    compact_old_tool_messages(&mut msgs, 1);
    let old = msgs[1]["content"].as_str().unwrap();
    assert!(old.chars().count() < 1400, "{}", old.chars().count());
    assert!(old.contains("diringkas"));
    assert_eq!(msgs[2]["content"].as_str().unwrap().chars().count(), 8000);
  }

  #[test]
  fn openai_endpoint_and_sse_delta_parse_cleanly() {
    assert_eq!(
      build_openai_endpoint("https://api.deepseek.com/v1/"),
      "https://api.deepseek.com/v1/chat/completions"
    );
    assert_eq!(
      build_openai_endpoint("https://api.openai.com/v1/chat/completions"),
      "https://api.openai.com/v1/chat/completions"
    );

    let chunks = [
      "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}",
      "data: {\"choices\":[{\"delta\":{\"content\":\"Valkey-\"}}]}",
      "data: {\"choices\":[{\"delta\":{\"content\":\"9921\"}}]}",
      "data: [DONE]",
    ];
    let combined: String = chunks
      .iter()
      .filter_map(|line| extract_openai_sse_delta(line))
      .collect();
    assert_eq!(combined, "Valkey-9921");
  }

  #[test]
  fn mcp_tool_name_and_schema_normalized() {
    assert_eq!(sanitize_tool_name("rea.analyze/apk"), "rea_analyze_apk");
    assert_eq!(sanitize_tool_name("..."), "tool");
    let params = normalize_tool_parameters(Some(&serde_json::json!({
      "$schema": "http://json-schema.org/draft-07/schema#",
      "type": "object",
      "properties": {"path": {"type": "string"}}
    })));
    assert!(params.get("$schema").is_none());
    assert_eq!(params["type"], "object");
    let empty = normalize_tool_parameters(None);
    assert_eq!(empty["type"], "object");
    assert!(empty["properties"].is_object());
  }

  #[test]
  fn cli_args_placeholder_or_stdin_fallback() {
    let (args1, stdin1) =
      build_cli_args_and_stdin(&["-p".into(), "{prompt}".into()], "hello world");
    assert_eq!(args1, vec!["-p", "hello world"]);
    assert_eq!(stdin1, None);

    let (args2, stdin2) = build_cli_args_and_stdin(&["exec".into()], "hello world");
    assert_eq!(args2, vec!["exec"]);
    assert_eq!(stdin2.as_deref(), Some("hello world"));
  }

  #[test]
  fn normalize_external_agent_validates_api_and_cli() {
    let bad_url = normalize_external_agent_input(
      None,
      ExternalAgentKind::OpenaiApi,
      "BadApi",
      "http://example.com/v1",
      "sk-1",
      "gpt-4o",
      "",
      vec![],
      None,
      None,
    );
    assert!(bad_url.is_err());

    let local_ok = normalize_external_agent_input(
      None,
      ExternalAgentKind::OpenaiApi,
      "LocalOllama",
      "http://127.0.0.1:11434/v1/",
      "",
      "qwen2.5",
      "",
      vec![],
      None,
      None,
    )
    .expect("localhost http should succeed");
    assert_eq!(local_ok.base_url, "http://127.0.0.1:11434/v1");

    let cli_ok = normalize_external_agent_input(
      None,
      ExternalAgentKind::LocalCli,
      "Claude Code",
      "",
      "",
      "",
      "claude",
      vec!["-p".into()],
      Some("/tmp"),
      None,
    )
    .expect("cli agent should succeed");
    assert_eq!(cli_ok.command, "claude");
    assert_eq!(cli_ok.account_key().provider_id.as_str(), "cli");
  }
}
