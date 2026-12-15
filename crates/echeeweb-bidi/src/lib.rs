//! Opt-in WebDriver BiDi subset on an authenticated loopback WebSocket.

use std::{collections::BTreeSet, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use echeeweb_engine::{Browser, ScriptValue};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{
    net::{TcpListener, TcpStream},
    time::timeout,
};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async_with_config,
    tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request, Response},
        protocol::WebSocketConfig,
    },
};

const IO_TIMEOUT: Duration = Duration::from_secs(5);

pub async fn serve(port: u16) -> Result<(), String> {
    let mut token = [0u8; 32];
    getrandom::fill(&mut token).map_err(|error| error.to_string())?;
    let token = token
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|error| error.to_string())?;
    let address = listener.local_addr().map_err(|error| error.to_string())?;
    let path = format!("/bidi/{token}");
    eprintln!("ws://{address}{path}");
    loop {
        let (stream, _) = listener.accept().await.map_err(|error| error.to_string())?;
        let path = path.as_str();
        let handshake = move |request: &Request, response: Response| {
            if !request.headers().contains_key("origin")
                && request.uri().path() == path
                && request.uri().query().is_none()
            {
                Ok(response)
            } else {
                let mut error = ErrorResponse::new(Some("Forbidden".to_owned()));
                *error.status_mut() = 403.try_into().expect("HTTP status");
                Err(error)
            }
        };
        let config = WebSocketConfig::default()
            .max_message_size(Some(256 * 1024))
            .max_frame_size(Some(256 * 1024))
            .max_write_buffer_size(128 * 1024 * 1024);
        if let Ok(Ok(connection)) = timeout(
            IO_TIMEOUT,
            accept_hdr_async_with_config(stream, handshake, Some(config)),
        )
        .await
            && let Err(error) = Connection::run(connection).await
        {
            eprintln!("BiDi connection: {error}");
        }
    }
}

#[derive(Default)]
struct Connection {
    browser: Option<Browser>,
    events: BTreeSet<String>,
    sequence: u64,
}

impl Connection {
    async fn run(mut socket: WebSocketStream<TcpStream>) -> Result<(), String> {
        let mut state = Self::default();
        while let Some(message) = socket.next().await {
            let message = message.map_err(|error| error.to_string())?;
            if message.is_close() {
                return Ok(());
            }
            let Message::Text(text) = message else {
                continue;
            };
            let request: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let mut events = Vec::new();
            let id = request["id"].as_u64();
            let result = if id.is_some() && request["params"].is_object() {
                state.command(&request, &mut events).await
            } else {
                Err(("invalid argument", "Expected id, method and params".into()))
            };
            let reply = match result {
                Ok(result) => json!({"type":"success","id":id,"result":result}),
                Err((code, message)) => {
                    json!({"type":"error","id":id,"error":code,"message":message})
                }
            };
            for item in std::iter::once(reply).chain(events) {
                timeout(
                    IO_TIMEOUT,
                    socket.send(Message::Text(item.to_string().into())),
                )
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    async fn command(
        &mut self,
        request: &Value,
        events: &mut Vec<Value>,
    ) -> Result<Value, (&'static str, String)> {
        let params = &request["params"];
        let method = request["method"]
            .as_str()
            .ok_or(("invalid argument", "Missing method".into()))?;
        match method {
            "session.status" => {
                return Ok(json!({"ready":self.browser.is_none(),"message":"ECHeeweb"}));
            }
            "session.new" => {
                if self.browser.is_some() {
                    return Err(("session not created", "A session already exists".into()));
                }
                let capabilities = &params["capabilities"];
                let insecure = |value: &Value| value["acceptInsecureCerts"].as_bool() == Some(true);
                if insecure(&capabilities["alwaysMatch"])
                    || capabilities["firstMatch"]
                        .as_array()
                        .is_some_and(|entries| entries.iter().any(insecure))
                {
                    return Err((
                        "session not created",
                        "Certificate validation is required".into(),
                    ));
                }
                self.browser =
                    Some(Browser::new(tokio::runtime::Handle::current(), true).map_err(unknown)?);
                return Ok(json!({"sessionId":"1","capabilities":{
                    "browserName":"echeeweb","browserVersion":env!("CARGO_PKG_VERSION"),
                    "platformName":std::env::consts::OS,"acceptInsecureCerts":false,
                    "setWindowRect":false,"userAgent":"ECHeeweb"
                }}));
            }
            _ => {}
        }
        let browser = self
            .browser
            .as_mut()
            .ok_or(("invalid session id", "Start a session first".into()))?;
        match method {
            "session.end" => {
                self.browser = None;
                self.events.clear();
            }
            "session.subscribe" => {
                let names = params["events"]
                    .as_array()
                    .ok_or(("invalid argument", "Missing events".into()))?;
                if params.get("contexts").is_some()
                    || names.iter().any(|name| {
                        !matches!(
                            name.as_str(),
                            Some(
                                "browsingContext.load"
                                    | "browsingContext.domContentLoaded"
                                    | "browsingContext"
                            )
                        )
                    })
                {
                    return Err((
                        "unsupported operation",
                        "Only global load event subscriptions are supported".into(),
                    ));
                }
                self.events
                    .extend(names.iter().filter_map(Value::as_str).map(str::to_owned));
                return Ok(json!({"subscription":"1"}));
            }
            "browsingContext.create" => {
                if !matches!(params["type"].as_str(), Some("tab" | "window")) {
                    return Err(("invalid argument", "Expected a tab or window".into()));
                }
                return Ok(json!({"context":browser.create().await.map_err(unknown)?.to_string()}));
            }
            #[cfg(feature = "compat-fixtures")]
            "browsingContext.traverseHistory" => {
                if params["delta"].as_i64() != Some(-1) {
                    return Err((
                        "unsupported operation",
                        "Only one Back step is supported".into(),
                    ));
                }
                browser
                    .back(context_id(&params["context"])?)
                    .await
                    .map_err(unknown)?;
            }
            "browsingContext.getTree" => {
                let root = params.get("root").map(context_id).transpose()?;
                let contexts: Vec<_> = browser.contexts()
                    .filter(|context| root.is_none_or(|root| root == context.id))
                    .map(|context| json!({
                        "context":context.id.to_string(),"url":context.url,"children":[],
                        "parent":null,"userContext":"default","originalOpener":null,"clientWindow":"1"
                    })).collect();
                if root.is_some() && contexts.is_empty() {
                    return Err(("no such frame", "No such context".into()));
                }
                return Ok(json!({"contexts":contexts}));
            }
            "browsingContext.close" => browser
                .close(context_id(&params["context"])?)
                .map_err(unknown)?,
            "browsingContext.setViewport" => {
                let id = context_id(&params["context"])?;
                let width = dimension(&params["viewport"]["width"])?;
                let height = dimension(&params["viewport"]["height"])?;
                if params
                    .get("devicePixelRatio")
                    .is_some_and(|ratio| !ratio.is_null() && ratio.as_f64() != Some(1.0))
                {
                    return Err(("unsupported operation", "Only scale 1 is supported".into()));
                }
                browser.resize(id, width, height).map_err(unknown)?;
            }
            "browsingContext.navigate" | "browsingContext.reload" => {
                let id = context_id(&params["context"])?;
                let url = if method.ends_with(".reload") {
                    browser.reload(id).await.map_err(unknown)?
                } else {
                    browser
                        .navigate(id, string(&params["url"])?)
                        .await
                        .map_err(unknown)?
                };
                self.sequence += 1;
                let navigation = self.sequence.to_string();
                let timestamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                for event in ["browsingContext.domContentLoaded", "browsingContext.load"] {
                    if self.events.contains(event) || self.events.contains("browsingContext") {
                        events.push(json!({"type":"event","method":event,
                            "params":{"context":id.to_string(),"navigation":navigation,"timestamp":timestamp,"url":url}}));
                    }
                }
                return Ok(json!({"navigation":navigation,"url":url}));
            }
            "browsingContext.captureScreenshot" => {
                if params.get("clip").is_some()
                    || params["origin"].as_str() == Some("document")
                    || params["format"]["type"]
                        .as_str()
                        .is_some_and(|mime| mime != "image/png")
                {
                    return Err((
                        "unsupported operation",
                        "Only full viewport PNG is supported".into(),
                    ));
                }
                let png = browser
                    .screenshot(context_id(&params["context"])?)
                    .map_err(unknown)?;
                return Ok(json!({"data":STANDARD.encode(png)}));
            }
            "script.evaluate" | "script.callFunction" => {
                let id = context_id(&params["target"]["context"])?;
                let source = if method == "script.evaluate" {
                    string(&params["expression"])?.to_owned()
                } else {
                    if params.get("this").is_some()
                        || params["arguments"]
                            .as_array()
                            .is_some_and(|args| !args.is_empty())
                    {
                        return Err((
                            "unsupported operation",
                            "Function arguments are unsupported".into(),
                        ));
                    }
                    format!("({})()", string(&params["functionDeclaration"])?)
                };
                if params.get("awaitPromise").and_then(Value::as_bool) == Some(true)
                    || params["target"].get("sandbox").is_some()
                {
                    return Err((
                        "unsupported operation",
                        "Promise results and sandbox realms are unsupported".into(),
                    ));
                }
                let realm = format!("context-{id}");
                return Ok(match browser.evaluate(id, &source) {
                    Ok(value) => {
                        json!({"type":"success","realm":realm,"result":remote_value(value)})
                    }
                    Err(error) => json!({"type":"exception","realm":realm,
                        "exceptionDetails":{"lineNumber":0,"columnNumber":0,"text":error,
                        "exception":{"type":"string","value":error},"stackTrace":{"callFrames":[]}}}),
                });
            }
            "input.performActions" => input(browser, params).await?,
            _ => return Err(("unknown command", format!("Unsupported method {method}"))),
        }
        Ok(json!({}))
    }
}

fn string(value: &Value) -> Result<&str, (&'static str, String)> {
    value
        .as_str()
        .ok_or(("invalid argument", "Expected a string".into()))
}

fn context_id(value: &Value) -> Result<u32, (&'static str, String)> {
    string(value)?
        .parse()
        .map_err(|_| ("no such frame", "Invalid context".into()))
}

fn dimension(value: &Value) -> Result<u32, (&'static str, String)> {
    value
        .as_u64()
        .filter(|number| (1..=4096).contains(number))
        .map(|number| number as u32)
        .ok_or(("invalid argument", "Invalid viewport dimensions".into()))
}

fn unknown(error: String) -> (&'static str, String) {
    ("unknown error", error)
}

fn remote_value(value: ScriptValue) -> Value {
    match value {
        ScriptValue::Undefined => json!({"type":"undefined"}),
        ScriptValue::Null => json!({"type":"null"}),
        ScriptValue::Boolean(value) => json!({"type":"boolean","value":value}),
        ScriptValue::Number(value) if value.is_nan() => json!({"type":"number","value":"NaN"}),
        ScriptValue::Number(value) if value.is_infinite() => {
            json!({"type":"number","value":if value.is_sign_positive() { "Infinity" } else { "-Infinity" }})
        }
        ScriptValue::Number(value) if value == 0.0 && value.is_sign_negative() => {
            json!({"type":"number","value":"-0"})
        }
        ScriptValue::Number(value) => json!({"type":"number","value":value}),
        ScriptValue::String(value) => json!({"type":"string","value":value}),
        ScriptValue::Object => json!({"type":"object"}),
    }
}

async fn input(browser: &mut Browser, params: &Value) -> Result<(), (&'static str, String)> {
    let id = context_id(&params["context"])?;
    let sequences = params["actions"]
        .as_array()
        .ok_or(("invalid argument", "Missing actions".into()))?;
    let invalid = || {
        (
            "unsupported operation",
            "Expected a click or paired key actions".into(),
        )
    };
    let [source] = sequences.as_slice() else {
        return Err(invalid());
    };
    let actions = source["actions"].as_array().ok_or_else(invalid)?;
    match source["type"].as_str() {
        #[cfg(feature = "compat-fixtures")]
        Some("wheel") => {
            let [action] = actions.as_slice() else {
                return Err(invalid());
            };
            if action["type"] != "scroll" || action["origin"] != "viewport" || action["deltaX"] != 0
            {
                return Err(invalid());
            }
            let dy = action["deltaY"]
                .as_i64()
                .filter(|n| (-4096..=4096).contains(n))
                .ok_or_else(invalid)?;
            let coordinate = |v: &Value| {
                v.as_u64()
                    .filter(|n| *n < 4096)
                    .map(|v| v as u32)
                    .ok_or_else(invalid)
            };
            browser
                .wheel(
                    id,
                    coordinate(&action["x"])?,
                    coordinate(&action["y"])?,
                    dy as i32,
                )
                .map_err(unknown)?;
        }
        Some("pointer") => {
            let [mov, down, up] = actions.as_slice() else {
                return Err(invalid());
            };
            if mov["type"] != "pointerMove"
                || down["type"] != "pointerDown"
                || up["type"] != "pointerUp"
                || down["button"].as_u64() != Some(0)
                || up["button"].as_u64() != Some(0)
                || mov.get("origin").is_some_and(|origin| origin != "viewport")
            {
                return Err(invalid());
            }
            let coordinate = |value: &Value| {
                value
                    .as_f64()
                    .filter(|number| (0.0..=4096.0).contains(number))
                    .map(|number| number as f32)
                    .ok_or_else(invalid)
            };
            browser
                .click(id, coordinate(&mov["x"])?, coordinate(&mov["y"])?)
                .await
                .map_err(unknown)?;
        }
        Some("key") => {
            if actions.len() > 256 || actions.chunks(2).any(|pair| {
                !matches!(pair, [down, up] if down["type"] == "keyDown" && up["type"] == "keyUp"
                    && down["value"] == up["value"] && down["value"].as_str().is_some_and(|value| value.chars().count() == 1))
            }) {
                return Err(invalid());
            }
            #[cfg(feature = "compat-fixtures")]
            let mut changed = false;
            for pair in actions.as_chunks::<2>().0 {
                let key = string(&pair[0]["value"])?;
                #[cfg(feature = "compat-fixtures")]
                let key = match key {
                    "\u{e007}" => "Enter",
                    "\u{e00c}" => "Escape",
                    other => other,
                };
                #[cfg(feature = "compat-fixtures")]
                if changed {
                    return Err((
                        "invalid element state",
                        "Input target changed during key sequence".into(),
                    ));
                }
                #[cfg(feature = "compat-fixtures")]
                {
                    changed = browser.fixture_key(id, key).await.map_err(unknown)?;
                }
                #[cfg(not(feature = "compat-fixtures"))]
                browser.key(id, key).map_err(unknown)?;
            }
        }
        _ => return Err(invalid()),
    }
    Ok(())
}
