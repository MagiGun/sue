//! One MCP request per line. Legacy clients negotiate once at startup.
//! Since 2026-07-28 a request can instead carry its own protocol metadata.

use std::io::{self, BufRead, Read, Write};

use serde_json::{Value, json};

const MAX_FRAME: usize = 8 * 1024 * 1024;
const MODERN: &str = "2026-07-28";
const BATCH: &str = "2025-03-26";
const VERSIONS: [&str; 5] = [MODERN, "2025-11-25", "2025-06-18", BATCH, "2024-11-05"];
const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const CLIENT: &str = "io.modelcontextprotocol/clientInfo";

pub(super) trait Service {
    fn tools(&self) -> Vec<Value>;
    /// The service validates each tool's arguments. An execution error
    /// goes back to the caller as text in the tool's result.
    fn call(&mut self, name: &str, args: &Value) -> Result<Vec<Value>, String>;
}

pub(super) fn serve(
    mut reader: impl BufRead,
    writer: impl Write,
    service: &mut impl Service,
) -> io::Result<()> {
    let mut out = io::BufWriter::new(writer);
    let mut legacy = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        // Allow a CRLF after a full frame. Never collect an unbounded
        // line, even when the sender never sends a newline.
        let mut frame = reader.by_ref().take((MAX_FRAME + 2) as u64);
        if frame.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        let ended = line.ends_with(b"\n");
        if ended {
            line.pop();
            if line.ends_with(b"\r") {
                line.pop();
            }
        }
        let reply = if line.len() > MAX_FRAME {
            if !ended {
                reader.skip_until(b'\n')?;
            }
            failure(&Value::Null, -32600, "Request exceeds 8 MiB")
        } else {
            match serde_json::from_slice::<Value>(&line) {
                Err(_) => failure(&Value::Null, -32700, "Parse error"),
                Ok(Value::Array(batch)) if legacy == Some(BATCH) && !batch.is_empty() => {
                    write_batch(&mut out, batch, service)?;
                    continue;
                }
                Ok(request) => {
                    let Some(reply) = respond(&request, &mut legacy, false, service) else {
                        continue;
                    };
                    reply
                }
            }
        };
        serde_json::to_writer(&mut out, &reply)?;
        out.write_all(b"\n")?;
        out.flush()?;
    }
}

// Only 2025-03-26 accepts batches. Stream one reply at a time so a
// batch of image calls never holds all its output images in memory.
fn write_batch(
    out: &mut impl Write,
    batch: Vec<Value>,
    service: &mut impl Service,
) -> io::Result<()> {
    let mut any = false;
    let mut legacy = Some(BATCH);
    for item in batch {
        if let Some(reply) = respond(&item, &mut legacy, true, service) {
            out.write_all(if any { b"," } else { b"[" })?;
            serde_json::to_writer(&mut *out, &reply)?;
            any = true;
        }
    }
    if any {
        out.write_all(b"]\n")?;
        out.flush()?;
    }
    Ok(())
}

fn error(code: i32, message: &str) -> Value {
    json!({"code":code, "message":message})
}

fn failure(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "error":error(code, message)})
}

fn respond(
    request: &Value,
    legacy: &mut Option<&'static str>,
    batch: bool,
    service: &mut impl Service,
) -> Option<Value> {
    let id = request.get("id");
    if id.is_some_and(|v| !(v.is_string() || v.is_i64() || v.is_u64())) {
        return Some(failure(&Value::Null, -32600, "Invalid request id"));
    }
    let method = request.get("method").and_then(Value::as_str);
    if request.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || method.is_none()
        || request.get("error").is_some()
        || request.get("result").is_some()
    {
        return Some(failure(
            id.unwrap_or(&Value::Null),
            -32600,
            "Invalid request",
        ));
    }
    // No server-initiated requests or subscriptions. Ignore notifications
    // without ever dispatching a tool call that has no request id.
    let id = id?;
    let params = request.get("params").unwrap_or(&Value::Null);
    let mut reply = json!({"jsonrpc":"2.0", "id":id});
    let result = if request.get("params").is_some() && !params.is_object() {
        Err(error(-32602, "Expected a params object"))
    } else {
        dispatch(method?, params, legacy, batch, service)
    };
    match result {
        Ok(value) => reply["result"] = value,
        Err(err) => reply["error"] = err,
    }
    Some(reply)
}

fn server_info() -> Value {
    json!({"name":"sue", "version":sue_core::SUE_VERSION})
}

fn implementation(value: &Value) -> bool {
    value["name"].is_string() && value["version"].is_string()
}

fn check_metadata(meta: &Value) -> Result<(), Value> {
    let Some(version) = meta[VERSION].as_str() else {
        return Err(error(
            -32602,
            "Missing or invalid protocolVersion in params._meta",
        ));
    };
    if version != MODERN {
        let mut err = error(-32022, "Unsupported protocol version");
        err["data"] = json!({"requested":version, "supported":VERSIONS});
        return Err(err);
    }
    if !meta[CAPABILITIES].is_object() || meta.get(CLIENT).is_some_and(|v| !implementation(v)) {
        return Err(error(-32602, "Invalid client metadata in params._meta"));
    }
    Ok(())
}

fn dispatch(
    method: &str,
    params: &Value,
    legacy: &mut Option<&'static str>,
    batch: bool,
    service: &mut impl Service,
) -> Result<Value, Value> {
    let meta = &params["_meta"];
    if params.get("_meta").is_some() && !meta.is_object() {
        return Err(error(-32602, "Expected a _meta object"));
    }
    if meta
        .get("progressToken")
        .is_some_and(|p| !p.is_number() && !p.is_string())
    {
        return Err(error(-32602, "Invalid progress token"));
    }
    let modern = method == "server/discover"
        || [VERSION, CAPABILITIES, CLIENT]
            .iter()
            .any(|key| meta.get(*key).is_some())
        || (legacy.is_none() && matches!(method, "tools/list" | "tools/call"));
    if batch && (modern || method == "initialize") {
        return Err(error(-32600, "Request cannot be batched"));
    }
    if modern {
        check_metadata(meta)?;
    }

    let mut result = match method {
        "initialize" if !modern => {
            let Some(requested) = params["protocolVersion"].as_str() else {
                return Err(error(-32602, "Expected a protocolVersion string"));
            };
            if !params["capabilities"].is_object() || !implementation(&params["clientInfo"]) {
                return Err(error(-32602, "Invalid clientInfo or capabilities"));
            }
            let version = VERSIONS[1..]
                .iter()
                .copied()
                .find(|&v| v == requested)
                .unwrap_or(VERSIONS[1]);
            *legacy = Some(version);
            json!({"protocolVersion":version, "capabilities":{"tools":{}}, "serverInfo":server_info()})
        }
        "ping" if !modern => json!({}),
        "server/discover" => json!({"supportedVersions":VERSIONS, "capabilities":{"tools":{}}}),
        "tools/list" => {
            if params.get("cursor").is_some() {
                return Err(error(-32602, "Unknown tools cursor"));
            }
            let mut list = json!({});
            list["tools"] = Value::Array(service.tools());
            list
        }
        "tools/call" => call(params, service)?,
        _ => return Err(error(-32601, "Method not found")),
    };
    if modern {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({"io.modelcontextprotocol/serverInfo":server_info()});
        if matches!(method, "server/discover" | "tools/list") {
            result["ttlMs"] = json!(0);
            result["cacheScope"] = json!("private");
        }
    }
    Ok(result)
}

fn call(params: &Value, service: &mut impl Service) -> Result<Value, Value> {
    let Some(name) = params["name"].as_str() else {
        return Err(error(-32602, "Expected a tool name"));
    };
    let empty = json!({});
    let args = params.get("arguments").unwrap_or(&empty);
    if !args.is_object() {
        return Err(error(-32602, "Expected a tool arguments object"));
    }
    if !service.tools().iter().any(|tool| tool["name"] == name) {
        return Err(error(-32602, "Unknown tool"));
    }
    match service.call(name, args) {
        Ok(blocks) => {
            let mut result = json!({"isError":false});
            result["content"] = Value::Array(blocks);
            Ok(result)
        }
        Err(text) => Ok(json!({"isError":true, "content":[{"type":"text","text":text}]})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Stub(Vec<Value>);

    impl Service for Stub {
        fn tools(&self) -> Vec<Value> {
            vec![json!({"name":"draw", "inputSchema":{"type":"object"}})]
        }

        fn call(&mut self, name: &str, args: &Value) -> Result<Vec<Value>, String> {
            assert_eq!(name, "draw");
            self.0.push(args.clone());
            if args["fail"].as_bool().unwrap_or(false) {
                return Err("Layer locked".to_owned());
            }
            Ok(vec![json!({"type":"text","text":"one\ntwo"})])
        }
    }

    fn run(bytes: &[u8]) -> (Vec<Value>, Stub) {
        let mut service = Stub::default();
        let mut output = Vec::new();
        serve(bytes, &mut output, &mut service).unwrap();
        let replies = std::str::from_utf8(&output)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        (replies, service)
    }

    fn exchange(messages: &[Value]) -> (Vec<Value>, Stub) {
        let lines = messages
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        run(lines.as_bytes())
    }

    fn initialize(version: &str) -> Value {
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":version, "capabilities":{}, "clientInfo":{"name":"test","version":"1"}
        }})
    }

    fn request(id: i32, method: &str) -> Value {
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":{"_meta":{
            "io.modelcontextprotocol/protocolVersion":MODERN,
            "io.modelcontextprotocol/clientCapabilities":{}
        }}})
    }

    #[test]
    fn legacy_versions_and_fallback_keep_their_wire_format() {
        for version in VERSIONS[1..].iter().copied().chain(["unknown"]) {
            let (replies, service) = exchange(&[
                initialize(version),
                json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
                json!({"jsonrpc":"2.0","method":"ping","id":-2}),
                json!({"jsonrpc":"2.0","method":"tools/list","id":3}),
                json!({"jsonrpc":"2.0","method":"tools/call","id":"draw-1","params":{"name":"draw"}}),
            ]);
            let agreed = if version == "unknown" {
                "2025-11-25"
            } else {
                version
            };
            assert_eq!(replies.len(), 4);
            assert_eq!(replies[0]["result"]["protocolVersion"], agreed);
            assert_eq!(replies[0]["result"]["serverInfo"]["name"], "sue");
            assert_eq!(replies[1], json!({"jsonrpc":"2.0","id":-2,"result":{}}));
            assert_eq!(replies[2]["result"]["tools"][0]["name"], "draw");
            assert_eq!(replies[3]["id"], "draw-1");
            assert_eq!(replies[3]["result"]["content"][0]["text"], "one\ntwo");
            assert!(
                replies
                    .iter()
                    .all(|v| v["result"].get("resultType").is_none())
            );
            assert_eq!(service.0, [json!({})]);
        }
    }

    #[test]
    fn modern_requests_are_independent_and_report_tool_failures_as_results() {
        let mut call = request(1, "tools/call");
        call["params"]["name"] = json!("draw");
        let mut failed = request(4, "tools/call");
        failed["params"]["name"] = json!("draw");
        failed["params"]["arguments"] = json!({"fail":true});
        let (replies, service) = exchange(&[
            call,
            request(2, "server/discover"),
            request(3, "tools/list"),
            failed,
        ]);
        assert_eq!(service.0, [json!({}), json!({"fail":true})]);
        for reply in &replies {
            assert_eq!(reply["result"]["resultType"], "complete");
            assert_eq!(
                reply["result"]["_meta"]["io.modelcontextprotocol/serverInfo"],
                server_info()
            );
        }
        for index in [1, 2] {
            assert_eq!(replies[index]["result"]["ttlMs"], 0);
            assert_eq!(replies[index]["result"]["cacheScope"], "private");
        }
        assert_eq!(replies[0]["result"]["isError"], false);
        assert_eq!(replies[1]["result"]["supportedVersions"][0], MODERN);
        assert_eq!(replies[1]["result"]["capabilities"]["tools"], json!({}));
        assert_eq!(replies[3]["result"]["isError"], true);
        assert_eq!(replies[3]["result"]["content"][0]["text"], "Layer locked");
    }

    #[test]
    fn malformed_calls_and_notifications_never_invoke_the_tool() {
        let mut future = request(1, "server/discover");
        future["params"]["_meta"][VERSION] = json!("2099-01-01");
        let (replies, service) = exchange(&[
            future,
            json!({"jsonrpc":"2.0","id":2,"method":"server/discover","params":{
                "_meta":{"io.modelcontextprotocol/protocolVersion":MODERN}
            }}),
            request(3, "ping"),
            json!({"jsonrpc":"2.0","id":4,"method":"initialize","params":{}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/list"}),
            initialize("2025-11-25"),
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}),
            json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"draw"}}),
            json!({"jsonrpc":"2.0","id":null,"method":"tools/call","params":{"name":"draw"}}),
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"draw","arguments":[]}}),
            json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"missing"}}),
            json!({"jsonrpc":"2.0","id":9,"method":"tools/list","params":{"cursor":"stale"}}),
        ]);
        assert!(service.0.is_empty());
        assert_eq!(replies[0]["error"]["data"]["requested"], "2099-01-01");
        assert_eq!(replies[0]["error"]["data"]["supported"][0], MODERN);
        let codes: Vec<_> = replies
            .iter()
            .map(|r| r["error"]["code"].as_i64().unwrap_or(0))
            .collect();
        assert_eq!(
            codes,
            [
                -32022, -32602, -32601, -32602, -32602, 0, -32600, -32602, -32602, -32602
            ]
        );
    }

    #[test]
    fn only_march_2025_accepts_batches_and_notifications_stay_silent() {
        let note = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        let batch = json!([note, {"jsonrpc":"2.0","id":2,"method":"ping"}]);
        let (replies, _) = exchange(&[batch.clone(), initialize(BATCH), json!([note]), batch]);
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["error"]["code"], -32600);
        assert_eq!(replies[2], json!([{"jsonrpc":"2.0","id":2,"result":{}}]));
    }

    #[test]
    fn invalid_utf8_and_oversize_input_do_not_swallow_the_next_line() {
        let ping = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        let mut input = vec![0xff, b'\n'];
        input.resize(2 + MAX_FRAME + 3, b' ');
        input.extend_from_slice(ping);
        input.extend_from_slice(b"\r\n");
        input.extend_from_slice(ping);
        let (replies, _) = run(&input);
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["error"]["code"], -32700);
        assert_eq!(replies[1]["error"]["code"], -32600);
        assert_eq!(replies[2]["result"], json!({}));
        input.clear();
        input.extend_from_slice(ping);
        input.resize(MAX_FRAME, b' ');
        input.extend_from_slice(b"\r\n");
        let (replies, _) = run(&input);
        assert_eq!(replies, [json!({"jsonrpc":"2.0","id":1,"result":{}})]);
    }
}
