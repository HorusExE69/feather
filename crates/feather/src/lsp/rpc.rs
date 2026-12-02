//! JSON-RPC with a language server, over its standard input and output:
//! each message is a `Content-Length` header, a blank line, then JSON.
//!
//! A thread reads the server: answers go to the request waiting for them,
//! notifications (diagnostics...) to a channel, and the few requests a
//! server sends to its editor get a plain answer right there.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
};

use anyhow::{Context as _, Result, anyhow};
use futures::channel::{mpsc, oneshot};
use serde_json::{Value, json};

/// A notification from the server, or the end of the conversation.
#[derive(Debug)]
pub enum Incoming {
    Notification { method: String, params: Value },
    /// The server's output closed: it stopped or crashed.
    Closed,
}

type Pending = Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value>>>>>;

pub struct Rpc {
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    pending: Pending,
    next_id: AtomicI64,
}

impl Rpc {
    /// Starts reading `reader` on a thread of its own; `writer` takes what
    /// is sent.
    /// `settings` answer the server's `workspace/configuration` requests
    /// (by section, like `basedpyright.analysis`).
    pub fn start(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        settings: Value,
    ) -> (Arc<Rpc>, mpsc::UnboundedReceiver<Incoming>) {
        let writer: Arc<Mutex<Box<dyn Write + Send>>> = Arc::new(Mutex::new(Box::new(writer)));
        let pending: Pending = Arc::default();
        let (incoming, received) = mpsc::unbounded();
        let rpc = Arc::new(Rpc { writer: writer.clone(), pending: pending.clone(), next_id: AtomicI64::new(1) });
        std::thread::Builder::new()
            .name("feather-lsp-reader".into())
            .spawn(move || {
                let mut reader = BufReader::new(reader);
                while let Ok(Some(message)) = read_message(&mut reader) {
                    dispatch(message, &pending, &writer, &incoming, &settings);
                }
                // Whoever still waits gets an error rather than waiting forever.
                for (_, waiting) in pending.lock().unwrap().drain() {
                    let _ = waiting.send(Err(anyhow!("le serveur s'est arrêté")));
                }
                let _ = incoming.unbounded_send(Incoming::Closed);
            })
            .expect("failed to start the language server reader");
        (rpc, received)
    }

    /// Sends a request; the answer comes back through the future.
    pub fn request<R: lsp_types::request::Request>(
        &self,
        params: R::Params,
    ) -> impl Future<Output = Result<R::Result>> + use<R> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (answer, answered) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, answer);
        let sent = serde_json::to_value(params).map_err(anyhow::Error::from).and_then(|params| {
            self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": R::METHOD, "params": params }))
        });
        if sent.is_err() {
            self.pending.lock().unwrap().remove(&id);
        }
        async move {
            sent?;
            let value = answered.await.map_err(|_| anyhow!("le serveur s'est arrêté"))??;
            serde_json::from_value(value).with_context(|| format!("réponse illisible à {}", R::METHOD))
        }
    }

    pub fn notify<N: lsp_types::notification::Notification>(&self, params: N::Params) -> Result<()> {
        let params = serde_json::to_value(params)?;
        self.send(&json!({ "jsonrpc": "2.0", "method": N::METHOD, "params": params }))
    }

    fn send(&self, message: &Value) -> Result<()> {
        write_message(&mut **self.writer.lock().unwrap(), message)
    }
}

fn dispatch(
    message: Value,
    pending: &Pending,
    writer: &Mutex<Box<dyn Write + Send>>,
    incoming: &mpsc::UnboundedSender<Incoming>,
    settings: &Value,
) {
    let method = message.get("method").and_then(Value::as_str).map(str::to_string);
    let id = message.get("id").cloned();
    match (method, id) {
        // An answer to one of our requests.
        (None, Some(id)) => {
            let Some(id) = id.as_i64() else { return };
            let Some(waiting) = pending.lock().unwrap().remove(&id) else { return };
            let result = match message.get("error") {
                Some(error) => Err(anyhow!(
                    "{}",
                    error.get("message").and_then(Value::as_str).unwrap_or("erreur du serveur")
                )),
                None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
            };
            let _ = waiting.send(result);
        }
        // A request from the server: answered at once.
        (Some(method), Some(id)) => {
            let params = message.get("params").cloned().unwrap_or(Value::Null);
            let reply = match answer_server_request(&method, &params, settings) {
                Some(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                None => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": format!("{method} n'est pas pris en charge") },
                }),
            };
            let _ = write_message(&mut **writer.lock().unwrap(), &reply);
        }
        (Some(method), None) => {
            let params = message.get("params").cloned().unwrap_or(Value::Null);
            let _ = incoming.unbounded_send(Incoming::Notification { method, params });
        }
        (None, None) => {}
    }
}

/// What Feather answers to a server's own requests: its settings, progress
/// and new capabilities accepted.
fn answer_server_request(method: &str, params: &Value, settings: &Value) -> Option<Value> {
    match method {
        // One answer per item asked: the settings under its section.
        "workspace/configuration" => {
            let items = params.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            Some(Value::Array(
                items
                    .iter()
                    .map(|item| match item.get("section").and_then(Value::as_str) {
                        Some(section) => section
                            .split('.')
                            .try_fold(settings, |value, key| value.get(key))
                            .cloned()
                            .unwrap_or(Value::Null),
                        None => settings.clone(),
                    })
                    .collect(),
            ))
        }
        "window/workDoneProgress/create" | "client/registerCapability" | "client/unregisterCapability" => {
            Some(Value::Null)
        }
        "window/showMessageRequest" => Some(Value::Null),
        "workspace/workspaceFolders" => Some(Value::Null),
        _ => None,
    }
}

/// One message, or `None` at the end of the stream.
pub fn read_message(reader: &mut impl BufRead) -> Result<Option<Value>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            length = Some(value.trim().parse::<usize>()?);
        }
    }
    let length = length.context("message sans Content-Length")?;
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body)?))
}

pub fn write_message(writer: &mut dyn Write, message: &Value) -> Result<()> {
    let body = serde_json::to_string(message)?;
    write!(writer, "Content-Length: {}\r\n\r\n{body}", body.len())?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use futures::{StreamExt as _, executor::block_on};
    use lsp_types::{notification, request};

    use super::*;

    #[test]
    fn messages_are_framed_and_read_back() {
        let mut bytes = Vec::new();
        write_message(&mut bytes, &json!({ "a": "é" })).unwrap();
        write_message(&mut bytes, &json!([1, 2])).unwrap();
        assert!(bytes.starts_with(b"Content-Length: 10\r\n\r\n"), "the length is in bytes (é is two)");
        let mut reader = &bytes[..];
        assert_eq!(read_message(&mut reader).unwrap(), Some(json!({ "a": "é" })));
        assert_eq!(read_message(&mut reader).unwrap(), Some(json!([1, 2])));
        assert_eq!(read_message(&mut reader).unwrap(), None);
    }

    /// A fake server on two pipes: answers `shutdown`, asks for the
    /// configuration, and sends one notification.
    #[test]
    fn requests_get_their_answers_and_notifications_arrive() {
        let (from_server, server_out) = std::io::pipe().unwrap();
        let (server_in, to_server) = std::io::pipe().unwrap();
        let settings = json!({ "tool": { "level": "standard" } });
        let (rpc, mut incoming) = Rpc::start(from_server, to_server, settings);
        let server = std::thread::spawn(move || {
            let mut input = BufReader::new(server_in);
            let mut output = server_out;
            let request = read_message(&mut input).unwrap().unwrap();
            assert_eq!(request["method"], "shutdown");
            // Before answering: a request of its own, then a notification.
            write_message(&mut output, &json!({ "jsonrpc": "2.0", "id": "c1", "method": "workspace/configuration",
                "params": { "items": [{ "section": "tool.level" }, { "section": "other" }] } }))
            .unwrap();
            let reply = read_message(&mut input).unwrap().unwrap();
            assert_eq!(reply["id"], "c1");
            assert_eq!(reply["result"], json!(["standard", null]), "each section's settings");
            write_message(&mut output, &json!({ "jsonrpc": "2.0", "method": "window/logMessage",
                "params": { "type": 3, "message": "hello" } }))
            .unwrap();
            write_message(&mut output, &json!({ "jsonrpc": "2.0", "id": request["id"], "result": null })).unwrap();
            // Then it exits: its output closes.
        });
        block_on(rpc.request::<request::Shutdown>(())).unwrap();
        server.join().unwrap();
        match block_on(incoming.next()).unwrap() {
            Incoming::Notification { method, params } => {
                assert_eq!(method, "window/logMessage");
                assert_eq!(params["message"], "hello");
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(block_on(incoming.next()), Some(Incoming::Closed)));
        // Once it is gone, requests fail instead of waiting.
        assert!(block_on(rpc.request::<request::Shutdown>(())).is_err());
        let _ = rpc.notify::<notification::Exit>(());
    }
}
