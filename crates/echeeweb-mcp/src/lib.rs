//! MCP tools on the explicitly enabled stdio transport.

use std::io::{self, BufRead, Read, Write};

use base64::{Engine, engine::general_purpose::STANDARD};
use echeeweb_engine::Browser;
use serde_json::{Value, json};

const REVISION: &str = "2025-11-25";
const MAX_REQUEST: u64 = 256 * 1024;

pub async fn serve(allow_script: bool) -> Result<(), String> {
    let mut browser = Browser::new(tokio::runtime::Handle::current(), allow_script)?;
    let context = browser.create().await?;
    let mut state = State::Waiting;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let mut line = Vec::new();
        let count = (&mut input)
            .take(MAX_REQUEST + 1)
            .read_until(b'\n', &mut line)
            .map_err(|error| error.to_string())?;
        if count == 0 {
            return Ok(());
        }
        if count as u64 > MAX_REQUEST {
            return Err("MCP request exceeds 256 KiB".into());
        }
        let request = serde_json::from_slice::<Value>(&line);
        let reply = match request {
            Err(_) => error(Value::Null, -32700, "Parse error"),
            Ok(message) => {
                let id = message.get("id");
                let method = message["method"].as_str();
                if message["jsonrpc"] != "2.0" || method.is_none() {
                    error(
                        id.cloned().unwrap_or(Value::Null),
                        -32600,
                        "Invalid request",
                    )
                } else if let Some(id) = id.filter(|id| id.is_number() || id.is_string()) {
                    let result = match (method, &state) {
                        (Some("initialize"), State::Waiting) => {
                            state = State::Initializing;
                            Ok(json!({
                                "protocolVersion":REVISION,
                                "capabilities":{"tools":{}},
                                "serverInfo":{"name":"echeeweb","version":env!("CARGO_PKG_VERSION")}
                            }))
                        }
                        (Some("ping"), _) => Ok(json!({})),
                        (Some("tools/list"), State::Ready) => {
                            Ok(json!({"tools":tools(allow_script)}))
                        }
                        (Some("tools/call"), State::Ready) => {
                            let params = &message["params"];
                            match params["name"].as_str() {
                                Some(name)
                                    if tools(allow_script)
                                        .iter()
                                        .any(|tool| tool["name"] == name) =>
                                {
                                    let result =
                                        call(&mut browser, context, name, &params["arguments"])
                                            .await;
                                    Ok(match result {
                                        Ok(content) => json!({"content":[content],"isError":false}),
                                        Err(message) => {
                                            json!({"content":[{"type":"text","text":message}],"isError":true})
                                        }
                                    })
                                }
                                _ => Err((-32602, "Unknown tool")),
                            }
                        }
                        _ => Err((-32601, "Method unavailable")),
                    };
                    match result {
                        Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                        Err((code, message)) => error(id.clone(), code, message),
                    }
                } else {
                    if method == Some("notifications/initialized")
                        && matches!(state, State::Initializing)
                    {
                        state = State::Ready;
                    }
                    continue;
                }
            }
        };
        serde_json::to_writer(&mut output, &reply).map_err(|error| error.to_string())?;
        writeln!(output)
            .and_then(|_| output.flush())
            .map_err(|error| error.to_string())?;
    }
}

enum State {
    Waiting,
    Initializing,
    Ready,
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn tools(allow_script: bool) -> Vec<Value> {
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({"name":name,"description":description,"inputSchema":{
            "type":"object","properties":properties,"required":required,"additionalProperties":false
        }})
    };
    let mut result = vec![
        tool(
            "navigate",
            "Open an HTTP or HTTPS page.",
            json!({"url":{"type":"string"}}),
            &["url"],
        ),
        tool(
            "snapshot",
            "Read the current document as HTML.",
            json!({}),
            &[],
        ),
        tool("screenshot", "Capture the viewport as PNG.", json!({}), &[]),
        tool(
            "click",
            "Click in viewport CSS pixels.",
            json!({"x":{"type":"number"},"y":{"type":"number"}}),
            &["x", "y"],
        ),
        tool(
            "type",
            "Type into the focused control.",
            json!({"text":{"type":"string","maxLength":256}}),
            &["text"],
        ),
        tool("back", "Load the previous history entry.", json!({}), &[]),
    ];
    if allow_script {
        result.push(tool(
            "evaluate",
            "Evaluate JavaScript in the page.",
            json!({"expression":{"type":"string"}}),
            &["expression"],
        ));
    }
    result
}

async fn call(browser: &mut Browser, id: u32, name: &str, args: &Value) -> Result<Value, String> {
    let string = |name: &str| {
        args[name]
            .as_str()
            .ok_or_else(|| format!("Expected a string for {name}"))
    };
    let coordinate = |name: &str| {
        args[name]
            .as_f64()
            .filter(|value| (0.0..=4096.0).contains(value))
            .map(|value| value as f32)
            .ok_or_else(|| format!("Invalid {name} coordinate"))
    };
    let text = match name {
        "navigate" => browser.navigate(id, string("url")?).await?,
        "snapshot" => browser.snapshot(id)?,
        "screenshot" => {
            let png = browser.screenshot(id)?;
            return Ok(json!({"type":"image","data":STANDARD.encode(png),"mimeType":"image/png"}));
        }
        "click" => {
            browser
                .click(id, coordinate("x")?, coordinate("y")?)
                .await?;
            "Click complete".into()
        }
        "type" => {
            let text = string("text")?;
            if text.chars().count() > 256 {
                return Err("Text exceeds 256 characters".into());
            }
            for ch in text.chars() {
                browser.key(id, ch.encode_utf8(&mut [0u8; 4]))?;
            }
            "Typing complete".into()
        }
        "back" => browser.back(id).await?,
        "evaluate" => format!("{:?}", browser.evaluate(id, string("expression")?)?),
        _ => return Err("Unknown tool".into()),
    };
    Ok(json!({"type":"text","text":text}))
}
