//! Collegamento a OBS Studio tramite obs-websocket 5 (incluso in OBS 28+).
//! Tiene aggiornato lo stato (scena, registrazione, muto...) per i LED e l'interfaccia
//! ed esegue i comandi dei tasti.

use crate::core::Core;
use futures_util::StreamExt;
use obws::events::Event;
use obws::requests::inputs::InputId;
use obws::requests::scene_items::{Id as ItemIdReq, SetEnabled};
use obws::requests::scenes::SceneId;
use obws::Client;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

#[derive(Debug, Clone, Serialize, Default)]
pub struct ObsState {
    pub enabled: bool,
    pub connected: bool,
    pub message: String,
    pub version: String,
    pub recording: bool,
    pub recording_paused: bool,
    pub streaming: bool,
    pub virtualcam: bool,
    pub replay_buffer: bool,
    pub scene: String,
    pub scenes: Vec<String>,
    pub inputs: Vec<String>,
    /// Solo gli ingressi audio hanno uno stato muto.
    pub muted: BTreeMap<String, bool>,
}

/// Comando OBS come configurato su un tasto.
#[derive(Debug, Clone)]
pub struct ObsOp {
    pub op: String,
    pub scene: String,
    pub input: String,
    pub source: String,
}

pub enum ObsMsg {
    /// Le impostazioni sono cambiate: ricollegati.
    Reconfigure,
    Run(ObsOp, oneshot::Sender<Result<(), String>>),
    SceneItems(String, oneshot::Sender<Result<Vec<String>, String>>),
}

pub type ObsSender = mpsc::UnboundedSender<ObsMsg>;

pub fn channel() -> (ObsSender, mpsc::UnboundedReceiver<ObsMsg>) {
    mpsc::unbounded_channel()
}

/// Esegue un comando dal thread delle azioni (bloccante, con timeout).
pub fn run_blocking(tx: &ObsSender, op: ObsOp) -> Result<(), String> {
    let (reply, rx) = oneshot::channel();
    tx.send(ObsMsg::Run(op, reply)).map_err(|_| "OBS non disponibile".to_string())?;
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done_tx.send(rx.blocking_recv());
    });
    match done_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => Err("OBS non disponibile".into()),
        Err(_) => Err("OBS non ha risposto".into()),
    }
}

pub async fn scene_items(tx: &ObsSender, scene: String) -> Result<Vec<String>, String> {
    let (reply, rx) = oneshot::channel();
    tx.send(ObsMsg::SceneItems(scene, reply)).map_err(|_| "OBS non disponibile".to_string())?;
    match tokio::time::timeout(Duration::from_secs(5), rx).await {
        Ok(Ok(r)) => r,
        _ => Err("OBS non ha risposto".into()),
    }
}

pub fn spawn(core: Arc<Core>, rx: mpsc::UnboundedReceiver<ObsMsg>) {
    tauri::async_runtime::spawn(run(core, rx));
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Risponde ai messaggi mentre non siamo collegati. Restituisce false se il canale è chiuso.
async fn idle(rx: &mut mpsc::UnboundedReceiver<ObsMsg>, wait: Option<Duration>, why: &str) -> bool {
    let sleep = tokio::time::sleep(wait.unwrap_or(Duration::from_secs(u64::MAX / 4)));
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = &mut sleep => return true,
            msg = rx.recv() => match msg {
                None => return false,
                Some(ObsMsg::Reconfigure) => return true,
                Some(ObsMsg::Run(_, reply)) => { let _ = reply.send(Err(why.to_string())); }
                Some(ObsMsg::SceneItems(_, reply)) => { let _ = reply.send(Err(why.to_string())); }
            }
        }
    }
}

async fn run(core: Arc<Core>, mut rx: mpsc::UnboundedReceiver<ObsMsg>) {
    loop {
        let s = core.config().obs;
        if !s.enabled {
            core.set_obs_state(ObsState { message: "Disattivato".into(), ..Default::default() });
            if !idle(&mut rx, None, "OBS è disattivato nelle impostazioni").await {
                return;
            }
            continue;
        }

        core.set_obs_state(ObsState {
            enabled: true,
            message: format!("Connessione a {}:{}…", s.host, s.port),
            ..Default::default()
        });

        let password = (!s.password.is_empty()).then(|| s.password.clone());
        let connect = Client::connect(s.host.clone(), s.port, password);
        let client = match tokio::time::timeout(Duration::from_secs(5), connect).await {
            Ok(Ok(c)) => c,
            Ok(Err(e)) => {
                let message = match e {
                    obws::error::Error::Handshake(_) => "Password errata o richiesta".to_string(),
                    _ => "OBS non raggiungibile (è aperto? WebSocket attivo?)".to_string(),
                };
                core.set_obs_state(ObsState { enabled: true, message, ..Default::default() });
                if !idle(&mut rx, Some(Duration::from_secs(5)), "OBS non collegato").await {
                    return;
                }
                continue;
            }
            Err(_) => {
                core.set_obs_state(ObsState {
                    enabled: true,
                    message: "OBS non risponde".into(),
                    ..Default::default()
                });
                if !idle(&mut rx, Some(Duration::from_secs(5)), "OBS non collegato").await {
                    return;
                }
                continue;
            }
        };

        let keep_going = session(&core, &client, &mut rx).await;
        core.set_obs_state(ObsState {
            enabled: true,
            message: "Collegamento con OBS perso, riprovo…".into(),
            ..Default::default()
        });
        if !keep_going {
            return;
        }
        if !idle(&mut rx, Some(Duration::from_secs(2)), "OBS non collegato").await {
            return;
        }
    }
}

async fn session(core: &Arc<Core>, client: &Client, rx: &mut mpsc::UnboundedReceiver<ObsMsg>) -> bool {
    let mut events = match client.events() {
        Ok(e) => e,
        Err(_) => return true,
    };
    let mut state = ObsState { enabled: true, connected: true, ..Default::default() };
    if let Ok(v) = client.general().version().await {
        state.version = v.obs_studio_version.to_string();
    }
    if full_refresh(client, &mut state).await.is_err() {
        return true;
    }
    state.message = format!("Collegato a OBS {}", state.version);
    core.set_obs_state(state.clone());

    loop {
        tokio::select! {
            ev = events.next() => {
                let Some(ev) = ev else { return true };
                match apply_event(client, &mut state, ev).await {
                    EventOutcome::Changed => core.set_obs_state(state.clone()),
                    EventOutcome::Unchanged => {}
                    EventOutcome::Closing => return true,
                }
            }
            msg = rx.recv() => match msg {
                None => return false,
                Some(ObsMsg::Reconfigure) => return true,
                Some(ObsMsg::Run(op, reply)) => {
                    let _ = reply.send(run_op(client, &op).await);
                }
                Some(ObsMsg::SceneItems(scene, reply)) => {
                    let r = client
                        .scene_items()
                        .list(SceneId::Name(&scene))
                        .await
                        .map(|items| items.into_iter().map(|i| i.source_name).collect())
                        .map_err(err);
                    let _ = reply.send(r);
                }
            }
        }
    }
}

async fn full_refresh(client: &Client, st: &mut ObsState) -> Result<(), obws::error::Error> {
    let mut scenes = client.scenes().list().await?.scenes;
    scenes.sort_by(|a, b| b.index.cmp(&a.index)); // stesso ordine dell'elenco di OBS
    st.scenes = scenes.into_iter().map(|s| s.id.name).collect();
    st.scene = client.scenes().current_program_scene().await?.id.name;

    st.inputs = client.inputs().list(None).await?.into_iter().map(|i| i.id.name).collect();
    st.muted.clear();
    for name in &st.inputs {
        // Gli ingressi non audio rispondono con un errore: li saltiamo.
        if let Ok(m) = client.inputs().muted(InputId::Name(name)).await {
            st.muted.insert(name.clone(), m);
        }
    }

    let rec = client.recording().status().await?;
    st.recording = rec.active;
    st.recording_paused = rec.paused;
    st.streaming = client.streaming().status().await?.active;
    st.virtualcam = client.virtual_cam().status().await.unwrap_or(false);
    st.replay_buffer = client.replay_buffer().status().await.unwrap_or(false);
    Ok(())
}

enum EventOutcome {
    Changed,
    Unchanged,
    Closing,
}

async fn apply_event(client: &Client, st: &mut ObsState, ev: Event) -> EventOutcome {
    match ev {
        Event::CurrentProgramSceneChanged { id } => st.scene = id.name,
        Event::RecordStateChanged { active, .. } => {
            st.recording = active;
            if !active {
                st.recording_paused = false;
            }
        }
        Event::StreamStateChanged { active, .. } => st.streaming = active,
        Event::VirtualcamStateChanged { active, .. } => st.virtualcam = active,
        Event::ReplayBufferStateChanged { active, .. } => st.replay_buffer = active,
        Event::InputMuteStateChanged { id, muted } => {
            st.muted.insert(id.name, muted);
        }
        Event::ExitStarted => return EventOutcome::Closing,
        Event::SceneCreated { .. }
        | Event::SceneRemoved { .. }
        | Event::SceneNameChanged { .. }
        | Event::SceneListChanged { .. }
        | Event::InputCreated { .. }
        | Event::InputRemoved { .. }
        | Event::InputNameChanged { .. }
        | Event::CurrentSceneCollectionChanged { .. } => {
            if full_refresh(client, st).await.is_err() {
                return EventOutcome::Unchanged;
            }
        }
        _ => return EventOutcome::Unchanged,
    }
    EventOutcome::Changed
}

fn need<'a>(v: &'a str, what: &str) -> Result<&'a str, String> {
    let v = v.trim();
    if v.is_empty() {
        Err(format!("manca {what}"))
    } else {
        Ok(v)
    }
}

async fn run_op(client: &Client, op: &ObsOp) -> Result<(), String> {
    match op.op.as_str() {
        "scene" => {
            let scene = need(&op.scene, "la scena")?;
            client.scenes().set_current_program_scene(SceneId::Name(scene)).await.map_err(err)
        }
        "record_toggle" => client.recording().toggle().await.map(|_| ()).map_err(err),
        "record_start" => client.recording().start().await.map_err(err),
        "record_stop" => client.recording().stop().await.map(|_| ()).map_err(err),
        "record_pause" => client.recording().toggle_pause().await.map(|_| ()).map_err(err),
        "stream_toggle" => client.streaming().toggle().await.map(|_| ()).map_err(err),
        "stream_start" => client.streaming().start().await.map_err(err),
        "stream_stop" => client.streaming().stop().await.map_err(err),
        "virtualcam_toggle" => client.virtual_cam().toggle().await.map(|_| ()).map_err(err),
        "replay_toggle" => client.replay_buffer().toggle().await.map(|_| ()).map_err(err),
        "replay_save" => client.replay_buffer().save().await.map_err(err),
        "mute_toggle" => {
            let input = need(&op.input, "l'ingresso audio")?;
            client.inputs().toggle_mute(InputId::Name(input)).await.map(|_| ()).map_err(err)
        }
        "source_toggle" => {
            let scene = need(&op.scene, "la scena")?;
            let source = need(&op.source, "la fonte")?;
            let items = client.scene_items();
            let id = items
                .id(ItemIdReq { scene: SceneId::Name(scene), source, search_offset: None })
                .await
                .map_err(|_| format!("fonte \"{source}\" non trovata nella scena \"{scene}\""))?;
            let enabled = items.enabled(SceneId::Name(scene), id).await.map_err(err)?;
            items
                .set_enabled(SetEnabled { scene: SceneId::Name(scene), item_id: id, enabled: !enabled })
                .await
                .map_err(err)
        }
        other => Err(format!("comando OBS sconosciuto: {other}")),
    }
}
