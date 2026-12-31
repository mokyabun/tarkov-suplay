//! Read-only LAN viewer: serves the frontend, the read commands it needs and live events.

use crate::{logging_patcher, maps, quests, quests_db, screenshot_watcher, tracker};
use axum::{
    extract::{Path, State as AxumState},
    http::{header, StatusCode},
    response::{
        sse::{Event as SseEvent, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::get,
    Json, Router,
};
use serde::Serialize;
use std::convert::Infallible;
use std::net::UdpSocket;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Listener, Manager, State};
use tokio::sync::{broadcast, mpsc};
use tokio_stream::{wrappers::ReceiverStream, StreamExt};

const PORT: u16 = 8420;
const RAID_STATE: &str = "raid-state-updated";
const RAID_MAP: &str = "raid-map-detected";
const PLAYER_POSITION: &str = "player-position-updated";

#[derive(Clone)]
struct LiveEvent {
    name: &'static str,
    data: String,
}

#[derive(Clone)]
struct ServerContext {
    app: AppHandle,
    events: broadcast::Sender<LiveEvent>,
}

#[derive(Default)]
pub struct WebServerState {
    bind_error: Mutex<Option<String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerInfoDto {
    url: Option<String>,
    error: Option<String>,
}

/// Map detection resent on connect. `raidKey` lets the viewer keep a manual map choice when it
/// reconnects during the same raid.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MapResyncPayload {
    map_id: String,
    source: &'static str,
    raid_key: String,
}

pub fn start(app: &AppHandle) {
    app.manage(WebServerState::default());

    let (events, _) = broadcast::channel(64);
    for name in [RAID_STATE, RAID_MAP, PLAYER_POSITION] {
        let sender = events.clone();
        app.listen_any(name, move |event| {
            // Fails only when no viewer is connected.
            let _ = sender.send(LiveEvent {
                name,
                data: event.payload().to_string(),
            });
        });
    }

    let ctx = ServerContext {
        app: app.clone(),
        events,
    };
    tauri::async_runtime::spawn(async move {
        let app = ctx.app.clone();
        if let Err(err) = serve(ctx).await {
            eprintln!("[web_server] port {PORT}: {err}");
            if let Ok(mut guard) = app.state::<WebServerState>().bind_error.lock() {
                *guard = Some(err.to_string());
            }
        }
    });
}

async fn serve(ctx: ServerContext) -> std::io::Result<()> {
    let router = Router::new()
        .route("/api/map-configs", get(map_configs))
        .route("/api/map-svg/{id}", get(map_svg))
        .route("/api/btr-stops", get(btr_stops))
        .route("/api/raid-snapshot", get(raid_snapshot))
        .route("/api/player-position", get(player_position))
        .route("/api/logging-status", get(logging_status))
        .route("/api/quest-catalog", get(quest_catalog))
        .route("/api/quest-progress", get(quest_progress))
        .route("/api/events", get(events))
        .route("/api/{*rest}", get(|| async { StatusCode::NOT_FOUND }))
        .route("/", get(index))
        .route("/{*path}", get(asset))
        .with_state(ctx);

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", PORT)).await?;
    axum::serve(listener, router).await
}

fn json_or_error<T: Serialize>(result: Result<T, String>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(message) => (StatusCode::BAD_GATEWAY, message).into_response(),
    }
}

async fn map_configs(AxumState(ctx): AxumState<ServerContext>) -> Response {
    json_or_error(maps::get_map_configs(ctx.app).await)
}

async fn map_svg(AxumState(ctx): AxumState<ServerContext>, Path(id): Path<String>) -> Response {
    // The SVG cache is keyed by map id, so the URL must come from our own catalog.
    let configs = match maps::get_map_configs(ctx.app.clone()).await {
        Ok(configs) => configs,
        Err(message) => return json_or_error::<()>(Err(message)),
    };
    let Some(url) = configs
        .into_iter()
        .find(|m| m.id == id)
        .and_then(|m| m.svg_path)
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    json_or_error(maps::get_map_svg(ctx.app, id, url).await)
}

async fn btr_stops(AxumState(ctx): AxumState<ServerContext>) -> Response {
    Json(maps::get_btr_stops(ctx.app).await).into_response()
}

async fn raid_snapshot(AxumState(ctx): AxumState<ServerContext>) -> Response {
    Json(tracker::get_raid_snapshot(ctx.app.state())).into_response()
}

async fn player_position(AxumState(ctx): AxumState<ServerContext>) -> Response {
    Json(screenshot_watcher::get_player_position(ctx.app.state())).into_response()
}

async fn logging_status(AxumState(ctx): AxumState<ServerContext>) -> Response {
    // Walks the log folder and runs `tasklist`, so keep it off the async workers.
    let status = tauri::async_runtime::spawn_blocking(move || {
        logging_patcher::get_logging_status(ctx.app.clone(), ctx.app.state())
    })
    .await;
    json_or_error(status.map_err(|e| e.to_string()))
}

async fn quest_catalog(AxumState(ctx): AxumState<ServerContext>) -> Response {
    let app = ctx.app;
    json_or_error(quests::get_quest_catalog(app.clone(), app.state(), app.state(), false).await)
}

async fn quest_progress(AxumState(ctx): AxumState<ServerContext>) -> Response {
    json_or_error(quests_db::get_quest_progress(
        ctx.app.state(),
        ctx.app.state(),
    ))
}

async fn index(AxumState(ctx): AxumState<ServerContext>) -> Response {
    asset_response(&ctx.app, "index.html".to_string())
}

async fn asset(AxumState(ctx): AxumState<ServerContext>, Path(path): Path<String>) -> Response {
    asset_response(&ctx.app, path)
}

fn asset_response(app: &AppHandle, path: String) -> Response {
    match app.asset_resolver().get(path) {
        Some(asset) => (
            [
                (header::CONTENT_TYPE, asset.mime_type().to_string()),
                (header::CACHE_CONTROL, "no-cache".to_string()),
            ],
            asset.bytes().to_vec(),
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn events(AxumState(ctx): AxumState<ServerContext>) -> impl IntoResponse {
    // Subscribe before reading the current state so nothing falls in between.
    let mut live = ctx.events.subscribe();
    let (tx, rx) = mpsc::channel::<LiveEvent>(16);

    tauri::async_runtime::spawn(async move {
        if !send_current_state(&ctx.app, &tx).await {
            return;
        }
        loop {
            let received = tokio::select! {
                _ = tx.closed() => return,
                received = live.recv() => received,
            };
            let connected = match received {
                Ok(event) => tx.send(event).await.is_ok(),
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    send_current_state(&ctx.app, &tx).await
                }
                Err(broadcast::error::RecvError::Closed) => return,
            };
            if !connected {
                return;
            }
        }
    });

    let stream = ReceiverStream::new(rx)
        .map(|e| Ok::<_, Infallible>(SseEvent::default().event(e.name).data(e.data)));
    // A named event, unlike an SSE comment, is visible to the viewer's connection watchdog.
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(10))
            .event(SseEvent::default().event("ping").data("1")),
    )
}

/// Returns false when the client is gone. The position goes last because the viewer clears it when
/// the raid changes.
async fn send_current_state(app: &AppHandle, tx: &mpsc::Sender<LiveEvent>) -> bool {
    let mut pending = Vec::new();

    if let Some(snapshot) = tracker::get_raid_snapshot(app.state()) {
        push_json(&mut pending, RAID_STATE, &snapshot);
        if !snapshot.map_id.is_empty() && !snapshot.raid_ended {
            let payload = MapResyncPayload {
                map_id: snapshot.map_id,
                source: if snapshot.has_ai_data {
                    "PvE 상세 로그"
                } else {
                    "레이드 로그"
                },
                raid_key: snapshot.raid_key,
            };
            push_json(&mut pending, RAID_MAP, &payload);
        }
    }
    if let Some(position) = screenshot_watcher::get_player_position(app.state()) {
        push_json(&mut pending, PLAYER_POSITION, &position);
    }

    for event in pending {
        if tx.send(event).await.is_err() {
            return false;
        }
    }
    true
}

fn push_json<T: Serialize>(pending: &mut Vec<LiveEvent>, name: &'static str, value: &T) {
    if let Ok(data) = serde_json::to_string(value) {
        pending.push(LiveEvent { name, data });
    }
}

/// Address of the interface used for outbound traffic. Connecting a UDP socket sends no packets.
fn lan_ip() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

#[tauri::command]
pub fn get_viewer_info(state: State<WebServerState>) -> ViewerInfoDto {
    let error = state.bind_error.lock().ok().and_then(|g| g.clone());
    let url = if error.is_none() {
        lan_ip().map(|ip| format!("http://{ip}:{PORT}"))
    } else {
        None
    };
    ViewerInfoDto { url, error }
}
