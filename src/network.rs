use super::*;
pub(super) fn network(
    id: usize,
    world: WorldProfile,
    features: (bool, bool),
    tx: SyncSender<Event>,
    rx: Receiver<Command>,
) {
    let result = (|| -> io::Result<()> {
        let mut stream = Transport::connect_profile(&world, Duration::from_secs(8))?;
        tx.send(Event::Connected(id)).ok();
        let mut telnet = Telnet::default();
        let mut echo = false;
        telnet.set_features(features.0, features.1);
        let mut pending = Vec::<u8>::new();
        let mut buf = [0; 8192];
        loop {
            if pending.len() > 1024 * 1024 {
                return Err(io::Error::other("Output queue full"));
            }
            loop {
                let command = match rx.try_recv() {
                    Ok(c) => c,
                    Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                    Err(_) => break,
                };
                match command {
                    Command::Send(data) => pending.extend(data),
                    Command::Resize(w, h) => {
                        pending.extend(telnet.resize(w, h));
                    }
                    Command::Close => return Ok(()),
                }
            }
            if !pending.is_empty() {
                match stream.write(&pending) {
                    Ok(0) => {
                        return Err(io::Error::new(
                            io::ErrorKind::WriteZero,
                            "connection closed",
                        ));
                    }
                    Ok(n) => {
                        pending.drain(..n);
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e),
                }
            }
            match stream.read(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    let out = telnet.feed(&buf[..n]);
                    let now_echo = telnet.remote_enabled(mushr::protocol::ECHO);
                    if now_echo != echo {
                        echo = now_echo;
                        let _ = tx.send(Event::Echo(id, echo));
                    }
                    if let Some(error) = out.protocol_error {
                        return Err(io::Error::other(error));
                    }
                    pending.extend(out.reply);
                    for m in out.gmcp {
                        if tx.send(Event::Gmcp(id, m.package, m.payload)).is_err() {
                            return Ok(());
                        }
                    }
                    for chunk in out.data.chunks(8192) {
                        if tx.send(Event::Data(id, chunk.to_vec())).is_err() {
                            return Ok(());
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e),
            }
            thread::sleep(Duration::from_millis(4));
        }
    })();
    let message = match result {
        Ok(()) => "Disconnected".to_owned(),
        Err(e) => e.to_string(),
    };
    let _ = tx.send(Event::Closed(id, message));
}

pub(super) fn features(store: &ConfigStore, id: &str) -> Result<(bool, bool)> {
    mushr::config::protocols::features(store, id).map_err(|e| e.to_string())
}
pub(super) fn configure(store: &ConfigStore, args: &str) -> Result<String> {
    let mut map = mushr::config::protocols::load(store).map_err(|e| e.to_string())?;
    let parts = mushr::automation::parse_command(args).map_err(|e| e.to_string())?;
    let [id, gmcp, mccp] = parts.as_slice() else {
        return Err("Enter a world name or *, then on/off for GMCP and MCCP2".into());
    };
    let flag = |x: &str| match x {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("Use on or off"),
    };
    let worlds = store.load_worlds().map_err(|e| e.to_string())?;
    let id = mushr::profiles::world_id(&worlds, id)?;
    map.insert(id, (flag(gmcp)?, flag(mccp)?));
    mushr::config::protocols::save(store, &map).map_err(|e| e.to_string())?;
    Ok("Protocol settings saved for new connections".into())
}
