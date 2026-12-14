// MCP bridge (klien): discovery & pemanggilan tool server MCP eksternal
// via stdio / HTTP JSON-RPC. Diport selektif dari upstream ldjx7 v0.7.0,
// disesuaikan Bahasa Indonesia. Server MCP lokal upstream tidak diport
// karena bergantung desktop_tools/browser_bridge yang belum ada di basis ini.
use crate::storage::{McpDiscoveredToolInfo, McpServerConfig, McpTransportKind};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

fn parse_sse_or_json_rpc(raw_body: &str, expected_id: u64) -> Result<Value, String> {
  let trimmed = raw_body.trim();
  if trimmed.is_empty() {
    return Err("Respons MCP HTTP kosong".to_string());
  }
  if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
    return Ok(val);
  }
  let mut candidate: Option<Value> = None;
  for line in trimmed.lines() {
    if let Some(data) = line.trim().strip_prefix("data:") {
      let json_str = data.trim();
      if json_str.is_empty() || json_str == "[DONE]" {
        continue;
      }
      if let Ok(val) = serde_json::from_str::<Value>(json_str) {
        if val.get("id").and_then(|v| v.as_u64()) == Some(expected_id) {
          return Ok(val);
        }
        candidate = Some(val);
      }
    }
  }
  candidate.ok_or_else(|| "Respons MCP HTTP tidak dapat diurai".to_string())
}

fn extract_jsonrpc_result(resp: Value) -> Result<Value, String> {
  if let Some(err) = resp.get("error") {
    let msg = err.get("message").and_then(|v| v.as_str()).unwrap_or("MCP server error");
    let code = err.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    return Err(format!("Error MCP ({code}): {msg}"));
  }
  Ok(resp.get("result").cloned().unwrap_or(Value::Null))
}

pub fn format_mcp_call_result_text(result: &Value) -> String {
  if let Some(arr) = result.get("content").and_then(|v| v.as_array()) {
    let parts: Vec<String> = arr
      .iter()
      .filter_map(|item| {
        let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("text");
        if kind == "text" {
          item.get("text").and_then(|v| v.as_str()).map(ToString::to_string)
        } else {
          Some(item.to_string())
        }
      })
      .collect();
    if !parts.is_empty() {
      let joined = parts.join("\n");
      if result.get("isError").and_then(|v| v.as_bool()) == Some(true) {
        return format!("ERROR: {joined}");
      }
      return joined;
    }
  }
  serde_json::to_string_pretty(result).unwrap_or_else(|_| result.to_string())
}

fn stdio_jsonrpc_exchange(cfg: &McpServerConfig, method: &str, params: Value) -> Result<Value, String> {
  let cmd = cfg.command.trim();
  if cmd.is_empty() {
    return Err("Perintah MCP stdio tidak boleh kosong".to_string());
  }
  let mut command = Command::new(cmd);
  command.args(&cfg.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
  #[cfg(windows)]
  {
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x08000000);
  }
  let mut child = command.spawn().map_err(|e| format!("Gagal menjalankan proses MCP '{cmd}': {e}"))?;
  let mut stdin = child.stdin.take().ok_or("Tidak dapat membuka stdin MCP")?;
  let stdout = child.stdout.take().ok_or("Tidak dapat membuka stdout MCP")?;
  let (line_tx, line_rx) = std::sync::mpsc::channel::<Result<String, String>>();
  std::thread::spawn(move || {
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    loop {
      line.clear();
      match reader.read_line(&mut line) {
        Ok(0) => break,
        Ok(_) => {
          if line_tx.send(Ok(line.clone())).is_err() {
            break;
          }
        }
        Err(e) => {
          let _ = line_tx.send(Err(e.to_string()));
          break;
        }
      }
    }
  });
  let write_msg = |st: &mut std::process::ChildStdin, val: &Value| -> Result<(), String> {
    let s = serde_json::to_string(val).map_err(|e| e.to_string())?;
    st.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
    st.write_all(b"\n").map_err(|e| e.to_string())?;
    st.flush().map_err(|e| e.to_string())
  };
  let wait_for_id = |target_id: u64, deadline: std::time::Instant| -> Result<Value, String> {
    loop {
      let now = std::time::Instant::now();
      if now >= deadline {
        return Err(format!("Menunggu respons MCP timeout (method={method})"));
      }
      let line = line_rx
        .recv_timeout(deadline.saturating_duration_since(now))
        .map_err(|_| format!("Menunggu respons MCP timeout (method={method})"))??;
      let t = line.trim();
      if t.is_empty() {
        continue;
      }
      if let Ok(val) = serde_json::from_str::<Value>(t) {
        if val.get("id").and_then(|v| v.as_u64()) == Some(target_id) {
          return Ok(val);
        }
      }
    }
  };
  let deadline = std::time::Instant::now() + Duration::from_secs(18);
  let res = (|| {
    write_msg(&mut stdin, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"multi-agent","version":env!("CARGO_PKG_VERSION")}}}))?;
    extract_jsonrpc_result(wait_for_id(1, deadline)?)?;
    write_msg(&mut stdin, &json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
    write_msg(&mut stdin, &json!({"jsonrpc":"2.0","id":2,"method":method,"params":params}))?;
    extract_jsonrpc_result(wait_for_id(2, deadline)?)
  })();
  drop(stdin);
  let _ = child.kill();
  let _ = child.wait();
  res
}

async fn http_jsonrpc_exchange(cfg: &McpServerConfig, method: &str, params: Value) -> Result<Value, String> {
  let url = cfg.url.trim();
  if url.is_empty() {
    return Err("URL MCP HTTP tidak boleh kosong".to_string());
  }
  let client = crate::platform::new_reqwest_client_builder()
    .connect_timeout(Duration::from_secs(8))
    .timeout(Duration::from_secs(20))
    .build()
    .map_err(|e| format!("Gagal inisialisasi klien MCP HTTP: {e}"))?;
  let send_rpc = |rpc_body: Value, session_id: Option<&str>| {
    let mut req = client
      .post(url)
      .header(reqwest::header::CONTENT_TYPE, "application/json")
      .header(reqwest::header::ACCEPT, "application/json, text/event-stream");
    if !cfg.bearer_token.trim().is_empty() {
      req = req.bearer_auth(cfg.bearer_token.trim());
    }
    if let Some(sid) = session_id.filter(|s| !s.is_empty()) {
      req = req.header("Mcp-Session-Id", sid);
    }
    req.json(&rpc_body)
  };
  let init_resp = send_rpc(
    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"multi-agent","version":env!("CARGO_PKG_VERSION")}}}),
    None,
  )
  .send()
  .await
  .map_err(|e| format!("Gagal inisialisasi sesi MCP HTTP: {e}"))?;
  let init_status = init_resp.status();
  let session_id = init_resp
    .headers()
    .get("mcp-session-id")
    .and_then(|v| v.to_str().ok())
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty());
  if !init_status.is_success() {
    let err_body = init_resp.text().await.unwrap_or_default();
    return Err(format!("MCP HTTP initialize {init_status}: {err_body}"));
  }
  let _ = send_rpc(
    json!({"jsonrpc":"2.0","method":"notifications/initialized","params":{}}),
    session_id.as_deref(),
  )
  .send()
  .await;
  let resp = send_rpc(json!({"jsonrpc":"2.0","id":2,"method":method,"params":params}), session_id.as_deref())
    .send()
    .await
    .map_err(|e| format!("Permintaan MCP HTTP gagal: {e}"))?;
  let status = resp.status();
  let text = resp.text().await.map_err(|e| format!("Gagal membaca respons MCP HTTP: {e}"))?;
  if !status.is_success() {
    return Err(format!("MCP HTTP {status}: {text}"));
  }
  extract_jsonrpc_result(parse_sse_or_json_rpc(&text, 2)?)
}

async fn mcp_jsonrpc_call(cfg: &McpServerConfig, method: &str, params: Value) -> Result<Value, String> {
  match cfg.transport {
    McpTransportKind::Stdio => {
      let cfg_owned = cfg.clone();
      let m_owned = method.to_string();
      tokio::task::spawn_blocking(move || stdio_jsonrpc_exchange(&cfg_owned, &m_owned, params))
        .await
        .map_err(|e| format!("Eksekusi MCP stdio error: {e}"))?
    }
    McpTransportKind::Http => http_jsonrpc_exchange(cfg, method, params).await,
  }
}

pub async fn list_server_tools_raw(cfg: &McpServerConfig) -> Result<Vec<Value>, String> {
  let result = mcp_jsonrpc_call(cfg, "tools/list", json!({})).await?;
  Ok(result.get("tools").and_then(|v| v.as_array()).cloned().unwrap_or_default())
}

pub async fn list_server_tools(cfg: &McpServerConfig) -> Result<Vec<McpDiscoveredToolInfo>, String> {
  let raw_tools = list_server_tools_raw(cfg).await?;
  Ok(
    raw_tools
      .iter()
      .filter_map(|t| {
        let name = t.get("name")?.as_str()?.to_string();
        let description = t.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string();
        Some(McpDiscoveredToolInfo { name, description })
      })
      .collect(),
  )
}

pub async fn call_server_tool(cfg: &McpServerConfig, tool_name: &str, arguments: Value) -> Result<String, String> {
  let result = mcp_jsonrpc_call(cfg, "tools/call", json!({"name": tool_name, "arguments": arguments})).await?;
  Ok(format_mcp_call_result_text(&result))
}
