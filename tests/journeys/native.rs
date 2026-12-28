//! Loopback model replies for the installed Codex and OpenCode clients.
use super::*;
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read},
    net::{TcpListener, TcpStream},
};

const PRIMARY: &str = "qwen/qwen3.5-9b";
pub(super) const SECONDARY: &str = "qwen/qwen3.5-27b";
const CODEX: &str = "gpt-5";

pub(super) fn primary(agent: &str) -> &'static str {
    if agent == "codex" { CODEX } else { PRIMARY }
}

const TEST_KEY: &str = "MCB_PRIVATE_TEST_TOKEN";

pub(super) fn fixture(ws: &Workspace, agent: &str, endpoint: &str) -> Result<(PathBuf, String)> {
    let home = ws.paths.home_dir();
    let (path, config) = if agent == "codex" {
        (
            home.join(".codex/config.toml"),
            format!(
                "model=\"{CODEX}\"\nmodel_provider=\"sample\"\n[model_providers.sample]\nname=\"Local\"\nwire_api=\"responses\"\nbase_url=\"{endpoint}\"\n"
            ),
        )
    } else {
        (
            home.join(".config/opencode/opencode.json"),
            json!({
                "model":"sample/primary",
                "provider":{"sample":{"npm":"@ai-sdk/openai-compatible","options":{
                    "baseURL":endpoint,"apiKey":TEST_KEY},"models":{
                        "primary":{"modelID":PRIMARY},"secondary":{"modelID":SECONDARY}
                    }}}
            })
            .to_string(),
        )
    };
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, &config)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    if agent == "codex" {
        // This unrelated login must not be forwarded to the custom service.
        let auth = path.with_file_name("auth.json");
        fs::write(&auth, json!({"OPENAI_API_KEY":TEST_KEY}).to_string())?;
        fs::set_permissions(auth, fs::Permissions::from_mode(0o600))?;
    }
    Ok((path, config))
}

// Only the opt-in installed-client journey uses the native configuration.
// The replay server can observe this marker only via the chosen project.
const PROJECT_RULE: &str = "festival-project-marker-0b5706";

pub(super) fn project_fixture(
    profile: &Path,
    project: &Path,
    agent: &str,
    endpoint: &str,
) -> Result<String> {
    fs::create_dir(project)?;
    fs::write(
        project.join("AGENTS.md"),
        format!("# Project\n\n{PROJECT_RULE}\n"),
    )?;
    let config = if agent == "codex" {
        format!(
            r#"model="gpt-5"
model_provider="sample"
[model_providers.sample]
name="Local"
wire_api="responses"
base_url="{endpoint}"
request_max_retries=0
stream_max_retries=0
[projects."{}"]
trust_level="trusted"
"#,
            project.display()
        )
    } else {
        json!({
            "model":"sample/gpt-5",
            "providers":{"sample":{"package":"@opencode/ai/providers/openai-compatible",
                "settings":{"baseURL":endpoint,"apiKey":TEST_KEY},"models":{"gpt-5":{"modelID":"gpt-5"}}}}
        }).to_string()
    };
    fs::write(profile, &config)?;
    Ok(config)
}

// One fixture per short-lived smoke process, never a public service.
pub(super) fn replay() -> Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let endpoint = format!("http://{}/v1", listener.local_addr()?);
    thread::spawn(move || {
        for (id, mut stream) in listener.incoming().flatten().take(128).enumerate() {
            thread::spawn(move || {
                let _ = serve(&mut stream, id);
            });
        }
    });
    Ok(endpoint)
}

fn serve(io: &mut TcpStream, id: usize) -> Result<()> {
    io.set_read_timeout(Some(Duration::from_secs(8)))?;
    io.set_write_timeout(Some(Duration::from_secs(8)))?;
    let mut reader = BufReader::new(&*io).take(1 << 22);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        ensure!(headers.len() < 16384 && reader.read_line(&mut headers)? > 0);
    }
    if headers.starts_with("GET /v1/models ") {
        let body = json!({"data":[{"id":PRIMARY},{"id":SECONDARY},{"id":CODEX}]}).to_string();
        write!(
            io,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )?;
        return Ok(());
    }
    let len: usize = headers
        .lines()
        .find_map(|s| {
            s.to_ascii_lowercase()
                .strip_prefix("content-length:")?
                .trim()
                .parse()
                .ok()
        })
        .context("length")?;
    ensure!(len <= 1 << 22);
    let mut body = vec![0; len];
    reader.read_exact(&mut body)?;
    let req: Value = serde_json::from_slice(&body)?;
    let codex = headers.starts_with("POST /v1/responses ");
    ensure!(codex || headers.starts_with("POST /v1/chat/completions "));
    let messages = list(&req[if codex { "input" } else { "messages" }])?;
    let prompt = messages
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .map(|m| m["content"].to_string())
        .unwrap_or_default();
    let has_shell = req["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|t| t["function"]["name"] == "shell" || t["name"] == "exec_command");
    let model = text(&req["model"])?;
    let chunks =
        if prompt.contains("native-project-probe") && req.to_string().contains(PROJECT_RULE) {
            ["Found ", "project rule"]
        } else if prompt.contains("personal-probe") {
            let got_key = headers
                .lines()
                .any(|h| h.eq_ignore_ascii_case(&format!("Authorization: Bearer {TEST_KEY}")));
            // A correct request model used to coexist with a misleading "probe"
            // identity in the system prompt generated by the real OpenCode client.
            if has_shell || got_key == codex {
                ["未保护", "登录"]
            } else if !codex
                && messages.iter().any(|m| {
                    m["role"] == "system"
                        && m["content"].as_str().is_some_and(|s| {
                            s.lines()
                                .any(|l| matches!(l.trim(), "- Name: probe" | "- Model ID: probe"))
                        })
                })
            {
                ["模型身份", "错误"]
            } else {
                ["仅限对话 · ", model]
            }
        } else {
            ["Scope", " 演练"] // OpenCode also generates a title in the background.
        };
    let events = if codex {
        responses(id, chunks)
    } else {
        completions(id, model, chunks)
    };
    write!(
        io,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )?;
    for (index, event) in events.into_iter().enumerate() {
        if codex {
            writeln!(io, "event: {}", text(&event["type"])?)?;
        }
        write!(io, "data: {event}\n\n")?;
        io.flush()?;
        if index == if codex { 2 } else { 1 } {
            thread::sleep(Duration::from_millis(200));
        }
    }
    if !codex {
        write!(io, "data: [DONE]\n\n")?;
    }
    Ok(())
}

fn responses(id: usize, chunks: [&str; 2]) -> Vec<Value> {
    let response = json!({"id":format!("resp_{id}")});
    let mut events = vec![json!({"type":"response.created","response":response})];
    let msg = |s: &str| json!({"type":"message","id":format!("msg_{id}"),"role":"assistant","content":[{"type":"output_text","text":s}]});
    events.push(json!({"type":"response.output_item.added","item":msg("")}));
    events.extend(chunks.map(|s| json!({"type":"response.output_text.delta","delta":s})));
    let item = msg(&chunks.concat());
    events.push(json!({"type":"response.output_item.done","item":item}));
    events.push(json!({"type":"response.completed","response":response}));
    events
}

fn completions(id: usize, model: &str, chunks: [&str; 2]) -> Vec<Value> {
    let chunk = |delta: Value, reason: Option<&str>| json!({"id":format!("chatcmpl_{id}"),"object":"chat.completion.chunk","model":model,"created":1797657600,"choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
    let mut events = vec![chunk(json!({"role":"assistant","content":""}), None)];
    events.extend(chunks.map(|s| chunk(json!({"content":s}), None)));
    events.push(chunk(json!({}), Some("stop")));
    events
}
