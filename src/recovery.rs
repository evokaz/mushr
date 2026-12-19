use super::Panes;
use crate::{
    config::{SessionTarget, write_json_atomic},
    routing::ScrollbackSnapshot,
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

#[derive(Serialize, Deserialize)]
struct Checkpoint {
    target: SessionTarget,
    output: ScrollbackSnapshot,
}

pub(super) struct Recovery {
    target: SessionTarget,
    path: PathBuf,
    next_save: Instant,
    writer: Option<thread::JoinHandle<io::Result<()>>>,
}

impl Recovery {
    pub(super) fn finish(&mut self) -> io::Result<()> {
        if let Some(writer) = self.writer.take() {
            writer
                .join()
                .map_err(|_| io::Error::other("scrollback writer panicked"))??;
        }
        Ok(())
    }
}

impl Panes {
    pub fn open_scrollback(&mut self, target: &SessionTarget) -> io::Result<()> {
        if !self.store.load_settings()?.persist_scrollback {
            return Ok(());
        }
        // Stable, bounded filename even for long hosts. Verify the full identity on read.
        let key = serde_json::to_vec(target)?
            .iter()
            .fold(0xcbf29ce484222325u64, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
            });
        let path = self
            .store
            .paths
            .history_directory()
            .join(format!("scrollback-{key:016x}.history"));
        self.recovery = Some(Recovery {
            target: target.clone(),
            path: path.clone(),
            next_save: Instant::now(),
            writer: None,
        });
        let bytes = match fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            result => result?,
        };
        let checkpoint: Checkpoint = serde_json::from_slice(&bytes)?;
        if checkpoint.target != *target {
            self.recovery = None;
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "scrollback target mismatch",
            ));
        }
        self.router.restore(checkpoint.output);
        for name in self
            .router
            .spawn_names()
            .map(str::to_owned)
            .collect::<Vec<_>>()
        {
            self.ensure_pane(&name);
        }
        Ok(())
    }
    pub fn tick_scrollback(&mut self, now: Instant) -> io::Result<()> {
        let Some(state) = &mut self.recovery else {
            return Ok(());
        };
        if state.writer.as_ref().is_some_and(|job| !job.is_finished()) {
            return Ok(());
        }
        if let Err(e) = state.finish() {
            self.output_changed = true;
            return Err(e);
        }
        if !self.output_changed || now < state.next_save {
            return Ok(());
        }
        state.next_save = now + Duration::from_secs(5);
        let path = state.path.clone();
        let checkpoint = Checkpoint {
            target: state.target.clone(),
            output: self.router.snapshot(),
        };
        state.writer = Some(
            thread::Builder::new().spawn(move || write_json_atomic(&path, &checkpoint, true))?,
        );
        self.output_changed = false;
        Ok(())
    }

    pub fn discard_scrollback(&mut self) {
        if let Some(mut state) = self.recovery.take() {
            let _ = state.finish();
        }
    }

    pub fn flush_scrollback(&mut self) -> io::Result<()> {
        if let Some(state) = &mut self.recovery {
            if state.finish().is_err() {
                self.output_changed = true;
            }
            if self.output_changed {
                let checkpoint = Checkpoint {
                    target: state.target.clone(),
                    output: self.router.snapshot(),
                };
                write_json_atomic(&state.path, &checkpoint, true)?;
                self.output_changed = false;
            }
        }
        Ok(())
    }
}

impl Drop for Panes {
    fn drop(&mut self) {
        let _ = self.flush_scrollback();
    }
}
