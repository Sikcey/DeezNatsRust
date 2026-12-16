use super::{is_song_selection, Command, Snapshot};
use crate::catalog::{Entry, Provider};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

pub(crate) const DEEZER_FLOW: &str = "_deezer_flow";
pub(crate) const RESUME_POSITION: &str = "_resume_position_ms";
const SPOTIFY_STATION: &str = "spotify_station";
const SOURCE_FIELDS: &[&str] = &[
    crate::style_mix::MARKER,
    DEEZER_FLOW,
    SPOTIFY_STATION,
    "queue_context_name",
    "spotify_context_name",
    "_youtube_radio",
    "_youtube_flow",
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Checkpoint {
    version: u8,
    track: Entry,
    position_ms: u64,
}

impl Checkpoint {
    fn source<'a>(snapshot: &'a Snapshot, key: &str) -> Option<&'a serde_json::Value> {
        snapshot
            .queue
            .get(snapshot.queue_index)
            .filter(|entry| entry.id == snapshot.now.id && entry.kind == snapshot.now.kind)
            .and_then(|entry| entry.raw.get(key))
            .or_else(|| snapshot.now.raw.get(key))
    }

    fn capture(snapshot: &Snapshot) -> Self {
        let mut track = snapshot.now.clone();
        track.duration = snapshot.duration.max(track.duration);
        let mut raw = serde_json::Map::new();
        for &key in SOURCE_FIELDS {
            if let Some(value) = Self::source(snapshot, key) {
                raw.insert(key.into(), value.clone());
            }
        }
        if let Some(kind) = track
            .raw
            .pointer("/youtube/kind")
            .and_then(serde_json::Value::as_str)
        {
            raw.insert("youtube".into(), serde_json::json!({ "kind": kind }));
        }
        track.raw = raw.into();
        Self {
            version: 1,
            position_ms: snapshot.position,
            track,
        }
    }

    fn read(path: &Path) -> Option<Self> {
        let record: Self = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        (record.version == 1
            && record.track.playable()
            && !record.track.id.is_empty()
            && record.track.raw.is_object())
        .then_some(record)
    }

    fn write(&self, path: &Path) -> Result<(), String> {
        std::fs::create_dir_all(path.parent().ok_or("Missing playback data directory")?)
            .map_err(|error| error.to_string())?;
        crate::session::atomic_write(
            path,
            &serde_json::to_vec(self).map_err(|error| error.to_string())?,
        )
    }
}

fn scope(snapshot: &Snapshot) -> Option<(Provider, String)> {
    if !snapshot.connected {
        return None;
    }
    let account = crate::catalog::string(&snapshot.account, &["userId", "id"]);
    (!account.is_empty()).then_some((snapshot.provider, account))
}

struct Seek {
    track: Entry,
    position_ms: u64,
    epoch: u64,
    started: Instant,
}

#[derive(Default)]
pub(super) struct Resume {
    scope: Option<(Provider, String)>,
    path: Option<PathBuf>,
    saved: Option<Checkpoint>,
    latest: Option<Checkpoint>,
    pending: HashMap<PathBuf, Checkpoint>,
    preview: bool,
    seek: Option<Seek>,
    closed: bool,
}

impl Resume {
    fn bind(&mut self, snapshot: &Snapshot) {
        let scope = scope(snapshot);
        if self.scope == scope {
            return;
        }
        if let (Some(path), Some(record)) = (self.path.take(), self.latest.take()) {
            if Some(&record) != self.saved.as_ref() {
                self.pending.insert(path, record);
            }
        }
        self.saved = None;
        self.preview = false;
        self.seek = None;
        if let Some((provider, ref account)) = scope {
            self.path = crate::storage::data_dir().ok().map(|dir| {
                let key = Sha256::digest(account.as_bytes());
                dir.join("playback-resume")
                    .join(format!("{provider:?}-{key:x}.json"))
            });
            self.saved = self.path.as_deref().and_then(Checkpoint::read);
            self.latest = self
                .path
                .as_ref()
                .and_then(|path| self.pending.remove(path));
            self.preview = self.record().is_some() && snapshot.state != "Playing";
        }
        self.scope = scope;
    }

    fn record(&self) -> Option<&Checkpoint> {
        self.latest.as_ref().or(self.saved.as_ref())
    }

    pub(super) fn command(
        &mut self,
        command: Result<Command, mpsc::RecvTimeoutError>,
        snapshot: &Snapshot,
        epoch: u64,
    ) -> Result<Command, mpsc::RecvTimeoutError> {
        if self.closed {
            return command;
        }
        self.bind(snapshot);
        if let Ok(cmd) = &command {
            if self.preview
                && matches!(
                    cmd,
                    Command::Toggle | Command::SetPlaying(true) | Command::PlayQueueIndex(0)
                )
            {
                let record = self.record().expect("preview has a saved track");
                let position = record.position_ms;
                let mut track = record.track.clone();
                if snapshot.provider == Provider::Spotify
                    && snapshot.autoplay
                    && track.kind == "track"
                    && track.raw[SPOTIFY_STATION].is_null()
                {
                    track.raw[SPOTIFY_STATION] = serde_json::json!({
                        "name":"DZTrackMixJSON", "args":[track.id]
                    });
                }
                self.preview = false;
                if snapshot.provider == Provider::Deezer {
                    if position != 0 {
                        self.seek = Some(Seek {
                            track: track.clone(),
                            position_ms: position,
                            epoch,
                            started: Instant::now(),
                        });
                    }
                    return Ok(Command::PlayEntry(Box::new(track), Vec::new()));
                }
                let queue = vec![track.clone()];
                track.raw[RESUME_POSITION] = position.into();
                return Ok(Command::PlayEntry(Box::new(track), queue));
            }
            if is_song_selection(cmd)
                || matches!(
                    cmd,
                    Command::Next
                        | Command::Previous
                        | Command::Stop
                        | Command::Logout
                        | Command::Login(_)
                        | Command::LoginSaved
                        | Command::SwitchProvider(_)
                        | Command::Seek(_)
                        | Command::SeekMs(_)
                )
            {
                self.preview = false;
                self.seek = None;
            }
        }
        command
    }

    pub(super) fn take_deezer_seek(&mut self, snapshot: &Snapshot, epoch: u64) -> Option<u64> {
        let seek = self.seek.as_ref()?;
        if seek.epoch != epoch || seek.started.elapsed() >= Duration::from_secs(20) {
            self.seek = None;
            return None;
        }
        if snapshot.state == "Playing"
            && snapshot.now.id == seek.track.id
            && snapshot.now.kind == seek.track.kind
        {
            return self.seek.take().map(|seek| seek.position_ms);
        }
        None
    }

    pub(super) fn publish(&mut self, snapshot: &Snapshot, updates: &mpsc::SyncSender<Snapshot>) {
        if self.closed {
            return;
        }
        self.bind(snapshot);
        if self.scope.is_some()
            && self.seek.is_none()
            && matches!(snapshot.state.as_str(), "Playing" | "Paused")
            && (!self.preview || snapshot.state == "Playing")
            && !snapshot.now.id.is_empty()
            && snapshot.now.playable()
        {
            self.preview = false;
            let track_changed = self.record().is_none_or(|old| {
                old.track.id != snapshot.now.id || old.track.kind != snapshot.now.kind
            });
            if track_changed {
                self.latest = Some(Checkpoint::capture(snapshot));
                self.flush();
            } else if let Some(latest) = &mut self.latest {
                if SOURCE_FIELDS
                    .iter()
                    .any(|&key| latest.track.raw.get(key) != Checkpoint::source(snapshot, key))
                {
                    *latest = Checkpoint::capture(snapshot);
                } else {
                    latest.position_ms = snapshot.position;
                }
            } else {
                self.latest = Some(Checkpoint::capture(snapshot));
            }
        }
        let mut display = snapshot.clone();
        if let Some(record) = self.record().filter(|_| self.preview) {
            display.now = record.track.clone();
            display.title = display.now.title.clone();
            display.position = record.position_ms;
            display.duration = display.now.duration;
            display.state = "Paused".into();
            display.queue = Arc::new(vec![display.now.clone()]);
            display.queue_index = 0;
        }
        let _ = updates.try_send(display);
    }

    pub(super) fn close(&mut self) {
        self.flush();
        for (path, record) in self.pending.drain() {
            if let Err(error) = record.write(&path) {
                Self::log_write_error(&error);
            }
        }
        self.closed = true;
    }

    fn log_write_error(error: &str) {
        crate::spotify_diagnostics::record(
            "playback.checkpoint.write.error",
            crate::spotify_diagnostics::error_kind(error),
        );
    }

    fn flush(&mut self) {
        if let (Some(record), Some(path)) = (
            self.latest
                .as_ref()
                .filter(|record| Some(*record) != self.saved.as_ref()),
            &self.path,
        ) {
            match record.write(path) {
                Ok(()) => self.saved = Some(record.clone()),
                Err(error) => Self::log_write_error(&error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(provider: Provider) -> Snapshot {
        Snapshot {
            connected: true,
            account: serde_json::json!({"id":"listener"}),
            provider,
            position: 4000,
            duration: 180_000,
            state: "Playing".into(),
            now: Entry {
                id: "first".into(),
                kind: "track".into(),
                title: "First".into(),
                raw: serde_json::json!({"_youtube_flow":"focus","unrelated":"omitted"}),
                ..Entry::default()
            },
            ..Snapshot::default()
        }
    }

    #[test]
    fn writes_on_track_change_and_close_only() {
        let folder = std::env::temp_dir().join(format!("deeznats-resume-{}", std::process::id()));
        let path = folder.join("checkpoint.json");
        let mut state = snapshot(Provider::YouTube);
        let mut resume = Resume {
            scope: scope(&state),
            path: Some(path.clone()),
            ..Resume::default()
        };
        let (tx, _rx) = mpsc::sync_channel(1);

        resume.publish(&state, &tx);
        state.position = 60_000;
        resume.publish(&state, &tx);
        let first = Checkpoint::read(&path).unwrap();
        assert_eq!(first.position_ms, 4000);
        assert_eq!(
            first.track.raw,
            serde_json::json!({"_youtube_flow":"focus"})
        );

        state.now.id = "second".into();
        state.position = 0;
        resume.publish(&state, &tx);
        assert_eq!(Checkpoint::read(&path).unwrap().track.id, "second");
        state.position = 91_000;
        resume.publish(&state, &tx);
        resume.close();
        assert_eq!(Checkpoint::read(&path).unwrap().position_ms, 91_000);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn publishes_paused_track_and_resumes_only_on_play() {
        let playing = snapshot(Provider::YouTube);
        let idle = Snapshot {
            now: Entry::default(),
            state: "Stopped".into(),
            ..playing.clone()
        };
        let mut resume = Resume {
            scope: scope(&idle),
            saved: Some(Checkpoint::capture(&playing)),
            preview: true,
            ..Resume::default()
        };
        let (tx, rx) = mpsc::sync_channel(1);
        resume.publish(&idle, &tx);
        let preview = rx.recv().unwrap();
        assert_eq!(preview.state, "Paused");
        assert_eq!(preview.now.id, "first");
        assert_eq!(preview.position, 4000);
        assert!(matches!(
            resume.command(Ok(Command::Volume(30)), &idle, 1),
            Ok(Command::Volume(30))
        ));
        let Ok(Command::PlayEntry(item, queue)) = resume.command(Ok(Command::Toggle), &idle, 1)
        else {
            panic!("Play should use the checkpoint");
        };
        assert_eq!(item.raw[RESUME_POSITION], 4000);
        assert_eq!(queue[0].raw["_youtube_flow"], "focus");
        assert!(queue[0].raw[RESUME_POSITION].is_null());
    }
}
