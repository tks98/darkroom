use super::library::Router;
use super::*;
use std::io::BufRead;

fn tools(session: &Router) -> Vec<Value> {
    let fields: serde_json::Map<_, _> = KEYS
        .iter()
        .map(|key| {
            (
                key.to_string(),
                match *key {
                    "maskMode" => json!({"enum":[-1,0,1]}),
                    "levelBlack" | "levelWhite" | "maskRX" | "maskRY" => json!({"type":"number","minimum":0,"maximum":1}),
                    _ => json!({"type":"number","minimum":-1,"maximum":1}),
                },
            )
        })
        .collect();
    let settings = json!({"type":"object","properties":fields,"additionalProperties":false,
        "description":"Absolute values. Curve knots 1/2/3 shift 25/50/75% by up to 12 points. levelBlack and levelWhite inset endpoints by up to 49%. maskMode 1 inside ellipse, -1 outside, 0 global for curves and levels. Uncropped maskX/Y -1 to 1 from top left, maskRX/RY fractional radii (zero defaults to 0.25), maskFeather -1 hard to 1 soft. Omitted controls inherit the current edit. Light adjusts brightness, Color adjusts saturation. subjectDetail enhances extended structure above zero and smooths fine noise below zero. Start at 0.35 or -0.25 and inspect stars and sky."});
    let crop = json!({"type":"array","items":{"type":"integer","minimum":0},"minItems":4,"maxItems":4,"description":"Native pixels [left,top,width,height] within the visible image. Both dimensions must fit size."});
    let tool = |name: &str, description: &str, properties: Value, required: Vec<&str>| {
        json!({
            "name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"additionalProperties":false,"required":required}
        })
    };
    let mut list=vec![
        tool("darkroom_project","Snapshot revision, visible dimensions and current controls. No paths or headers.",json!({}),vec![]),
        tool("darkroom_analyze","Measure the visible photograph. Returns native inspection regions and optional treatment settings for untouched controls. Metrics are fractions. Upper is p99 luminance, clipped counts any saturated channel, scatter estimates dark colour variation.",json!({"settings":settings}),vec![]),
    ];
    let mut batch = json!({"variants":{"type":"array","items":settings,"minItems":1,"maxItems":3}});
    if !session.metrics_only {
        list.push(tool("darkroom_preview","Render the photograph or a white-on-black weight mask. Native crop or scaled overview. Measurements cover the entire visible photograph.",json!({"settings":settings,"mask":{"type":"string","enum":["subject","stars","background","manual"]},"size":{"type":"integer","minimum":64,"maximum":1536,"default":1024},"crop":crop}),vec![]));
        batch["size"] = json!({"type":"integer","minimum":64,"maximum":768,"default":640});
        batch["crop"] = crop;
        batch["inspect"] = json!({"type":"boolean","description":"Matched sheets with overview above 1:1 bright, high-contrast and quiet patches, left to right. Omit size and crop."});
    }
    list.push(tool("darkroom_experiment","Compare the current edit followed by up to three independent variants. Same crop and scale for every image. Full visible image metrics.",batch.clone(),vec!["variants"]));
    if session.mcp {
        list.push(tool("darkroom_start_experiment","Run a comparison in the background. Collect its result with darkroom_job before starting other work.",batch,vec!["variants"]));
    }
    if session.proposals {
        list.push(tool("darkroom_propose","Write one new candidate for human review at the configured destination. Leaves the active version unchanged.",json!({"revision":{"type":"string"},"name":{"type":"string","minLength":1,"maxLength":80},"settings":settings}),vec!["revision","name","settings"]));
    }
    if session.processing.is_some() {
        list.push(tool("darkroom_sky","List catalogue objects and constellation segments in the completed project. Uses local data only. Pixel positions start at the top-left edge.",json!({}),vec![]));
        let index = json!({"type":"integer","minimum":0});
        list.push(tool("darkroom_inspect_source","Inspect the approved image or lights. If groups are returned, inspect again with one group index.",json!({"group":index}),vec![]));
        list.push(tool("darkroom_frames","Read up to 100 inspected light quality records by zero-based offset.",json!({"offset":index}),vec![]));
        list.push(tool("darkroom_process","Start one new project using the inspection digest. For images choose display for stretched data, stretch for calibrated linear data, or linear for background removal and denoising. JPEG and PNG require display. For lights omit image_mode.",json!({"digest":{"type":"string"},"mode":{"enum":["recommended","integration","detail"],"type":"string"},"look":{"type":"string","enum":["galaxy","nebula","cluster"]},"excluded":{"type":"array","items":index},"image_mode":{"type":"string","enum":["display","stretch","linear"]}}),vec!["digest"]));
        list.push(tool("darkroom_processing","Poll until complete before editing. Cancel or resume a checkpoint in this session.",json!({"action":{"type":"string","enum":["status","cancel","resume"]}}),vec!["action"]));
        if !session.metrics_only {
            list.push(tool("darkroom_export","Render a new full-resolution file inside the finished project.",json!({"format":{"type":"string","enum":["jpeg","tiff"]},"settings":settings}),vec!["format"]));
        }
    }
    if session.library.is_some() {
        for entry in &mut list {
            let schema = &mut entry["inputSchema"];
            schema["properties"]["project"] = json!({"type":"string","pattern":"^[0-9a-f]{64}$","description":"ID from darkroom_list_projects"});
            schema["required"]
                .as_array_mut()
                .unwrap()
                .push(json!("project"));
        }
        list.push(tool(
            "darkroom_list_projects",
            "List only projects explicitly shared from Darkroom.",
            json!({}),
            vec![],
        ));
    }
    if session.mcp {
        list.push(tool("darkroom_job","Check, pause, resume or cancel the current comparison. Pause takes effect between renders. The final response contains the comparison once.",json!({"job":{"type":"string"},"action":{"type":"string","enum":["status","pause","resume","cancel"]}}),vec!["job","action"]));
    }
    list
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn call(session: &mut Router, params: &Value) -> Result<Value> {
    let name = params["name"]
        .as_str()
        .ok_or_else(|| invalid("Expected tool name"))?;
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return Err(invalid("Expected an arguments object"));
    }
    session.call(name, args)
}

enum State {
    New,
    Waiting,
    Ready,
}
fn rpc(session: &mut Router, state: &mut State, msg: Value) -> Option<Value> {
    let id = &msg["id"];
    let method = msg["method"].as_str();
    if msg["jsonrpc"] != "2.0"
        || method.is_none()
        || msg.get("id").is_some() && !(id.is_string() || id.is_number())
    {
        return Some(error(&Value::Null, -32600, "Invalid Request"));
    }
    if msg.get("id").is_none() {
        if method == Some("notifications/initialized") && matches!(state, State::Waiting) {
            *state = State::Ready
        }
        return None;
    }
    let result = match method.unwrap() {
        "initialize" if matches!(state, State::New) => {
            if !msg["params"]["protocolVersion"].is_string() {
                return Some(error(id, -32602, "Missing protocol version"));
            }
            *state = State::Waiting;
            json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"darkroom","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        _ if !matches!(state, State::Ready) => return Some(error(id, -32600, "Initialize first")),
        "tools/list" => json!({"tools":tools(session)}),
        "tools/call" => {
            let params = &msg["params"];
            if !tools(session).iter().any(|t| t["name"] == params["name"]) {
                return Some(error(id, -32602, "Unknown tool"));
            }
            call(session, params).unwrap_or_else(
                |e| json!({"isError":true,"content":[{"type":"text","text":e.to_string()}]}),
            )
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

pub(super) fn serve(
    mut session: Router,
    mut input: impl BufRead,
    mut output: impl Write,
    mcp: bool,
) -> Result<()> {
    const LIMIT: u64 = 65536;
    let mut state = State::New;
    loop {
        let mut line = Vec::new();
        if input
            .by_ref()
            .take(LIMIT + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            return if mcp {
                Ok(())
            } else {
                Err(invalid("Expected one tool call"))
            };
        }
        if line.len() as u64 > LIMIT {
            return Err(invalid("Request exceeds 64 KiB"));
        }
        let request = serde_json::from_slice::<Value>(&line);
        if !mcp {
            let result = request
                .map_err(|_| invalid("Invalid JSON"))
                .and_then(|msg| {
                    if msg["name"] == "tools/list" {
                        Ok(json!({"tools":tools(&session)}))
                    } else {
                        call(&mut session, &msg)
                    }
                });
            match result {
                Ok(v) => {
                    writeln!(output, "{v}")?;
                    return Ok(());
                }
                Err(e) => {
                    writeln!(output, "{}", json!({"error":e.to_string()}))?;
                    return Err(e);
                }
            }
        }
        let response = match request {
            Ok(msg) => rpc(&mut session, &mut state, msg),
            Err(_) => Some(error(&Value::Null, -32700, "Parse error")),
        };
        if let Some(v) = response {
            writeln!(output, "{v}")?;
            output.flush()?
        }
    }
}
