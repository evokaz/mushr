use super::Panes;
use crate::{
    config::{ConfigStore, SessionTarget, write_json_atomic},
    routing::ScrollbackSnapshot,
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    io::Read,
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
    /// Remove recovery checkpoints only. Command history shares the directory.
    pub fn clear_saved_scrollback(store: &ConfigStore) -> io::Result<usize> {
        let directory = store.paths.history_directory();
        let entries = match fs::symlink_metadata(&directory) {
            Ok(meta) if meta.is_dir() => fs::read_dir(directory)?,
            Ok(_) => return Err(io::Error::other("Expected a local history directory")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error),
        };
        let mut removed = 0;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(key) = name
                .to_str()
                .and_then(|name| name.strip_prefix("scrollback-"))
                .and_then(|name| name.strip_suffix(".history"))
            else {
                continue;
            };
            if key.len() == 16
                && key.bytes().all(|byte| byte.is_ascii_hexdigit())
                && entry.file_type()?.is_file()
            {
                // A world named "scrollback" with a hexadecimal character ID
                // can produce the same filename. Check the atomic JSON writer's
                // header without loading potentially large pane buffers.
                const HEADER: &[u8] = b"{\n  \"target\":";
                let mut header = [0; HEADER.len()];
                let mut file = fs::File::open(entry.path())?;
                match file.read_exact(&mut header) {
                    Ok(()) if header == HEADER => {}
                    Ok(()) => continue,
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => continue,
                    Err(e) => return Err(e),
                }
                drop(file);
                fs::remove_file(entry.path())?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Wait for any in-flight checkpoint before deleting saved files.
    pub fn prepare_scrollback_clear(&mut self) {
        if let Some(state) = &mut self.recovery {
            let _ = state.finish();
        }
    }

    /// Keep the live view while excluding existing lines from future saves.
    pub fn scrollback_cleared(&mut self) {
        self.router.forget_saved_lines();
        self.output_changed = false;
        if let Some(state) = &mut self.recovery {
            state.next_save = Instant::now();
        }
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigPaths;

    #[test]
    fn clear_removes_only_checkpoint_files() {
        let root = std::env::temp_dir().join(format!(
            "mushr-clear-scrollback-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = ConfigStore::new(ConfigPaths::new(&root));
        assert_eq!(Panes::clear_saved_scrollback(&store).unwrap(), 0);
        let history = store.paths.history_directory();
        fs::create_dir_all(&history).unwrap();
        for name in [
            "scrollback-0123456789abcdef.history",
            "scrollback-fedcba9876543210.history",
            "scrollback-not-a-checkpoint.history",
            "commands.history",
            "scrollback-0123456789abcdef.history.bak",
        ] {
            write_json_atomic(
                &history.join(name),
                &Checkpoint {
                    target: SessionTarget::World {
                        world_id: "alpha".into(),
                        character_id: None,
                    },
                    output: ScrollbackSnapshot::default(),
                },
                true,
            )
            .unwrap();
        }
        let commands = history.join("scrollback-1111111111111111.history");
        fs::write(&commands, "look\nsay hello\n").unwrap();
        fs::create_dir(history.join("scrollback-0000000000000000.history")).unwrap();
        assert_eq!(Panes::clear_saved_scrollback(&store).unwrap(), 2);
        assert!(commands.exists());
        assert!(history.join("commands.history").exists());
        assert!(history.join("scrollback-not-a-checkpoint.history").exists());
        assert!(
            history
                .join("scrollback-0123456789abcdef.history.bak")
                .exists()
        );
        assert!(history.join("scrollback-0000000000000000.history").is_dir());
        fs::remove_dir_all(root).unwrap();
    }
}
