use crate::storage::GroupMediaAttachment;
use base64::Engine as _;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const CHROME_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36";

static PROTOCOL_CLIENT_CACHE: OnceLock<Mutex<HashMap<(String, u64), reqwest::Client>>> = OnceLock::new();

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectUploadAttachment {
  pub name: String,
  pub mime_type: String,
  pub data_base64: String,
  #[serde(default)]
  pub size: usize,
}

#[derive(Debug)]
pub enum ProtocolOutcome<T> {
  Ok(T),
  NeedsAuth(String),
  NeedsApproval {
    partial_text: String,
    thread_url: Option<String>,
    approval: crate::storage::DirectApprovalRequest,
  },
  FallbackWebView(String),
}

#[derive(Debug, Clone)]
pub struct ProtocolReply {
  pub text: String,
  pub media: Vec<GroupMediaAttachment>,
  pub thread_url: Option<String>,
}

pub fn build_fresh_protocol_http_client(
  proxy_url: Option<&url::Url>,
  timeout_secs: u64,
) -> Result<reqwest::Client, String> {
  let mut builder = crate::platform::new_reqwest_client_builder()
    .user_agent(CHROME_UA)
    .connect_timeout(Duration::from_secs(10))
    .timeout(Duration::from_secs(timeout_secs))
    .pool_idle_timeout(Duration::from_secs(30))
    .pool_max_idle_per_host(4)
    .tcp_keepalive(Duration::from_secs(30));

  if let Some(upstream) = proxy_url {
    let effective = crate::proxy_bridge::resolve_local_http_proxy(upstream)?;
    let proxy = reqwest::Proxy::all(effective.as_str())
      .map_err(|e| format!("构造协议代理失败: {e}"))?;
    builder = builder.proxy(proxy);
  }

  builder
    .build()
    .map_err(|e| format!("初始化协议 HTTP 客户端失败: {e}"))
}

pub fn evict_protocol_http_client(proxy_url: Option<&url::Url>) {
  let Some(upstream) = proxy_url else {
    return;
  };
  let effective = crate::proxy_bridge::resolve_local_http_proxy(upstream).ok();
  if let Some(cache) = PROTOCOL_CLIENT_CACHE.get() {
    if let Ok(mut guard) = cache.lock() {
      guard.retain(|(k, _), _| {
        k != upstream.as_str() && effective.as_ref().is_none_or(|e| k != e.as_str())
      });
    }
  }
}

pub fn classify_transport_hint(chain: &str, is_timeout: bool, is_connect: bool) -> Option<&'static str> {
  let lower = chain.to_ascii_lowercase();
  if lower.contains("503") || lower.contains("tunnel") {
    Some("代理隧道不可用，请检查账号代理或系统代理节点")
  } else if lower.contains("407") {
    Some("代理认证失败 (HTTP 407)")
  } else if is_timeout || lower.contains("timed out") || lower.contains("timeout") {
    Some("连接超时")
  } else if is_connect {
    Some("网络连接失败，请检查代理或网络")
  } else {
    None
  }
}

pub fn format_reqwest_error(err: &reqwest::Error) -> String {
  use std::error::Error as _;
  let mut parts = vec![err.to_string()];
  let mut cur = err.source();
  while let Some(src) = cur {
    let s = src.to_string();
    if !parts.last().is_some_and(|p| p == &s) {
      parts.push(s);
    }
    cur = src.source();
  }
  let chain = parts.join(": ");
  match classify_transport_hint(&chain, err.is_timeout(), err.is_connect()) {
    Some(hint) => format!("{hint} ({chain})"),
    None => chain,
  }
}

pub fn build_protocol_http_client(
  proxy_url: Option<&url::Url>,
  timeout_secs: u64,
) -> Result<reqwest::Client, String> {
  let Some(upstream) = proxy_url else {
    return build_fresh_protocol_http_client(None, timeout_secs);
  };
  let effective = crate::proxy_bridge::resolve_local_http_proxy(upstream)?;
  let cache_key = (effective.as_str().to_string(), timeout_secs);
  let cache = PROTOCOL_CLIENT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
  if let Ok(guard) = cache.lock() {
    if let Some(existing) = guard.get(&cache_key) {
      return Ok(existing.clone());
    }
  }

  let built = build_fresh_protocol_http_client(Some(upstream), timeout_secs)?;
  if let Ok(mut guard) = cache.lock() {
    if guard.len() > 32 {
      guard.clear();
    }
    guard.insert(cache_key, built.clone());
  }
  Ok(built)
}

pub fn extract_markdown_media(text: &str) -> Vec<GroupMediaAttachment> {
  let mut out = Vec::new();
  let mut seen = std::collections::HashSet::new();
  let bytes = text.as_bytes();
  let mut i = 0usize;
  while i + 3 < bytes.len() {
    if bytes[i] == b'!' && bytes[i + 1] == b'[' {
      if let Some(close_bracket) = text[i + 2..].find("](") {
        let alt_start = i + 2;
        let url_start = alt_start + close_bracket + 2;
        if let Some(close_paren) = text[url_start..].find(')') {
          let alt = text[alt_start..alt_start + close_bracket].trim();
          let raw_target = text[url_start..url_start + close_paren].trim();
          let url = raw_target
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(['<', '>']);
          if (url.starts_with("https://")
            || url.starts_with("http://")
            || url.starts_with("data:image/"))
            && seen.insert(url.to_string())
          {
            let lower = url.to_ascii_lowercase();
            let kind = if lower.contains(".mp4") || lower.contains(".webm") || lower.contains(".mov") {
              "video"
            } else {
              "image"
            };
            out.push(GroupMediaAttachment {
              kind: kind.to_string(),
              url: url.to_string(),
              mime_type: None,
              name: if alt.is_empty() { None } else { Some(alt.to_string()) },
            });
          }
          i = url_start + close_paren + 1;
          continue;
        }
      }
    }
    i += 1;
  }
  out
}

fn media_host_is_private(host: &str) -> bool {
  let lower = host.trim().trim_matches(['[', ']']).to_ascii_lowercase();
  if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(".local") {
    return true;
  }
  match lower.parse::<std::net::IpAddr>() {
    Ok(std::net::IpAddr::V4(ip)) => {
      ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
    }
    Ok(std::net::IpAddr::V6(ip)) => {
      let first = ip.segments()[0];
      ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
    }
    Err(_) => false,
  }
}

fn cookie_may_be_sent_to(host: &str) -> bool {
  // Cookie sesi hanya dikirim ke host first-party penyedia; CDN media memakai
  // URL bertanda tangan dan tidak memerlukan cookie akun.
  const FIRST_PARTY: [&str; 8] = [
    "muse.ai",
    "meta.com",
    "hark.com",
    "cue.im",
    "manus.im",
    "doubao.com",
    "chatgpt.com",
    "openai.com",
  ];
  let lower = host.to_ascii_lowercase();
  FIRST_PARTY
    .iter()
    .any(|d| lower == *d || lower.ends_with(&format!(".{d}")))
}

pub async fn fetch_media_as_data_url(
  client: &reqwest::Client,
  cookie_header: &str,
  media_url: &str,
  fallback_mime: &str,
  max_bytes: usize,
) -> Option<String> {
  // URL media berasal dari output AI/server: wajib HTTPS, tolak host privat
  // (anti-SSRF), dan jangan bocorkan cookie sesi ke host arbitrer.
  let parsed = url::Url::parse(media_url.trim()).ok()?;
  if parsed.scheme() != "https" {
    return None;
  }
  let host = parsed.host_str()?.to_string();
  if media_host_is_private(&host) {
    return None;
  }
  let mut req = client.get(parsed);
  if !cookie_header.trim().is_empty() && cookie_may_be_sent_to(&host) {
    req = req.header(reqwest::header::COOKIE, cookie_header);
  }
  let resp = req.send().await.ok()?;
  if resp.url().scheme() != "https"
    || resp.url().host_str().is_none_or(media_host_is_private)
  {
    return None;
  }
  if !resp.status().is_success() {
    return None;
  }
  let content_type = resp
    .headers()
    .get(reqwest::header::CONTENT_TYPE)
    .and_then(|v| v.to_str().ok())
    .map(|s| s.split(';').next().unwrap_or(s).trim().to_string())
    .filter(|s| {
      let lower = s.to_ascii_lowercase();
      lower.starts_with("image/") || lower.starts_with("video/")
    })
    .unwrap_or_else(|| fallback_mime.to_string());
  if let Some(len) = resp.content_length() {
    if len as usize > max_bytes {
      return None;
    }
  }
  let bytes = resp.bytes().await.ok()?;
  if bytes.is_empty() || bytes.len() > max_bytes {
    return None;
  }
  let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
  Some(format!("data:{content_type};base64,{b64}"))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn extract_markdown_media_deduplicates_and_classifies() {
    let md = "看图 ![img](https://cdn.example.com/a.png) 和 ![vid](https://cdn.example.com/b.mp4) 以及重复 ![dup](https://cdn.example.com/a.png)";
    let list = extract_markdown_media(md);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].kind, "image");
    assert_eq!(list[0].url, "https://cdn.example.com/a.png");
    assert_eq!(list[1].kind, "video");
  }

  #[test]
  fn classify_transport_hint_identifies_proxy_tunnel_and_timeout() {
    assert_eq!(
      classify_transport_hint("hyper::Error(Connect, TunnelUnsuccessful): 503", false, true),
      Some("代理隧道不可用，请检查账号代理或系统代理节点")
    );
    assert_eq!(
      classify_transport_hint("proxy authentication required: 407", false, true),
      Some("代理认证失败 (HTTP 407)")
    );
    assert_eq!(
      classify_transport_hint("operation timed out", true, false),
      Some("连接超时")
    );
    assert_eq!(
      classify_transport_hint("connection refused", false, true),
      Some("网络连接失败，请检查代理或网络")
    );
    assert_eq!(classify_transport_hint("unexpected eof", false, false), None);
  }
}
