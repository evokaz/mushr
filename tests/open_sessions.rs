use mushr::config::{ConfigPaths, ConfigStore, OpenSession, OpenSessions, SessionTarget};
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn open_sessions_round_trip_and_default() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "mushr-open-sessions-{}-{stamp}",
        std::process::id()
    ));
    let store = ConfigStore::new(ConfigPaths::new(&root));
    assert_eq!(store.load_open_sessions().unwrap(), OpenSessions::default());
    let sessions = OpenSessions {
        sessions: vec![
            OpenSession {
                target: SessionTarget::World {
                    world_id: "town".into(),
                    character_id: Some("alice".into()),
                },
                disconnected: false,
            },
            OpenSession {
                target: SessionTarget::Quick {
                    host: "example.org".into(),
                    port: 4201,
                    tls: true,
                },
                disconnected: true,
            },
        ],
        active: 1,
    };
    store.save_open_sessions(&sessions).unwrap();
    let reopened = ConfigStore::new(ConfigPaths::new(&root));
    assert_eq!(reopened.load_open_sessions().unwrap(), sessions);
    reopened
        .save_open_sessions(&OpenSessions::default())
        .unwrap();
    assert_eq!(store.load_open_sessions().unwrap(), OpenSessions::default());
    std::fs::remove_dir_all(root).unwrap();
}
