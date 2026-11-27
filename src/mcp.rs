//! MCP servers as tool sources, over Streamable HTTP.
//!
//! An MCP tool runs entirely on the service thread: the loop calls the
//! server itself, with no round trip to CFML. The connection is opened on
//! the first run that needs it (on the service thread, where rmcp's own
//! tasks then live) and kept for the life of the agent, so a second run
//! reuses it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::ServiceExt;
use serde_json::Value as Json;

use crate::agent::{RemoteTools, ToolOutcome};
use crate::backend::BoxFut;
use crate::types::{AiError, ErrorKind, ToolSpec};

const DEFAULT_MCP_TIMEOUT_MS: u64 = 60_000;

pub struct McpServer {
    inner: Arc<Inner>,
}

struct Inner {
    url: String,
    headers: Vec<(String, String)>,
    prefix: Option<String>,
    timeout: Duration,
    session: tokio::sync::OnceCell<Session>,
}

struct Session {
    conn: rig_rmcp::McpConnection,
    specs: Vec<ToolSpec>,
    /// The name the model sees, to the name the server knows.
    names: HashMap<String, String>,
}

impl McpServer {
    pub fn new(
        url: String,
        headers: Vec<(String, String)>,
        prefix: Option<String>,
        timeout_ms: Option<u64>,
    ) -> Result<McpServer, AiError> {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(AiError::config(format!(
                "mcp() takes an http(s) URL of a Streamable HTTP server, got [{url}]"
            )));
        }
        Ok(McpServer {
            inner: Arc::new(Inner {
                url,
                headers,
                prefix,
                timeout: Duration::from_millis(timeout_ms.unwrap_or(DEFAULT_MCP_TIMEOUT_MS).max(1)),
                session: tokio::sync::OnceCell::new(),
            }),
        })
    }

    pub fn url(&self) -> &str {
        &self.inner.url
    }
}

fn mcp_err(url: &str, what: &str, e: impl std::fmt::Display) -> AiError {
    AiError::new(
        ErrorKind::Connection,
        format!("MCP server {url}: {what}: {e}"),
    )
}

async fn connect(inner: &Inner) -> Result<Session, AiError> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    // Headers ride on the client, not rmcp's custom-header list, which
    // refuses the reserved names (Authorization among them).
    let mut map = reqwest::header::HeaderMap::new();
    for (k, v) in &inner.headers {
        let name = reqwest::header::HeaderName::from_bytes(k.as_bytes())
            .map_err(|_| AiError::config(format!("[{k}] is not a valid HTTP header name")))?;
        let value = reqwest::header::HeaderValue::from_str(v)
            .map_err(|_| AiError::config(format!("the value of header [{k}] is not valid")))?;
        map.insert(name, value);
    }
    let client = reqwest::Client::builder()
        .default_headers(map)
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| AiError::config(format!("could not build the MCP HTTP client: {e}")))?;
    let transport = StreamableHttpClientTransport::with_client(
        client,
        StreamableHttpClientTransportConfig::with_uri(inner.url.as_str()),
    );
    let service = tokio::time::timeout(
        inner.timeout,
        rig_rmcp::client_config("rustcfml-rig", env!("CARGO_PKG_VERSION")).serve(transport),
    )
    .await
    .map_err(|_| {
        AiError::new(
            ErrorKind::Timeout,
            format!("MCP server {}: the handshake timed out", inner.url),
        )
    })?
    .map_err(|e| mcp_err(&inner.url, "could not connect", e))?;
    let conn = rig_rmcp::McpConnection::new(service);
    let tools = conn
        .tools()
        .await
        .map_err(|e| mcp_err(&inner.url, "could not list tools", e))?;
    let mut specs = Vec::new();
    let mut names = HashMap::new();
    for t in tools {
        let d = t.definition();
        let exposed = match &inner.prefix {
            Some(p) => format!("{p}{}", d.name),
            None => d.name.to_string(),
        };
        names.insert(exposed.clone(), d.name.to_string());
        specs.push(ToolSpec {
            name: exposed,
            description: d.description.as_deref().unwrap_or_default().to_string(),
            parameters: Json::Object((*d.input_schema).clone()),
        });
    }
    Ok(Session { conn, specs, names })
}

impl RemoteTools for McpServer {
    fn prepare(&self) -> BoxFut<()> {
        let inner = self.inner.clone();
        Box::pin(async move {
            inner.session.get_or_try_init(|| connect(&inner)).await?;
            Ok(())
        })
    }

    fn specs(&self) -> Vec<ToolSpec> {
        self.inner
            .session
            .get()
            .map(|s| s.specs.clone())
            .unwrap_or_default()
    }

    fn call(&self, name: &str, args: Json) -> BoxFut<ToolOutcome> {
        let inner = self.inner.clone();
        let name = name.to_string();
        Box::pin(async move {
            let session = inner.session.get_or_try_init(|| connect(&inner)).await?;
            let server_name = session.names.get(&name).cloned().unwrap_or(name.clone());
            let mut params = rmcp::model::CallToolRequestParams::new(server_name);
            params.arguments = args.as_object().cloned();
            let started = Instant::now();
            let result = tokio::time::timeout(inner.timeout, session.conn.peer().call_tool(params))
                .await
                .map_err(|_| {
                    AiError::new(ErrorKind::Timeout, format!("MCP tool [{name}] timed out"))
                })?
                .map_err(|e| mcp_err(&inner.url, &format!("tool [{name}] failed"), e))?;
            let text: Vec<String> = result
                .content
                .iter()
                .map(|c| match c.as_text() {
                    Some(t) => t.text.clone(),
                    None => serde_json::to_string(c).unwrap_or_default(),
                })
                .collect();
            let value = result
                .structured_content
                .clone()
                .unwrap_or_else(|| Json::String(text.join("\n")));
            Ok(ToolOutcome {
                content: text.join("\n"),
                value,
                is_error: result.is_error.unwrap_or(false),
                ms: started.elapsed().as_millis() as u64,
            })
        })
    }
}
