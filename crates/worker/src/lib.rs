//! The Babu Tela server, running on Cloudflare.
//!
//! The Worker itself holds nothing: every request about the chat goes to one
//! Durable Object ([`Hub`]), which owns the SQLite database and the open
//! WebSockets. That keeps the whole chat consistent, the same way the
//! single-process server did, and the database lives with the code instead
//! of on a PC. Files are the exception: reading them and taking the parts of
//! an upload go straight between the Worker and R2 (see files.rs).

use std::cell::{Cell, RefCell};

use worker::*;

mod db;
mod direct;
mod e2e;
mod files;
mod gateway;
mod google;
mod http;
mod ice;
mod model;
mod router;
mod routes;
mod state;
mod tasks;
mod util;

/// The Durable Object binding declared at deploy time.
const HUB: &str = "HUB";

/// Everything lives in one object, so it is always the same one.
const HUB_NAME: &str = "main";

#[event(start)]
fn start() {
    console_error_panic_hook::set_once();
}

#[event(fetch)]
async fn fetch(req: Request, env: Env, _ctx: Context) -> Result<Response> {
    // Reading files and taking the parts of an upload need nothing from the
    // chat, so they never wake it (and never hold it while bytes flow).
    if let Some(answer) = files::stateless(&req, &env).await {
        let mut res = match answer {
            Ok(res) => res,
            Err(e) => {
                console_error!("arquivos: {e}");
                return internal();
            }
        };
        http::harden(&mut res);
        return Ok(res);
    }
    // A body bigger than any route of the chat takes is turned down here,
    // before the object reads it into its memory: one request of tens of MB
    // would have it start over, for everyone.
    if let Some(refused) = oversized(&req) {
        return failure(refused.0, refused.1);
    }
    let hub = env
        .durable_object(HUB)?
        .id_from_name(&hub_name(&req, &env))?
        .get_stub()?;
    match hub.fetch_with_request(req).await {
        Ok(res) => Ok(res),
        Err(e) => {
            console_error!("hub: {e}");
            // The object's own allowance for the day (requests, time) used
            // up: Cloudflare refuses to run it until 00:00 UTC.
            if util::out_of_quota(&e.to_string()) {
                return failure(503, util::OUT_OF_QUOTA);
            }
            internal()
        }
    }
}

/// The status and message for a body the object must not read: bigger than
/// the route takes (`http::MAX_BODY` for JSON, `files::LEGACY_MAX` and its
/// form for the old single upload), or of no stated size where one is
/// needed to know.
fn oversized(req: &Request) -> Option<(u16, &'static str)> {
    let header = |name: &str| req.headers().get(name).ok().flatten();
    let max = if req.path() == "/api/upload" {
        files::LEGACY_MAX + (1 << 20)
    } else {
        http::MAX_BODY
    };
    match header("content-length").map(|v| v.trim().parse::<usize>()) {
        Some(Ok(n)) if n > max => Some((413, "Pedido grande demais")),
        Some(Ok(_)) => None,
        Some(Err(_)) => Some((400, "Pedido inválido")),
        // A body of no stated size (streamed, or HTTP/2 without the header):
        // only the old upload ever sent one so.
        None if req.inner().body().is_some() && req.path() != "/api/upload" => {
            Some((411, "Pedido sem tamanho"))
        }
        None => None,
    }
}

/// The same body and headers a handler would send for a failure.
fn internal() -> Result<Response> {
    failure(500, util::INTERNAL)
}

fn failure(status: u16, msg: &str) -> Result<Response> {
    let mut res = http::json_error(status, msg)?;
    http::harden(&mut res);
    Ok(res)
}

/// Normally the one object. The end-to-end test asks for a throwaway one
/// (its own empty database) by sending `x-babu-test: <segredo>:<nome>`,
/// which only works while the TEST_HUB secret exists.
fn hub_name(req: &Request, env: &Env) -> String {
    let Ok(secret) = env.secret("TEST_HUB") else {
        return HUB_NAME.into();
    };
    let header = req
        .headers()
        .get("x-babu-test")
        .ok()
        .flatten()
        .unwrap_or_default();
    match header.split_once(':') {
        Some((given, name))
            if given == secret.to_string()
                && !name.is_empty()
                && name.len() <= 40
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') =>
        {
            format!("teste-{name}")
        }
        _ => HUB_NAME.into(),
    }
}

/// Whether `req` goes to one of the tests' throwaway databases. The object
/// asks the same question the Worker answered when it picked it.
pub(crate) fn on_test_hub(req: &Request, env: &Env) -> bool {
    hub_name(req, env) != HUB_NAME
}

/// The chat: the database and the gateway's open connections.
#[durable_object]
pub struct Hub {
    /// Kept outside the cell so file reads and writes, which have to wait on
    /// the network, never hold the chat's state while another request lands.
    pub(crate) env: Env,
    pub(crate) st: RefCell<state::State>,
    /// Whether the database is ready for this version (`Db::migrate`). When
    /// it could not be made so (a new database on a day whose writes ran
    /// out, say), each request tries again and gets the reason meanwhile.
    ready: Cell<bool>,
}

impl DurableObject for Hub {
    fn new(ctx: State, env: Env) -> Self {
        let st = state::State::new(ctx, env.clone());
        let ready = match st.db.migrate() {
            Ok(()) => true,
            Err(e) => {
                console_error!("preparando o banco: {}", e.msg);
                false
            }
        };
        // The app pings every few seconds; answering those in the runtime
        // lets the object stay asleep.
        if let Ok(pair) =
            worker_sys::WebSocketRequestResponsePair::new(gateway::PING, gateway::PONG)
        {
            st.do_state().set_websocket_auto_response(&pair);
        }
        Self {
            env,
            st: RefCell::new(st),
            ready: Cell::new(ready),
        }
    }

    async fn fetch(&self, req: Request) -> Result<Response> {
        if !self.ready.get() {
            match self.st.borrow().db.migrate() {
                Ok(()) => self.ready.set(true),
                Err(e) => return failure(e.status, &e.msg),
            }
        }
        match router::serve(self, req).await {
            Ok(res) => Ok(res),
            Err(e) => {
                console_error!("pedido: {e}");
                internal()
            }
        }
    }

    async fn websocket_message(
        &self,
        ws: WebSocket,
        message: WebSocketIncomingMessage,
    ) -> Result<()> {
        let wake = {
            let Ok(mut st) = self.st.try_borrow_mut() else {
                return Ok(());
            };
            st.refresh();
            match message {
                WebSocketIncomingMessage::String(text) => {
                    gateway::message(&mut st, &ws, text.as_bytes())
                }
                WebSocketIncomingMessage::Binary(bytes) => gateway::message(&mut st, &ws, &bytes),
            }
        };
        // Someone joined a call: the alarm watches it for apps gone silent;
        // or a message that disappears went: the alarm takes it out on time
        // (the state is let go first: the wait below must not hold it).
        if let Some(at) = wake {
            self.wake_at(at).await;
        }
        Ok(())
    }

    async fn websocket_close(
        &self,
        ws: WebSocket,
        _code: usize,
        _reason: String,
        _was_clean: bool,
    ) -> Result<()> {
        self.closed(&ws).await;
        Ok(())
    }

    async fn websocket_error(&self, ws: WebSocket, _error: Error) -> Result<()> {
        self.closed(&ws).await;
        Ok(())
    }

    /// Places held in calls whose time ran out, apps in calls gone silent
    /// (gateway::alarm), and the messages and keys whose time came
    /// (State::expire_due), with their files.
    async fn alarm(&self) -> Result<Response> {
        let next = match self.st.try_borrow_mut() {
            Ok(mut st) => {
                let voice = gateway::alarm(&mut st);
                if let Err(e) = st.expire_due(util::now()) {
                    console_error!("prazos: {}", e.msg);
                }
                [voice, st.next_expiry()].into_iter().flatten().min()
            }
            // Busy with something else right now: again in a moment.
            Err(_) => Some(util::now() + 1000),
        };
        let trash = self
            .st
            .try_borrow_mut()
            .map(|mut st| std::mem::take(&mut st.trash))
            .unwrap_or_default();
        files::empty_trash(self, trash).await;
        if let Some(at) = next {
            self.wake_at(at).await;
        }
        Response::empty()
    }
}

impl Hub {
    async fn closed(&self, ws: &WebSocket) {
        let held = match self.st.try_borrow_mut() {
            Ok(mut st) => gateway::closed(&mut st, ws),
            Err(_) => None,
        };
        if let Some(expires) = held {
            self.wake_at(expires).await;
        }
    }

    /// Has the object woken up at `at` (ms since 1970), unless it already
    /// will be by then: for the places held in calls, and for the messages
    /// and keys that disappear. One alarm serves them all: each run sets it
    /// again for the next one (`alarm`).
    async fn wake_at(&self, at: i64) {
        // Taken out of the cell first: the waits below must not hold it.
        let Some(storage) = self.st.try_borrow().ok().map(|st| st.do_state().storage()) else {
            return;
        };
        if let Ok(Some(set)) = storage.get_alarm().await
            && set <= at
        {
            return;
        }
        if let Err(e) = storage.set_alarm(at - util::now()).await {
            console_error!("alarme: {e}");
        }
    }
}
