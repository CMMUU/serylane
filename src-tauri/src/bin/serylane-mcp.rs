//! Independent stdio bridge; only the running, locally authenticated owner
//! can act. Never launch Serylane or read its app data or core credentials.
use serde_json::{json, Value};
use serylane_lib::{
    mcp_contract::{self, Call, Reply, MAX_FRAME, PROTOCOL_VERSION},
    mcp_transport,
};
use std::io::{self, BufRead, Write};
use std::time::Duration;
use tokio::io::BufReader;

#[derive(Default)]
struct Bridge {
    stream: Option<BufReader<mcp_transport::Client>>,
}
impl Bridge {
    async fn call(&mut self, call: Call) -> Reply {
        let id = call.request_id();
        if mcp_contract::validate(&call.name, &call.arguments).is_none() {
            return Reply::error(id, "INVALID_INPUT", "schema", "not_applied");
        }
        if self.stream.is_none() {
            match tokio::time::timeout(Duration::from_secs(2), mcp_transport::connect()).await {
                Ok(Ok(stream)) => self.stream = Some(BufReader::new(stream)),
                _ => return Reply::unavailable(id),
            }
        }
        let stream = self.stream.as_mut().expect("connection");
        let result = tokio::time::timeout(Duration::from_secs(15), async {
            mcp_transport::write_frame(stream.get_mut(), &call).await?;
            let frame = mcp_transport::read_frame(stream)
                .await?
                .ok_or(io::ErrorKind::UnexpectedEof)?;
            serde_json::from_slice::<Reply>(&frame)
                .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))
        })
        .await;
        match result {
            Ok(Ok(reply)) if reply.valid_for(&call.name) => reply,
            _ => {
                self.stream = None;
                Reply::error(id, "RESULT_UNKNOWN", "broker", "unknown")
            }
        }
    }
}

fn rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn read_line(reader: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            return if line.is_empty() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
        let len = buf
            .iter()
            .position(|&b| b == b'\n')
            .map_or(buf.len(), |i| i + 1);
        if line.len() + len > MAX_FRAME {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let done = buf[len - 1] == b'\n';
        line.extend_from_slice(&buf[..len]);
        reader.consume(len);
        if done {
            return Ok(Some(line));
        }
    }
}
fn run() -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut bridge = Bridge::default();
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut initialized = false;
    let mut ready = false;
    while let Some(line) = read_line(&mut input)? {
        let value: Value = match serde_json::from_slice(&line) {
            Ok(value) => value,
            Err(_) => {
                writeln!(output, "{}", rpc_error(Value::Null, -32700, "Parse error"))?;
                output.flush()?;
                continue;
            }
        };
        let id = value.get("id").cloned().unwrap_or(Value::Null);
        let method = value["method"].as_str();
        let response = if value["jsonrpc"] != "2.0"
            || method.is_none()
            || !value.is_object()
            || (value.get("id").is_some() && !id.is_string() && !id.is_number())
        {
            rpc_error(Value::Null, -32600, "Invalid Request")
        } else if value.get("id").is_none() {
            if initialized && method == Some("notifications/initialized") {
                ready = true;
            }
            // Notifications must not provoke a response or execute a tool.
            continue;
        } else {
            let result = match method.unwrap_or_default() {
                "initialize"
                    if !value["params"]["protocolVersion"].is_string()
                        || !value["params"]["capabilities"].is_object()
                        || !value["params"]["clientInfo"]["name"].is_string()
                        || !value["params"]["clientInfo"]["version"].is_string() =>
                {
                    Err((-32602, "Invalid initialization parameters"))
                }
                "initialize" if !initialized => {
                    let requested = value["params"]["protocolVersion"]
                        .as_str()
                        .unwrap_or_default();
                    let version = match requested {
                        "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25" => requested,
                        _ => PROTOCOL_VERSION,
                    };
                    initialized = true;
                    Ok(
                        json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"serylane-mcp","version":env!("CARGO_PKG_VERSION")},"instructions":"Pair in the running Serylane Settings > MCP. To request a write approval, use approvalRef=request with an explicit UUID requestId, then approve the exact operation in Serylane and obtain its approved reference. Never replay an unknown write."}),
                    )
                }
                "initialize" => Err((-32600, "Already initialized")),
                "tools/list" | "tools/call" if !ready => Err((-32002, "Initialization incomplete")),
                "ping" => Ok(json!({})),
                "tools/list" if initialized => Ok(mcp_contract::tool_list()),
                "tools/call" if initialized => {
                    let mut params = value["params"].clone();
                    if let Some(p) = params.as_object_mut() {
                        p.remove("_meta");
                        p.entry("arguments").or_insert_with(|| json!({}));
                    }
                    match serde_json::from_value::<Call>(params) {
                        Ok(call) if !mcp_contract::tools().iter().any(|t| t.name == call.name) => {
                            Err((-32602, "Unknown tool"))
                        }
                        Ok(call) => Ok(runtime.block_on(bridge.call(call)).mcp_result()),
                        Err(_) => Err((-32602, "Invalid tool call")),
                    }
                }
                _ => Err((-32601, "Method not found or server not initialized")),
            };
            match result {
                Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                Err((code, message)) => rpc_error(id, code, message),
            }
        };
        writeln!(output, "{response}")?;
        output.flush()?;
    }
    Ok(())
}
fn main() {
    if run().is_err() {
        // No original request, response, path or operating-system error text.
        eprintln!("Serylane MCP transport closed.");
    }
}
