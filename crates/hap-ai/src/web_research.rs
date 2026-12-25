use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde_json::{Value, json};
use thiserror::Error;
use url::{Host, Url};

use crate::settings::{WebSearchProviderKind, WebSearchSettings};
use crate::{CredentialStore, sanitize_secrets};

pub const WEB_FETCH_TIMEOUT_SECS: u64 = 10;
pub const WEB_FETCH_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const WEB_FETCH_MAX_REDIRECTS: usize = 3;
pub const WEB_CONTENT_MAX_CHARS: usize = 8_000;
pub const WEB_SEARCH_DEFAULT_MAX_RESULTS: usize = 5;
pub const WEB_SEARCH_MAX_RESULTS_CAP: usize = 8;
pub const DEFAULT_TAVILY_BASE_URL: &str = "https://api.tavily.com";
pub const DEFAULT_BRAVE_BASE_URL: &str = "https://api.search.brave.com";

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WebResearchError {
    #[error("invalid url: {0}")]
    InvalidUrl(String),

    #[error("disallowed url scheme '{0}' (only https is allowed)")]
    DisallowedScheme(String),

    #[error("blocked host '{0}'")]
    BlockedHost(String),

    #[error("blocked ip address '{0}'")]
    BlockedIp(String),

    #[error("dns resolution failed: {0}")]
    DnsResolutionFailed(String),

    #[error("too many redirects (max {0})")]
    TooManyRedirects(usize),

    #[error("response exceeded max size ({0} bytes)")]
    ResponseTooLarge(usize),

    #[error("web request timed out")]
    Timeout,

    #[error("web search provider is not configured: {0}")]
    ProviderNotConfigured(String),

    #[error("http status {0}: {1}")]
    HttpStatus(u16, String),

    #[error("network error: {0}")]
    Network(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSearchResultItem {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSearchResponse {
    pub query: String,
    pub provider_label: String,
    pub results: Vec<WebSearchResultItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebFetchResponse {
    pub url: String,
    pub title: Option<String>,
    pub content_markdown: String,
    pub truncated: bool,
    pub used_extract_api: bool,
}

fn validate_public_ipv4(ip: Ipv4Addr) -> Result<(), WebResearchError> {
    let oct = ip.octets();
    let is_cgnat = oct[0] == 100 && (oct[1] & 0b1100_0000) == 64;
    let is_benchmarking = oct[0] == 198 && (oct[1] == 18 || oct[1] == 19);
    let is_ietf_protocol = oct[0] == 192 && oct[1] == 0 && oct[2] == 0;
    let is_reserved = oct[0] >= 240;

    if ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || oct[0] == 0
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || is_cgnat
        || is_benchmarking
        || is_ietf_protocol
        || is_reserved
    {
        return Err(WebResearchError::BlockedIp(ip.to_string()));
    }
    Ok(())
}

fn validate_public_ipv6(ip: Ipv6Addr) -> Result<(), WebResearchError> {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return validate_public_ipv4(mapped);
    }
    // Deprecated IPv4-compatible IPv6 (::a.b.c.d) excluding :: and ::1
    let segs = ip.segments();
    if segs[0..6] == [0, 0, 0, 0, 0, 0] && !ip.is_unspecified() && !ip.is_loopback() {
        let compat = Ipv4Addr::from([
            (segs[6] >> 8) as u8,
            (segs[6] & 0xff) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xff) as u8,
        ]);
        return validate_public_ipv4(compat);
    }

    // 2000::/3（グローバルユニキャスト）以外は一括拒否（NAT64 64:ff9b::/96、ULA、リンクローカル、ループバック等を含む）
    let is_global_unicast = (segs[0] & 0xe000) == 0x2000;
    let is_documentation = segs[0] == 0x2001 && segs[1] == 0x0db8;
    let is_teredo = segs[0] == 0x2001 && segs[1] == 0x0000;
    let is_benchmarking = segs[0] == 0x2001 && segs[1] == 0x0002 && segs[2] == 0x0000;
    let is_orchid =
        segs[0] == 0x2001 && ((segs[1] & 0xfff0) == 0x0010 || (segs[1] & 0xfff0) == 0x0020);
    let is_6to4 = segs[0] == 0x2002;

    if !is_global_unicast
        || is_documentation
        || is_teredo
        || is_benchmarking
        || is_orchid
        || is_6to4
    {
        return Err(WebResearchError::BlockedIp(ip.to_string()));
    }
    Ok(())
}

/// 接続許可可能なグローバル IP アドレスかどうかを検証する（SSRF / DNS Rebinding 対策）。
pub fn validate_public_ip(ip: IpAddr) -> Result<(), WebResearchError> {
    match ip {
        IpAddr::V4(v4) => validate_public_ipv4(v4),
        IpAddr::V6(v6) => validate_public_ipv6(v6),
    }
}

/// 外部取得対象 URL を検証する（`https://` のみ、資格情報なし、内部ホスト/IP 禁止）。
pub fn validate_web_url(raw: &str) -> Result<Url, WebResearchError> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).map_err(|e| WebResearchError::InvalidUrl(e.to_string()))?;
    if !parsed.scheme().eq_ignore_ascii_case("https") {
        return Err(WebResearchError::DisallowedScheme(
            parsed.scheme().to_string(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(WebResearchError::InvalidUrl(
            "credentials in URL are not allowed".to_string(),
        ));
    }
    match parsed.host() {
        Some(Host::Domain(domain)) => {
            let norm = domain.trim_end_matches('.').to_ascii_lowercase();
            if norm.is_empty() {
                return Err(WebResearchError::InvalidUrl("empty host".to_string()));
            }
            if norm == "localhost"
                || norm.ends_with(".localhost")
                || norm.ends_with(".local")
                || norm.ends_with(".internal")
                || norm.ends_with(".home.arpa")
            {
                return Err(WebResearchError::BlockedHost(norm));
            }
            if let Ok(ip) = norm.parse::<IpAddr>() {
                validate_public_ip(ip)?;
            }
        }
        Some(Host::Ipv4(v4)) => validate_public_ip(IpAddr::V4(v4))?,
        Some(Host::Ipv6(v6)) => validate_public_ip(IpAddr::V6(v6))?,
        None => return Err(WebResearchError::InvalidUrl("missing host".to_string())),
    }
    Ok(parsed)
}

/// テストで差し替え可能な DNS リゾルバ抽象。
#[async_trait]
pub trait HostResolver: Send + Sync {
    async fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, WebResearchError>;
}

/// OS 標準名前解決を使用する `HostResolver`。
#[derive(Debug, Default, Clone)]
pub struct SystemHostResolver;

#[async_trait]
impl HostResolver for SystemHostResolver {
    async fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, WebResearchError> {
        let host_owned = host.to_string();
        tokio::task::spawn_blocking(move || {
            (host_owned.as_str(), port)
                .to_socket_addrs()
                .map(|iter| iter.collect::<Vec<_>>())
                .map_err(|e| WebResearchError::DnsResolutionFailed(e.to_string()))
        })
        .await
        .map_err(|e| WebResearchError::DnsResolutionFailed(e.to_string()))?
    }
}

struct SafeReqwestDnsResolver {
    inner: Arc<dyn HostResolver>,
}

impl Resolve for SafeReqwestDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let inner = self.inner.clone();
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs = inner
                .resolve(&host, 0)
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
            if addrs.is_empty() {
                return Err(Box::new(WebResearchError::DnsResolutionFailed(format!(
                    "no addresses returned for '{host}'"
                )))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            for addr in &addrs {
                validate_public_ip(addr.ip())
                    .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?;
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

async fn resolve_and_validate_url(
    url: &Url,
    resolver: &dyn HostResolver,
) -> Result<(), WebResearchError> {
    let port = url.port_or_known_default().unwrap_or(443);
    match url.host() {
        Some(Host::Domain(domain)) => {
            let addrs = resolver.resolve(domain, port).await?;
            if addrs.is_empty() {
                return Err(WebResearchError::DnsResolutionFailed(format!(
                    "no addresses returned for '{domain}'"
                )));
            }
            for addr in addrs {
                validate_public_ip(addr.ip())?;
            }
            Ok(())
        }
        Some(Host::Ipv4(v4)) => validate_public_ip(IpAddr::V4(v4)),
        Some(Host::Ipv6(v6)) => validate_public_ip(IpAddr::V6(v6)),
        None => Err(WebResearchError::InvalidUrl("missing host".to_string())),
    }
}

fn build_safe_http_client(
    resolver: Arc<dyn HostResolver>,
) -> Result<reqwest::Client, WebResearchError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(WEB_FETCH_TIMEOUT_SECS))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .dns_resolver(Arc::new(SafeReqwestDnsResolver { inner: resolver }))
        .user_agent("house-archi-pilot/0.1 (web-research)")
        .build()
        .map_err(|e| WebResearchError::Network(e.to_string()))
}

fn build_test_origin_client() -> Result<reqwest::Client, WebResearchError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(WEB_FETCH_TIMEOUT_SECS))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .user_agent("house-archi-pilot/0.1 (web-research-test)")
        .build()
        .map_err(|e| WebResearchError::Network(e.to_string()))
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if ch != '&' {
            out.push(ch);
            continue;
        }
        let rest = &input[idx + 1..];
        let Some(semi_rel) = rest.find(';') else {
            out.push('&');
            continue;
        };
        if semi_rel > 12 {
            out.push('&');
            continue;
        }
        let ent = &rest[..semi_rel];
        let decoded = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            s if s.starts_with("#x") || s.starts_with("#X") => u32::from_str_radix(&s[2..], 16)
                .ok()
                .and_then(char::from_u32),
            s if s.starts_with('#') => s[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(c) = decoded {
            out.push(c);
            for _ in 0..=semi_rel {
                chars.next();
            }
        } else {
            out.push('&');
        }
    }
    out
}

fn collapse_inline_ws(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_ws = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !prev_ws && !out.is_empty() {
                out.push(' ');
            }
            prev_ws = true;
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out.trim().to_string()
}

fn normalize_markdown_whitespace(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut newline_run = 0usize;
    for line in raw.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            newline_run += 1;
            if newline_run == 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed);
            newline_run = 0;
        }
    }
    out.trim().to_string()
}

fn truncate_to_max_chars(input: &str, max_chars: usize) -> (String, bool) {
    if max_chars == 0 {
        return (String::new(), !input.is_empty());
    }
    if input.chars().count() <= max_chars {
        return (input.to_string(), false);
    }
    let suffix = "\n...(truncated)";
    let suffix_len = suffix.chars().count();
    if max_chars <= suffix_len {
        let s: String = input.chars().take(max_chars).collect();
        return (s, true);
    }
    let keep = max_chars - suffix_len;
    let prefix: String = input.chars().take(keep).collect();
    (format!("{prefix}{suffix}"), true)
}

fn flush_table(rows: &mut Vec<Vec<String>>, out: &mut String) {
    if rows.is_empty() {
        return;
    }
    let col_count = rows.iter().map(Vec::len).max().unwrap_or(0);
    if col_count == 0 {
        rows.clear();
        return;
    }
    out.push('\n');
    for (r_idx, row) in rows.iter().enumerate() {
        out.push('|');
        for c_idx in 0..col_count {
            let cell = row
                .get(c_idx)
                .map(|s| collapse_inline_ws(s).replace('|', "\\|"))
                .unwrap_or_default();
            out.push(' ');
            out.push_str(&cell);
            out.push_str(" |");
        }
        out.push('\n');
        if r_idx == 0 {
            out.push('|');
            for _ in 0..col_count {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    out.push('\n');
    rows.clear();
}

/// 純 Rust で HTML から Markdown 本文と `<title>` を抽出し、文字数上限を適用する。
pub fn extract_html_to_markdown(html: &str, max_chars: usize) -> (Option<String>, String, bool) {
    let mut out = String::new();
    let mut title_buf = String::new();
    let mut in_title = false;
    let mut skip_tag: Option<String> = None;

    let mut in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Option<Vec<String>> = None;
    let mut current_cell: Option<String> = None;

    let mut pos = 0usize;
    let len = html.len();
    while pos < len {
        let rest = &html[pos..];

        // HTML5 Raw Text Element 相当: <script>/<style> 等の中身にある `<` や `<!--` で閉じタグを見失わないよう先頭でスキップする
        if let Some(ref skipping) = skip_tag {
            let lower = rest.to_ascii_lowercase();
            let needle = format!("</{skipping}");
            let mut search_from = 0usize;
            let mut found_end = None;
            while let Some(rel) = lower[search_from..].find(&needle) {
                let start_idx = search_from + rel;
                let after_idx = start_idx + needle.len();
                let next_byte = lower.as_bytes().get(after_idx).copied();
                let is_boundary = matches!(
                    next_byte,
                    None | Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
                );
                if is_boundary && let Some(gt_rel) = lower[after_idx..].find('>') {
                    found_end = Some(after_idx + gt_rel + 1);
                    break;
                }
                search_from = after_idx;
            }
            if let Some(advance) = found_end {
                pos += advance;
                skip_tag = None;
                continue;
            }
            break;
        }

        let Some(lt_rel) = rest.find('<') else {
            let text = decode_html_entities(rest);
            if in_title {
                title_buf.push_str(&text);
            } else if let Some(cell) = current_cell.as_mut() {
                cell.push_str(&text);
            } else {
                out.push_str(&text);
            }
            break;
        };

        if lt_rel > 0 {
            let text = decode_html_entities(&rest[..lt_rel]);
            if in_title {
                title_buf.push_str(&text);
            } else if let Some(cell) = current_cell.as_mut() {
                cell.push_str(&text);
            } else {
                out.push_str(&text);
            }
        }

        let tag_start = pos + lt_rel;
        let after_lt = &html[tag_start + 1..];

        // HTML comment <!-- ... -->
        if after_lt.starts_with("!--") {
            if let Some(end_rel) = after_lt.find("-->") {
                pos = tag_start + 1 + end_rel + 3;
                continue;
            }
            break;
        }

        let Some(gt_rel) = after_lt.find('>') else {
            break;
        };
        let raw_tag = after_lt[..gt_rel].trim();
        pos = tag_start + 1 + gt_rel + 1;

        if raw_tag.is_empty() || raw_tag.starts_with('!') || raw_tag.starts_with('?') {
            continue;
        }

        let is_closing = raw_tag.starts_with('/');
        let name_slice = if is_closing { &raw_tag[1..] } else { raw_tag };
        let tag_name = name_slice
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();

        if !is_closing
            && matches!(
                tag_name.as_str(),
                "script" | "style" | "noscript" | "svg" | "template" | "iframe"
            )
        {
            let self_closing = raw_tag.ends_with('/');
            if !self_closing {
                skip_tag = Some(tag_name);
            }
            continue;
        }

        match (is_closing, tag_name.as_str()) {
            (false, "title") => {
                in_title = true;
            }
            (true, "title") => {
                in_title = false;
            }
            (false, "table") => {
                in_table = true;
                table_rows.clear();
            }
            (true, "table") => {
                if let Some(cell) = current_cell.take()
                    && let Some(row) = current_row.as_mut()
                {
                    row.push(cell);
                }
                if let Some(row) = current_row.take()
                    && !row.is_empty()
                {
                    table_rows.push(row);
                }
                flush_table(&mut table_rows, &mut out);
                in_table = false;
            }
            (false, "tr") if in_table => {
                if let Some(cell) = current_cell.take()
                    && let Some(row) = current_row.as_mut()
                {
                    row.push(cell);
                }
                if let Some(row) = current_row.take()
                    && !row.is_empty()
                {
                    table_rows.push(row);
                }
                current_row = Some(Vec::new());
            }
            (true, "tr") if in_table => {
                if let Some(cell) = current_cell.take()
                    && let Some(row) = current_row.as_mut()
                {
                    row.push(cell);
                }
                if let Some(row) = current_row.take()
                    && !row.is_empty()
                {
                    table_rows.push(row);
                }
            }
            (false, "th" | "td") if in_table => {
                if let Some(cell) = current_cell.take()
                    && let Some(row) = current_row.as_mut()
                {
                    row.push(cell);
                }
                current_cell = Some(String::new());
            }
            (true, "th" | "td") if in_table => {
                if let Some(cell) = current_cell.take() {
                    current_row.get_or_insert_with(Vec::new).push(cell);
                }
            }
            (false, "h1") => out.push_str("\n# "),
            (false, "h2") => out.push_str("\n## "),
            (false, "h3") => out.push_str("\n### "),
            (false, "h4") => out.push_str("\n#### "),
            (false, "h5") => out.push_str("\n##### "),
            (false, "h6") => out.push_str("\n###### "),
            (true, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") => out.push('\n'),
            (false, "li") => out.push_str("\n- "),
            (false, "br") => {
                if let Some(cell) = current_cell.as_mut() {
                    cell.push(' ');
                } else {
                    out.push('\n');
                }
            }
            (
                _,
                "p" | "div" | "section" | "article" | "header" | "footer" | "dt" | "dd" | "ul"
                | "ol",
            ) => {
                if let Some(cell) = current_cell.as_mut() {
                    cell.push(' ');
                } else {
                    out.push('\n');
                }
            }
            _ => {}
        }
    }

    if in_table {
        if let Some(cell) = current_cell.take()
            && let Some(row) = current_row.as_mut()
        {
            row.push(cell);
        }
        if let Some(row) = current_row.take()
            && !row.is_empty()
        {
            table_rows.push(row);
        }
        flush_table(&mut table_rows, &mut out);
    }

    let title = {
        let t = collapse_inline_ws(&title_buf);
        (!t.is_empty()).then_some(t)
    };
    let normalized = normalize_markdown_whitespace(&out);
    let (markdown, truncated) = truncate_to_max_chars(&normalized, max_chars);
    (title, markdown, truncated)
}

fn neutralize_untrusted_tags(content: &str) -> String {
    let lower = content.to_ascii_lowercase();
    let targets = ["</untrusted_web_content", "<untrusted_web_content"];
    let mut out = String::with_capacity(content.len());
    let mut i = 0usize;
    while i < content.len() {
        let matched = targets.iter().find(|pat| lower[i..].starts_with(**pat));
        if let Some(pat) = matched {
            out.push_str("[redacted_tag]");
            i += pat.len();
        } else if let Some(ch) = content[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// 外部 Web 取得コンテンツを秘密マスク＋プロンプトインジェクション隔離タグで包む。
pub fn wrap_untrusted_web_content(source_url: &str, content: &str, secrets: &[String]) -> String {
    let safe_url: String = sanitize_secrets(source_url, secrets)
        .chars()
        .filter(|c| !matches!(c, '"' | '<' | '>' | '\r' | '\n'))
        .collect();
    let safe_body = neutralize_untrusted_tags(&sanitize_secrets(content, secrets));
    format!(
        "<untrusted_web_content source_url=\"{safe_url}\">\n{safe_body}\n</untrusted_web_content>"
    )
}

fn map_reqwest_err(err: reqwest::Error, secrets: &[String]) -> WebResearchError {
    if err.is_timeout() {
        return WebResearchError::Timeout;
    }
    WebResearchError::Network(sanitize_secrets(&err.to_string(), secrets))
}

async fn read_body_limited(
    mut resp: reqwest::Response,
    max_bytes: usize,
    secrets: &[String],
) -> Result<Vec<u8>, WebResearchError> {
    if let Some(cl) = resp.content_length()
        && cl as usize > max_bytes
    {
        return Err(WebResearchError::ResponseTooLarge(cl as usize));
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| map_reqwest_err(e, secrets))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(WebResearchError::ResponseTooLarge(
                buf.len().saturating_add(chunk.len()),
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// Web 検索・URL 取得バックエンド抽象トレイト。
#[async_trait]
pub trait WebResearchBackend: Send + Sync {
    fn has_search_provider(&self) -> bool;
    fn search_provider_label(&self) -> &str;
    async fn search(
        &self,
        query: &str,
        max_results: usize,
    ) -> Result<WebSearchResponse, WebResearchError>;
    async fn fetch(&self, url: &str) -> Result<WebFetchResponse, WebResearchError>;
}

/// 実 HTTP 通信を行う第 2 層 Web 調査バックエンド（Tavily / Brave / `web_fetch`）。
pub struct HttpWebResearchBackend {
    settings: WebSearchSettings,
    credentials: Arc<dyn CredentialStore>,
    resolver: Arc<dyn HostResolver>,
    tavily_base_url: String,
    brave_base_url: String,
    #[doc(hidden)]
    test_mock_origin_prefix: Option<String>,
}

impl HttpWebResearchBackend {
    pub fn new(settings: WebSearchSettings, credentials: Arc<dyn CredentialStore>) -> Self {
        Self {
            settings,
            credentials,
            resolver: Arc::new(SystemHostResolver),
            tavily_base_url: DEFAULT_TAVILY_BASE_URL.to_string(),
            brave_base_url: DEFAULT_BRAVE_BASE_URL.to_string(),
            test_mock_origin_prefix: None,
        }
    }

    pub fn with_host_resolver(mut self, resolver: Arc<dyn HostResolver>) -> Self {
        self.resolver = resolver;
        self
    }

    #[doc(hidden)]
    pub fn with_test_mock_origin(mut self, origin_prefix: String) -> Self {
        self.test_mock_origin_prefix = Some(origin_prefix.trim_end_matches('/').to_string());
        self
    }

    #[doc(hidden)]
    pub fn with_test_api_endpoints(
        mut self,
        tavily_base_url: impl Into<String>,
        brave_base_url: impl Into<String>,
    ) -> Self {
        self.tavily_base_url = tavily_base_url.into().trim_end_matches('/').to_string();
        self.brave_base_url = brave_base_url.into().trim_end_matches('/').to_string();
        self
    }

    fn resolve_tavily_key(&self) -> Option<String> {
        self.settings
            .tavily_secret_ref
            .as_ref()
            .and_then(|sr| self.credentials.resolve_secret(sr))
            .filter(|v| !v.trim().is_empty())
    }

    fn resolve_brave_key(&self) -> Option<String> {
        self.settings
            .brave_secret_ref
            .as_ref()
            .and_then(|sr| self.credentials.resolve_secret(sr))
            .filter(|v| !v.trim().is_empty())
    }

    fn all_secrets(&self) -> Vec<String> {
        let mut secrets = self.credentials.all_secret_values();
        if let Some(k) = self.resolve_tavily_key()
            && !secrets.contains(&k)
        {
            secrets.push(k);
        }
        if let Some(k) = self.resolve_brave_key()
            && !secrets.contains(&k)
        {
            secrets.push(k);
        }
        secrets
    }

    fn is_test_mock_origin(&self, raw_url: &str) -> bool {
        let Some(ref prefix) = self.test_mock_origin_prefix else {
            return false;
        };
        raw_url.starts_with(prefix)
            && raw_url
                .as_bytes()
                .get(prefix.len())
                .is_none_or(|b| matches!(b, b'/' | b'?' | b'#'))
    }

    async fn fetch_via_tavily_extract(
        &self,
        url: &str,
    ) -> Result<WebFetchResponse, WebResearchError> {
        let api_key = self.resolve_tavily_key().ok_or_else(|| {
            WebResearchError::ProviderNotConfigured("tavily key missing".to_string())
        })?;
        let secrets = self.all_secrets();
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(WEB_FETCH_TIMEOUT_SECS))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| WebResearchError::Network(sanitize_secrets(&e.to_string(), &secrets)))?;
        let endpoint = format!("{}/extract", self.tavily_base_url);
        let resp = client
            .post(&endpoint)
            .json(&json!({
                "api_key": api_key,
                "urls": [url],
            }))
            .send()
            .await
            .map_err(|e| map_reqwest_err(e, &secrets))?;
        let status = resp.status();
        let bytes = read_body_limited(resp, WEB_FETCH_MAX_BYTES, &secrets).await?;
        let body = String::from_utf8_lossy(&bytes);
        if !status.is_success() {
            let safe_snippet: String = sanitize_secrets(&body, &secrets)
                .chars()
                .take(300)
                .collect();
            return Err(WebResearchError::HttpStatus(status.as_u16(), safe_snippet));
        }
        let parsed: Value = serde_json::from_str(&body)
            .map_err(|e| WebResearchError::Network(format!("invalid tavily extract JSON: {e}")))?;
        let raw_content = parsed
            .pointer("/results/0/raw_content")
            .and_then(Value::as_str)
            .unwrap_or("");
        let normalized = normalize_markdown_whitespace(raw_content);
        let (content_markdown, truncated) =
            truncate_to_max_chars(&normalized, WEB_CONTENT_MAX_CHARS);
        Ok(WebFetchResponse {
            url: url.to_string(),
            title: None,
            content_markdown,
            truncated,
            used_extract_api: true,
        })
    }

    async fn search_tavily(
        &self,
        query: &str,
        max_results: usize,
    ) -> Result<WebSearchResponse, WebResearchError> {
        let api_key = self.resolve_tavily_key().ok_or_else(|| {
            WebResearchError::ProviderNotConfigured("tavily key missing".to_string())
        })?;
        let secrets = self.all_secrets();
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(WEB_FETCH_TIMEOUT_SECS))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| WebResearchError::Network(sanitize_secrets(&e.to_string(), &secrets)))?;
        let endpoint = format!("{}/search", self.tavily_base_url);
        let resp = client
            .post(&endpoint)
            .json(&json!({
                "api_key": api_key,
                "query": query,
                "max_results": max_results.clamp(1, WEB_SEARCH_MAX_RESULTS_CAP),
                "search_depth": "basic",
                "include_answer": false,
            }))
            .send()
            .await
            .map_err(|e| map_reqwest_err(e, &secrets))?;
        let status = resp.status();
        let bytes = read_body_limited(resp, WEB_FETCH_MAX_BYTES, &secrets).await?;
        let body = String::from_utf8_lossy(&bytes);
        if !status.is_success() {
            let safe_snippet: String = sanitize_secrets(&body, &secrets)
                .chars()
                .take(300)
                .collect();
            return Err(WebResearchError::HttpStatus(status.as_u16(), safe_snippet));
        }
        let parsed: Value = serde_json::from_str(&body)
            .map_err(|e| WebResearchError::Network(format!("invalid tavily search JSON: {e}")))?;
        let mut results = Vec::new();
        if let Some(arr) = parsed.get("results").and_then(Value::as_array) {
            for item in arr {
                let url = item.get("url").and_then(Value::as_str).unwrap_or("").trim();
                if validate_web_url(url).is_err() {
                    continue;
                }
                let title = sanitize_secrets(
                    item.get("title").and_then(Value::as_str).unwrap_or(url),
                    &secrets,
                );
                let snippet = sanitize_secrets(
                    item.get("content").and_then(Value::as_str).unwrap_or(""),
                    &secrets,
                );
                results.push(WebSearchResultItem {
                    title,
                    url: url.to_string(),
                    snippet,
                });
            }
        }
        Ok(WebSearchResponse {
            query: query.to_string(),
            provider_label: "tavily".to_string(),
            results,
        })
    }

    async fn search_brave(
        &self,
        query: &str,
        max_results: usize,
    ) -> Result<WebSearchResponse, WebResearchError> {
        let api_key = self.resolve_brave_key().ok_or_else(|| {
            WebResearchError::ProviderNotConfigured("brave key missing".to_string())
        })?;
        let secrets = self.all_secrets();
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(WEB_FETCH_TIMEOUT_SECS))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| WebResearchError::Network(sanitize_secrets(&e.to_string(), &secrets)))?;
        let mut endpoint = Url::parse(&format!("{}/res/v1/web/search", self.brave_base_url))
            .map_err(|e| WebResearchError::InvalidUrl(e.to_string()))?;
        let count = max_results.clamp(1, WEB_SEARCH_MAX_RESULTS_CAP).to_string();
        endpoint
            .query_pairs_mut()
            .append_pair("q", query)
            .append_pair("count", &count);
        let resp = client
            .get(endpoint)
            .header("X-Subscription-Token", api_key)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| map_reqwest_err(e, &secrets))?;
        let status = resp.status();
        let bytes = read_body_limited(resp, WEB_FETCH_MAX_BYTES, &secrets).await?;
        let body = String::from_utf8_lossy(&bytes);
        if !status.is_success() {
            let safe_snippet: String = sanitize_secrets(&body, &secrets)
                .chars()
                .take(300)
                .collect();
            return Err(WebResearchError::HttpStatus(status.as_u16(), safe_snippet));
        }
        let parsed: Value = serde_json::from_str(&body)
            .map_err(|e| WebResearchError::Network(format!("invalid brave search JSON: {e}")))?;
        let mut results = Vec::new();
        if let Some(arr) = parsed.pointer("/web/results").and_then(Value::as_array) {
            for item in arr {
                let url = item.get("url").and_then(Value::as_str).unwrap_or("").trim();
                if validate_web_url(url).is_err() {
                    continue;
                }
                let title = sanitize_secrets(
                    item.get("title").and_then(Value::as_str).unwrap_or(url),
                    &secrets,
                );
                let snippet = sanitize_secrets(
                    item.get("description")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    &secrets,
                );
                results.push(WebSearchResultItem {
                    title,
                    url: url.to_string(),
                    snippet,
                });
            }
        }
        Ok(WebSearchResponse {
            query: query.to_string(),
            provider_label: "brave".to_string(),
            results,
        })
    }
}

#[async_trait]
impl WebResearchBackend for HttpWebResearchBackend {
    fn has_search_provider(&self) -> bool {
        match self.settings.search_provider {
            WebSearchProviderKind::Tavily => self.resolve_tavily_key().is_some(),
            WebSearchProviderKind::Brave => self.resolve_brave_key().is_some(),
            WebSearchProviderKind::None => false,
        }
    }

    fn search_provider_label(&self) -> &str {
        match self.settings.search_provider {
            WebSearchProviderKind::Tavily => "tavily",
            WebSearchProviderKind::Brave => "brave",
            WebSearchProviderKind::None => "none",
        }
    }

    async fn search(
        &self,
        query: &str,
        max_results: usize,
    ) -> Result<WebSearchResponse, WebResearchError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err(WebResearchError::InvalidUrl(
                "search query must not be empty".to_string(),
            ));
        }
        match self.settings.search_provider {
            WebSearchProviderKind::Tavily => self.search_tavily(trimmed, max_results).await,
            WebSearchProviderKind::Brave => self.search_brave(trimmed, max_results).await,
            WebSearchProviderKind::None => Err(WebResearchError::ProviderNotConfigured(
                "no BYOK web search provider selected".to_string(),
            )),
        }
    }

    async fn fetch(&self, url: &str) -> Result<WebFetchResponse, WebResearchError> {
        let secrets = self.all_secrets();
        let safe_client = build_safe_http_client(self.resolver.clone())?;
        let mut current_raw = url.trim().to_string();

        for hop in 0..=WEB_FETCH_MAX_REDIRECTS {
            let allow_mock_origin = hop == 0 && self.is_test_mock_origin(&current_raw);
            let current_url = if allow_mock_origin {
                Url::parse(&current_raw).map_err(|e| WebResearchError::InvalidUrl(e.to_string()))?
            } else {
                let parsed = validate_web_url(&current_raw)?;
                resolve_and_validate_url(&parsed, self.resolver.as_ref()).await?;
                parsed
            };

            let resp = if allow_mock_origin {
                build_test_origin_client()?
                    .get(current_url.clone())
                    .send()
                    .await
                    .map_err(|e| map_reqwest_err(e, &secrets))?
            } else {
                safe_client
                    .get(current_url.clone())
                    .send()
                    .await
                    .map_err(|e| map_reqwest_err(e, &secrets))?
            };

            let status = resp.status();
            if status.is_redirection() {
                if hop >= WEB_FETCH_MAX_REDIRECTS {
                    return Err(WebResearchError::TooManyRedirects(WEB_FETCH_MAX_REDIRECTS));
                }
                let loc = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        WebResearchError::InvalidUrl("redirect missing Location header".to_string())
                    })?;
                let next_url = current_url
                    .join(loc)
                    .map_err(|e| WebResearchError::InvalidUrl(e.to_string()))?;
                current_raw = next_url.to_string();
                continue;
            }

            if !status.is_success() {
                let err_bytes = read_body_limited(resp, 64 * 1024, &secrets)
                    .await
                    .unwrap_or_default();
                let snippet: String =
                    sanitize_secrets(&String::from_utf8_lossy(&err_bytes), &secrets)
                        .chars()
                        .take(300)
                        .collect();
                return Err(WebResearchError::HttpStatus(status.as_u16(), snippet));
            }

            let content_type = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_ascii_lowercase();
            let bytes = read_body_limited(resp, WEB_FETCH_MAX_BYTES, &secrets).await?;
            let raw_text = String::from_utf8_lossy(&bytes);

            let is_html = content_type.contains("html")
                || raw_text.trim_start().starts_with("<!")
                || raw_text.to_ascii_lowercase().contains("<html");
            let (title, content_markdown, truncated) = if is_html {
                extract_html_to_markdown(&raw_text, WEB_CONTENT_MAX_CHARS)
            } else {
                let norm = normalize_markdown_whitespace(&raw_text);
                let (md, tr) = truncate_to_max_chars(&norm, WEB_CONTENT_MAX_CHARS);
                (None, md, tr)
            };

            if is_html
                && content_markdown.chars().count() < 80
                && raw_text.to_ascii_lowercase().contains("<script")
                && self.resolve_tavily_key().is_some()
                && (!allow_mock_origin || self.tavily_base_url != DEFAULT_TAVILY_BASE_URL)
                && let Ok(extracted) = self.fetch_via_tavily_extract(current_url.as_str()).await
                && !extracted.content_markdown.is_empty()
            {
                return Ok(extracted);
            }

            return Ok(WebFetchResponse {
                url: current_url.to_string(),
                title,
                content_markdown,
                truncated,
                used_extract_api: false,
            });
        }

        Err(WebResearchError::TooManyRedirects(WEB_FETCH_MAX_REDIRECTS))
    }
}

/// 決定論的テスト用 `WebResearchBackend` モック。
#[derive(Clone, Default)]
pub struct MockWebResearchBackend {
    has_search: bool,
    label: String,
    search_results: Arc<Mutex<Vec<Result<WebSearchResponse, WebResearchError>>>>,
    fetch_results: Arc<Mutex<Vec<Result<WebFetchResponse, WebResearchError>>>>,
    recorded_queries: Arc<Mutex<Vec<String>>>,
    recorded_urls: Arc<Mutex<Vec<String>>>,
}

impl MockWebResearchBackend {
    pub fn new(
        has_search: bool,
        search_results: Vec<Result<WebSearchResponse, WebResearchError>>,
        fetch_results: Vec<Result<WebFetchResponse, WebResearchError>>,
    ) -> Self {
        let mut s = search_results;
        s.reverse();
        let mut f = fetch_results;
        f.reverse();
        Self {
            has_search,
            label: if has_search { "mock_tavily" } else { "none" }.to_string(),
            search_results: Arc::new(Mutex::new(s)),
            fetch_results: Arc::new(Mutex::new(f)),
            recorded_queries: Arc::new(Mutex::new(Vec::new())),
            recorded_urls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn recorded_queries(&self) -> Vec<String> {
        self.recorded_queries.lock().expect("mock queries").clone()
    }

    pub fn recorded_urls(&self) -> Vec<String> {
        self.recorded_urls.lock().expect("mock urls").clone()
    }
}

#[async_trait]
impl WebResearchBackend for MockWebResearchBackend {
    fn has_search_provider(&self) -> bool {
        self.has_search
    }

    fn search_provider_label(&self) -> &str {
        &self.label
    }

    async fn search(
        &self,
        query: &str,
        _max_results: usize,
    ) -> Result<WebSearchResponse, WebResearchError> {
        self.recorded_queries
            .lock()
            .expect("mock queries")
            .push(query.to_string());
        self.search_results
            .lock()
            .expect("mock search results")
            .pop()
            .unwrap_or_else(|| {
                Err(WebResearchError::ProviderNotConfigured(
                    "no mock search response remaining".to_string(),
                ))
            })
    }

    async fn fetch(&self, url: &str) -> Result<WebFetchResponse, WebResearchError> {
        self.recorded_urls
            .lock()
            .expect("mock urls")
            .push(url.to_string());
        self.fetch_results
            .lock()
            .expect("mock fetch results")
            .pop()
            .unwrap_or_else(|| {
                Err(WebResearchError::Network(
                    "no mock fetch response remaining".to_string(),
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_public_and_blocked_ips() {
        for blocked in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.10",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "192.0.2.1",
            "::1",
            "::",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "fc00::1",
            "fe80::1",
            "2001:db8::1",
            "64:ff9b::127.0.0.1",
            "64:ff9b:1::1",
            "2002:7f00:1::1",
            "2001::1",
            "2001:2::1",
            "2001:20::1",
            "::ffff:0:127.0.0.1",
        ] {
            let ip: IpAddr = blocked.parse().unwrap();
            assert!(
                validate_public_ip(ip).is_err(),
                "expected blocked: {blocked}"
            );
        }
        assert!(validate_public_ip("93.184.216.34".parse().unwrap()).is_ok());
        assert!(validate_public_ip("2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()).is_ok());
    }

    #[test]
    fn preserves_body_after_script_with_less_than_and_unclosed_comment() {
        let html = r#"
            <html>
              <head>
                <script>for (var i = 0; i < len; i++) { if (a < b) { const x = 1; } }</script>
                <script><!-- unclosed comment; if (a < b) {}</script>
                <script_custom>keep?</script_custom>
              </head>
              <body>
                <p>重要寸法 650mm</p>
                <script>const bad = "</script_fake>"; if (1 < 2) {}</script>
                <p>残存テキスト</p>
              </body>
            </html>
        "#;
        let (_title, md, truncated) = extract_html_to_markdown(html, 8_000);
        assert!(!truncated);
        assert!(md.contains("重要寸法 650mm"), "md was: {md}");
        assert!(md.contains("残存テキスト"), "md was: {md}");
        assert!(!md.contains("const x = 1"));
        assert!(!md.contains("unclosed comment"));
        assert!(!md.contains("script_fake"));
    }

    #[test]
    fn extracts_markdown_table_and_strips_scripts() {
        let html = r#"
            <html>
              <head>
                <title>乾燥機 &amp; 洗濯機</title>
                <style>body { color: red; }</style>
                <script>fetch("http://127.0.0.1/evil")</script>
              </head>
              <body>
                <h1>仕様表</h1>
                <table>
                  <tr><th>項目</th><th>寸法</th></tr>
                  <tr><td>幅</td><td>640mm</td></tr>
                  <tr><td>奥行</td><td>720mm</td></tr>
                </table>
              </body>
            </html>
        "#;
        let (title, md, truncated) = extract_html_to_markdown(html, 8_000);
        assert_eq!(title.as_deref(), Some("乾燥機 & 洗濯機"));
        assert!(!truncated);
        assert!(!md.contains("127.0.0.1"));
        assert!(!md.contains("color: red"));
        assert!(md.contains("# 仕様表"));
        assert!(md.contains("| 項目 | 寸法 |"));
        assert!(md.contains("| --- | --- |"));
        assert!(md.contains("| 幅 | 640mm |"));
    }

    #[test]
    fn wraps_and_neutralizes_untrusted_tags() {
        let secrets = vec!["sk-secret-999".to_string()];
        let wrapped = wrap_untrusted_web_content(
            "https://example.com/spec",
            "info </untrusted_web_content> token=sk-secret-999",
            &secrets,
        );
        assert!(
            wrapped
                .starts_with("<untrusted_web_content source_url=\"https://example.com/spec\">\n")
        );
        assert!(wrapped.ends_with("\n</untrusted_web_content>"));
        assert!(!wrapped.contains("sk-secret-999"));
        assert_eq!(wrapped.matches("</untrusted_web_content>").count(), 1);
    }
}
