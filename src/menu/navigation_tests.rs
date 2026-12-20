use super::tests::{action, test_app};
use super::*;

#[test]
fn appearance_groups_and_counter_toggles_remain_available() {
    let (mut app, _rx, root) = test_app();
    app.menu("Settings");
    open_form(&mut app, "Appearance");
    let page = app.overlay.as_ref().unwrap();
    let lines = dashboard_lines(page);
    for heading in ["Accent color", "Status bar", "Dimensions"] {
        assert!(
            lines
                .iter()
                .any(|(index, text)| index.is_none() && text == heading)
        );
    }

    for label in ["Online", "Idle", "Typed"] {
        let page = app.overlay.as_ref().unwrap();
        let index = page
            .items
            .iter()
            .position(|(text, _)| text.starts_with(label))
            .unwrap();
        let lines = dashboard_lines(page);
        let start = dashboard_start(page, &lines, app.size.1 as usize - 5);
        let row = lines
            .iter()
            .position(|(item, _)| *item == Some(index))
            .unwrap();
        if label == "Online" {
            app.key(Key::Mouse(3, 2 + row - start, 0, false)).unwrap();
        } else {
            app.key(action("down")).unwrap();
            app.key(action("enter")).unwrap();
        }
        let page = app.overlay.as_ref().unwrap();
        assert_eq!(page.title, "Appearance");
        assert_eq!(page.index, index);
        assert!(page.items[index].0.contains("Off"));
    }
    let (_, _, _, _, _, online, idle, typed) = app.store.load_appearance();
    assert_eq!((online, idle, typed), (false, false, false));
    app.key(action("esc")).unwrap();
    assert_eq!(app.overlay.as_ref().unwrap().title, "Settings");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn counter_commands_toggle_independently_and_save() {
    let (mut app, _rx, root) = test_app();
    app.local("online off").unwrap();
    app.local("idle").unwrap();
    assert!(!app.show_online);
    assert!(!app.show_idle);
    assert!(app.show_typed);
    app.local("typed OFF").unwrap();
    assert!(!app.show_typed);
    assert!(app.local("typed invalid").is_err());
    app.local("online ON").unwrap();
    let (_, _, _, _, _, online, idle, typed) = app.store.load_appearance();
    assert_eq!((online, idle, typed), (true, false, false));
    app.local("typed").unwrap();
    assert!(app.show_typed);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn control_arrows_switch_connections_in_tab_order() {
    let (mut app, _rx, root) = test_app();
    for port in [1, 2, 3] {
        app.quick(&format!("127.0.0.1:{port}")).unwrap();
    }
    assert_eq!(app.active, 2);

    // Terminal input can arrive one byte at a time.
    for byte in b"\x1b[1;5D" {
        let keys = app.controls.feed(&[*byte], false);
        app.keys(keys);
    }
    assert_eq!(app.active, 1);
    for (sequence, expected) in [
        (b"\x1b[1;5D".as_slice(), 0),
        (b"\x1b[1;5D".as_slice(), 2),
        (b"\x1b[1;5C".as_slice(), 0),
        (b"\x1b[1;5C".as_slice(), 1),
        (b"\x1b[1;5C".as_slice(), 2),
    ] {
        let keys = app.controls.feed(sequence, false);
        app.keys(keys);
        assert_eq!(app.active, expected);
    }
    let _ = std::fs::remove_dir_all(root);
}

fn open_form(app: &mut App, name: &str) -> String {
    let o = app.overlay.as_mut().expect("menu remains open");
    let index = o.items.iter().position(|(label, _)| label == name).unwrap();
    o.index = index;
    o.sidebar = false;
    let choice = o.items[index].1.clone();
    app.choose(choice).unwrap();
    name.to_owned()
}

fn assert_return(app: &App, name: String) {
    let o = app.overlay.as_ref().expect("return to originating menu");
    assert_eq!(o.title, "Worlds");
    assert!(o.dashboard);
    assert!(!o.sidebar);
    assert_eq!(o.items[o.index].0, name);
}

fn fill(app: &mut App, values: &[&str]) {
    for value in values {
        if !value.is_empty() {
            app.key(Key::Paste((*value).into())).unwrap();
        }
        app.key(action("tab")).unwrap();
    }
    for _ in 0..=values.len() {
        app.key(action("up")).unwrap();
    }
    app.key(action("enter")).unwrap();
}

#[test]
fn profile_actions_return_to_refreshed_worlds_dashboard() {
    let (mut app, _rx, root) = test_app();
    app.menu("Menu");
    let add = open_form(&mut app, "Add world");
    fill(&mut app, &["Town", "localhost", "4201", "tls"]);
    assert_return(&app, add);
    assert!(
        app.overlay
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(label, _)| label.contains("Town"))
    );

    let edit = "Town II".to_owned();
    app.overlay.as_mut().unwrap().index = 1;
    app.overlay.as_mut().unwrap().sidebar = false;
    app.key(Key::Text('e')).unwrap();
    app.key(Key::Paste(" II".into())).unwrap();
    app.key(action("up")).unwrap();
    app.key(action("enter")).unwrap();
    assert_return(&app, edit);
    assert!(
        app.overlay
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(label, _)| label.contains("Town II"))
    );

    let add_character = open_form(&mut app, "Add character");
    assert_eq!(app.overlay.as_ref().unwrap().title, "Select world");
    app.key(action("enter")).unwrap();
    for value in ["Alice", "", "", "", ""] {
        if !value.is_empty() {
            app.key(Key::Paste(value.into())).unwrap();
        }
        app.key(action("tab")).unwrap();
    }
    for _ in 0..3 {
        app.key(action("tab")).unwrap();
    }
    app.key(action("enter")).unwrap();
    assert_return(&app, add_character);

    assert_eq!(
        app.store.load_worlds().unwrap()[0].characters[0].username,
        "Alice"
    );
    app.overlay.as_mut().unwrap().index = 1;
    let edit_character = "  └─ Alice II".to_owned();
    app.key(action("down")).unwrap(); // Select Alice in Town
    app.key(Key::Text('e')).unwrap();
    app.key(Key::Paste(" II".into())).unwrap();
    app.key(action("up")).unwrap();
    app.key(action("enter")).unwrap();
    assert_return(&app, edit_character);
    assert_eq!(
        app.store.load_worlds().unwrap()[0].characters[0].name,
        "Alice II"
    );

    app.key(action("delete")).unwrap();
    assert_eq!(
        app.overlay.as_ref().unwrap().title,
        "Delete Town II / Alice II?"
    );
    app.key(action("enter")).unwrap(); // Cancel
    app.key(action("delete")).unwrap();
    app.key(action("down")).unwrap();
    app.key(action("enter")).unwrap();
    assert!(app.store.load_worlds().unwrap()[0].characters.is_empty());

    app.overlay.as_mut().unwrap().index = 1;
    app.key(action("delete")).unwrap();
    app.key(action("down")).unwrap();
    app.key(action("enter")).unwrap();
    assert!(app.store.load_worlds().unwrap().is_empty());
    assert!(
        !app.overlay
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(label, _)| label.contains("Town II"))
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn add_character_selects_saved_world_and_handles_empty_catalog() {
    let (mut app, _rx, root) = test_app();
    app.menu("Worlds");
    open_form(&mut app, "Add character");
    assert_eq!(app.overlay.as_ref().unwrap().items[0].0, "No worlds saved");
    app.key(action("enter")).unwrap();
    assert_eq!(app.overlay.as_ref().unwrap().title, "Worlds");

    profiles::manage(&app.store, "world add alpha Alpha localhost 4201").unwrap();
    profiles::manage(&app.store, "world add beta Beta localhost 4202").unwrap();
    open_form(&mut app, "Add character");
    app.key(action("down")).unwrap();
    app.key(action("enter")).unwrap();
    assert!(app.overlay.as_ref().unwrap().title.contains("Beta"));
    app.key(Key::Paste("Alice".into())).unwrap();
    app.key(action("tab")).unwrap();
    app.key(Key::Paste("AliceLogin".into())).unwrap();
    app.key(action("up")).unwrap();
    app.key(action("up")).unwrap();
    app.key(action("enter")).unwrap();
    let worlds = app.store.load_worlds().unwrap();
    assert!(
        worlds
            .iter()
            .find(|w| w.id == "alpha")
            .unwrap()
            .characters
            .is_empty()
    );
    let beta = worlds.iter().find(|w| w.id == "beta").unwrap();
    assert_eq!(beta.characters[0].name, "Alice");
    assert_eq!(beta.characters[0].username, "AliceLogin");
    assert_eq!(app.overlay.as_ref().unwrap().title, "Worlds");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn list_worlds_shows_world_tree_including_empty_worlds() {
    let (mut app, _rx, root) = test_app();
    app.menu("Worlds");
    assert!(
        !app.overlay
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(label, _)| label == "List worlds")
    );

    for command in [
        "world add alpha Alpha localhost 4201",
        "world add beta Beta localhost 4202",
        "world add gamma Gamma localhost 4203",
        "character add alpha hero Hero hero",
        "character add alpha mage Mage mage",
        "character add gamma hero Hero hero",
    ] {
        profiles::manage(&app.store, command).unwrap();
    }
    app.menu("Worlds");
    let overlay = app.overlay.as_ref().unwrap();
    let rows: Vec<_> = overlay
        .items
        .iter()
        .filter(|(_, c)| matches!(c, Choice::WorldEntry(..)))
        .map(|(label, _)| label.as_str())
        .collect();
    assert_eq!(
        rows,
        [
            "Alpha",
            "  ├─ Hero",
            "  └─ Mage",
            "Beta",
            "Gamma",
            "  └─ Hero"
        ]
    );

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn list_worlds_connects_selected_world_or_character() {
    let (mut app, _rx, root) = test_app();
    for command in [
        "world add alpha Alpha localhost 1",
        "character add alpha hero Hero hero",
    ] {
        profiles::manage(&app.store, command).unwrap();
    }
    for character in [false, true] {
        app.menu("Worlds");
        app.overlay.as_mut().unwrap().index = 1;
        app.overlay.as_mut().unwrap().sidebar = false;
        if character {
            app.key(action("down")).unwrap();
        }
        app.key(action("enter")).unwrap();
        let session = app.sessions.last().expect("selected entry opens a session");
        assert_eq!(session.profile.world.id, "alpha");
        assert_eq!(
            session.profile.character.as_ref().map(|c| c.id.as_str()),
            character.then_some("hero")
        );
        let _ = session.tx.try_send(Command::Close);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn list_worlds_edit_key_opens_selected_world() {
    let (mut app, _rx, root) = test_app();
    profiles::manage(&app.store, "world add alpha Alpha localhost 4201").unwrap();
    app.menu("Worlds");
    app.overlay.as_mut().unwrap().index = 1;
    app.overlay.as_mut().unwrap().sidebar = false;
    app.key(Key::Text('e')).unwrap();
    assert!(app.overlay.as_ref().unwrap().fields.is_some());
    app.key(Key::Paste(" II".into())).unwrap();
    app.key(action("up")).unwrap();
    app.key(action("enter")).unwrap();
    assert_eq!(app.store.load_worlds().unwrap()[0].name, "Alpha II");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_world_selection_reuses_connected_and_disconnected_tabs() {
    let (mut app, _rx, root) = test_app();
    profiles::manage(&app.store, "world add alpha Alpha localhost 1").unwrap();
    profiles::manage(&app.store, "character add alpha hero Hero hero").unwrap();
    let world = || Choice::WorldEntry("alpha".into(), None);
    let hero = || Choice::WorldEntry("alpha".into(), Some("hero".into()));
    app.choose(world()).unwrap();
    app.choose(hero()).unwrap();
    assert_eq!(app.sessions.len(), 2);
    assert_eq!(app.active, 1);

    for connected in [false, true] {
        for session in &mut app.sessions {
            session.connected = connected;
            session.disconnected = !connected;
        }
        for (index, entry) in [world(), hero()].into_iter().enumerate() {
            app.menu("Worlds");
            app.choose(entry).unwrap();
            assert_eq!(app.sessions.len(), 2);
            assert_eq!(app.active, index);
            assert!(app.overlay.is_none());
            assert_eq!(app.sessions[index].disconnected, !connected);
        }

        app.menu("Connections");
        let menu = app.overlay.as_mut().unwrap();
        menu.sidebar = false;
        menu.index = 0;
        app.key(action("enter")).unwrap();
        assert_eq!(app.active, 0);
        assert_eq!(app.sessions.len(), 2);
        assert_eq!(app.sessions[0].disconnected, !connected);
    }
    for session in &app.sessions {
        let _ = session.tx.try_send(Command::Close);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn settings_configuration_actions_are_under_advanced() {
    let (mut app, _rx, root) = test_app();
    app.menu("Settings");
    let menu = app.overlay.as_ref().unwrap();
    let lines = dashboard_lines(menu);
    let header = lines
        .iter()
        .position(|(index, label)| index.is_none() && label == "Advanced")
        .unwrap();
    assert_eq!(
        lines[header + 1..]
            .iter()
            .map(|(_, label)| label.as_str())
            .collect::<Vec<_>>(),
        [
            "Export configuration backup",
            "Import configuration backup",
            "Reset to factory settings"
        ]
    );
    assert!(app.frame().0.join("\n").contains("Advanced"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn scrollback_settings_are_available_in_settings_only() {
    let (mut app, _rx, root) = test_app();
    app.menu("Panes");
    assert!(
        !app.overlay
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(label, _)| { label == "Scrollback" || label == "Scrollback settings" })
    );
    app.menu("Settings");
    open_form(&mut app, "Scrollback settings");
    // Without a connection the global persistence preference can still be edited.
    for _ in 0..3 {
        app.key(action("backspace")).unwrap();
    }
    app.key(Key::Paste("on".into())).unwrap();
    app.key(action("tab")).unwrap();
    app.key(action("enter")).unwrap();
    assert!(app.store.load_settings().unwrap().persist_scrollback);
    assert_eq!(app.overlay.as_ref().unwrap().title, "Settings");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn scrollback_settings_edit_active_limit_and_keep_pane_command_compatible() {
    let (mut app, _rx, root) = test_app();
    app.quick("127.0.0.1:1").unwrap();
    app.local("pane limit 750").unwrap();
    assert_eq!(app.current().unwrap().panes.scrollback_limit(), 750);
    app.menu("Settings");
    open_form(&mut app, "Scrollback settings");
    for _ in 0..3 {
        app.key(action("backspace")).unwrap();
    }
    app.key(Key::Paste("on".into())).unwrap();
    app.key(action("tab")).unwrap();
    for _ in 0..3 {
        app.key(action("backspace")).unwrap();
    }
    app.key(Key::Paste("900".into())).unwrap();
    app.key(action("tab")).unwrap();
    app.key(action("enter")).unwrap();
    assert!(app.store.load_settings().unwrap().persist_scrollback);
    assert_eq!(app.current().unwrap().panes.scrollback_limit(), 900);
    assert_eq!(app.overlay.as_ref().unwrap().title, "Settings");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn scrollback_limit_follows_active_profile_while_persistence_is_global() {
    let (mut app, _rx, root) = test_app();
    for command in [
        "world add alpha Alpha localhost 1",
        "world add beta Beta localhost 2",
    ] {
        profiles::manage(&app.store, command).unwrap();
    }
    let (_, profile) = profiles::list(&app.store)
        .into_iter()
        .find(|(_, profile)| profile.world.id == "alpha")
        .unwrap();
    app.open_target(
        profile,
        SessionTarget::World {
            world_id: "alpha".into(),
            character_id: None,
        },
        OpenMode::Restore { disconnected: true },
    )
    .unwrap();
    app.local("pane limit 750").unwrap();
    app.menu("Settings");
    open_form(&mut app, "Scrollback settings");
    for _ in 0..3 {
        app.key(action("backspace")).unwrap();
    }
    app.key(Key::Paste("on".into())).unwrap();
    app.key(action("tab")).unwrap();
    for _ in 0..3 {
        app.key(action("backspace")).unwrap();
    }
    app.key(Key::Paste("800".into())).unwrap();
    app.key(action("tab")).unwrap();
    app.key(action("enter")).unwrap();
    assert!(app.store.load_settings().unwrap().persist_scrollback);
    let alpha = Panes::new(&app.store, Some("alpha"), None).unwrap();
    let beta = Panes::new(&app.store, Some("beta"), None).unwrap();
    assert_eq!(alpha.scrollback_limit(), 800);
    assert_eq!(beta.scrollback_limit(), 10_000);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn clear_saved_scrollback_requires_confirmation() {
    for active in [false, true] {
        let (mut app, _rx, root) = test_app();
        let mut settings = app.store.load_settings().unwrap();
        settings.persist_scrollback = true;
        app.store.save_settings(&settings).unwrap();
        if active {
            profiles::manage(&app.store, "world add alpha Alpha localhost 1").unwrap();
            let (_, profile) = profiles::list(&app.store).into_iter().next().unwrap();
            app.open_target(
                profile,
                SessionTarget::World {
                    world_id: "alpha".into(),
                    character_id: None,
                },
                OpenMode::Restore { disconnected: true },
            )
            .unwrap();
        }
        let history_dir = app.store.paths.history_directory();
        let mut fixture = Panes::new(&app.store, Some("fixture"), None).unwrap();
        fixture
            .open_scrollback(&SessionTarget::World {
                world_id: "fixture".into(),
                character_id: None,
            })
            .unwrap();
        fixture.line(Vec::new());
        fixture.flush_scrollback().unwrap();
        drop(fixture);
        let scrollback = std::fs::read_dir(&history_dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("scrollback-")
            })
            .unwrap();
        let commands = history_dir.join("alpha.history");
        std::fs::write(&commands, b"saved commands").unwrap();

        let open_clear = |app: &mut App| {
            app.menu("Settings");
            open_form(app, "Scrollback settings");
            // Move past the fields and Save to the clear button.
            for _ in 0..if active { 3 } else { 2 } {
                app.key(action("tab")).unwrap();
            }
            app.key(action("enter")).unwrap();
            assert!(
                app.overlay
                    .as_ref()
                    .unwrap()
                    .items
                    .iter()
                    .any(|(label, _)| { label == "Clear saved scrollback" })
            );
        };
        open_clear(&mut app);
        app.key(action("enter")).unwrap(); // Cancel is selected initially.
        assert!(scrollback.exists());
        open_clear(&mut app);
        app.key(action("down")).unwrap();
        app.key(action("enter")).unwrap();
        assert!(!scrollback.exists());
        assert_eq!(std::fs::read(commands).unwrap(), b"saved commands");
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn appearance_dimension_forms_render_on_enter() {
    let (mut app, _rx, root) = test_app();
    app.menu("Appearance");
    for (label, initial, value) in [
        ("Input height", "1", "3"),
        ("Input width", "80", "72"),
        ("Output width", "80", "95"),
    ] {
        let page = app.overlay.as_mut().unwrap();
        page.index = page
            .items
            .iter()
            .position(|(text, _)| text.starts_with(label))
            .unwrap();
        app.key(action("enter")).unwrap();
        let (rows, cursor) = app.frame();
        assert!(rows[1].contains(label));
        assert!(rows[cursor.unwrap().1].contains(initial));
        for _ in initial.chars() {
            app.key(action("backspace")).unwrap();
        }
        for ch in value.chars() {
            app.key(Key::Text(ch)).unwrap();
        }
        app.key(action("enter")).unwrap();
        app.frame();
        app.key(action("enter")).unwrap();
        let page = app.overlay.as_ref().unwrap();
        assert_eq!(page.title, "Appearance");
        assert!(page.items[page.index].0.contains(value));
    }
    let (_, _, height, output, input, ..) = app.store.load_appearance();
    assert_eq!((height, input, output), (3, 72, 95));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn nested_form_returns_to_appearance_and_keeps_settings_parent() {
    let (mut app, _rx, root) = test_app();
    app.menu("Settings");
    open_form(&mut app, "Appearance");
    open_form(&mut app, "Input height  1 row");
    app.key(action("backspace")).unwrap();
    app.key(Key::Text('3')).unwrap();
    app.key(action("tab")).unwrap();
    app.key(action("enter")).unwrap();
    assert_eq!(app.input_height, 3);
    let menu = app.overlay.as_ref().unwrap();
    assert_eq!(menu.title, "Appearance");
    assert_eq!(menu.items[menu.index].0, "Input height  3 rows");
    for label in [
        "Input height  3 rows",
        "Input width   80 columns",
        "Output width  80 columns",
    ] {
        for key in ["left", "right"] {
            app.key(action(key)).unwrap();
            let menu = app.overlay.as_ref().unwrap();
            assert_eq!(menu.items[menu.index].0, label);
            assert_eq!(
                (app.input_height, app.input_width, app.output_width),
                (3, 80, 80)
            );
        }
        app.key(action("down")).unwrap();
    }
    app.key(action("esc")).unwrap();
    assert_eq!(app.overlay.as_ref().unwrap().title, "Settings");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn unchanged_edits_and_results_return_to_their_origin() {
    let (mut app, _rx, root) = test_app();
    profiles::manage(&app.store, "world add Town localhost 4201").unwrap();
    app.menu("Worlds");
    app.overlay.as_mut().unwrap().index = 1;
    app.overlay.as_mut().unwrap().sidebar = false;
    app.key(Key::Text('e')).unwrap();
    for key in ["up", "enter"] {
        app.key(action(key)).unwrap();
    }
    assert_eq!(app.notice, "No changes");
    assert_eq!(app.overlay.as_ref().unwrap().title, "Worlds");
    app.key(action("esc")).unwrap();
    app.menu("Settings");
    open_form(&mut app, "Show settings");
    for key in ["right", "tab", "enter"] {
        app.key(action(key)).unwrap();
    }
    assert_eq!(app.overlay.as_ref().unwrap().title, "Details");
    app.key(action("esc")).unwrap();
    let menu = app.overlay.as_ref().unwrap();
    assert_eq!(menu.title, "Settings");
    assert_eq!(menu.items[menu.index].0, "Show settings");
    app.key(action("esc")).unwrap();
    assert!(app.overlay.is_none());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn add_character_saves_logging_override() {
    let (mut app, _rx, root) = test_app();
    profiles::manage(&app.store, "world add Home localhost 4201").unwrap();
    app.menu("Worlds");
    open_form(&mut app, "Add character");
    app.key(action("enter")).unwrap();
    app.key(Key::Paste("Hero".into())).unwrap();
    for key in ["up", "up", "left"] {
        app.key(action(key)).unwrap();
    }
    let screen = app.frame().0.join("\n");
    assert!(screen.contains("Logging") && screen.contains("Filename"));
    app.key(action("tab")).unwrap();
    app.key(Key::Paste("hero logs".into())).unwrap();
    for _ in 0..6 {
        app.key(action("tab")).unwrap();
    }
    app.key(action("enter")).unwrap();
    let worlds = app.store.load_worlds().unwrap();
    let logging = worlds[0].characters[0].logging.as_ref().unwrap();
    assert!(logging.enabled);
    assert_eq!(logging.directory.as_deref(), Some("hero logs"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn character_login_selector_shows_only_relevant_fields() {
    let (mut app, _rx, root) = test_app();
    profiles::manage(&app.store, "world add Home localhost 4201 login=template").unwrap();
    app.menu("Worlds");
    open_form(&mut app, "Add character");
    app.key(action("enter")).unwrap();
    app.key(Key::Paste("Hero".into())).unwrap();
    app.key(action("tab")).unwrap();
    app.key(action("tab")).unwrap();
    app.key(action("tab")).unwrap();
    let screen = app.frame().0.join("\n");
    assert!(screen.contains("‹ manual ›"));
    assert!(!screen.contains("Template") && !screen.contains("Username prompt"));
    app.key(action("right")).unwrap();
    assert!(app.frame().0.join("\n").contains("inherit (template)"));
    app.key(action("right")).unwrap();
    let screen = app.frame().0.join("\n");
    assert!(screen.contains("Template") && !screen.contains("Username prompt"));
    app.key(action("right")).unwrap();
    let screen = app.frame().0.join("\n");
    assert!(
        !screen.contains("Template")
            && screen.contains("Username prompt")
            && screen.contains("Password prompt")
    );
    app.key(action("tab")).unwrap();
    app.key(Key::Paste("Account:".into())).unwrap();
    app.key(action("tab")).unwrap();
    app.key(Key::Paste("Code:".into())).unwrap();
    for _ in 0..4 {
        app.key(action("tab")).unwrap();
    }
    app.key(action("tab")).unwrap();
    app.key(action("enter")).unwrap();
    let worlds = app.store.load_worlds().unwrap();
    let c = &worlds[0].characters[0];
    assert!(c.logging.is_none());
    assert!(c.auto_login);
    assert_eq!(c.login.mode, Some(mushr::config::LoginMode::Prompts));
    assert_eq!(c.login.username_prompt.as_deref(), Some("Account:"));
    assert_eq!(c.login.password_prompt.as_deref(), Some("Code:"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn profile_actions_live_in_worlds_and_configuration_in_settings() {
    let (mut app, _rx, root) = test_app();
    app.menu("Worlds");
    let items = &app.overlay.as_ref().unwrap().items;
    let profile_actions = ["Add world", "Add character"];
    for label in profile_actions {
        assert!(
            items
                .iter()
                .any(|(name, choice)| name == label && matches!(choice, Choice::Form(_, _))),
            "{label}"
        );
    }
    assert!(
        !items
            .iter()
            .any(|(name, _)| name == "Set character password")
    );
    for label in [
        "List worlds",
        "Edit world",
        "Edit character",
        "History settings",
        "Scrollback settings",
        "Delete world",
        "List characters",
        "Delete character",
    ] {
        assert!(!items.iter().any(|(name, _)| name == label), "{label}");
    }

    app.menu("Settings");
    let items = &app.overlay.as_ref().unwrap().items;
    for label in [
        "Appearance",
        "Keyboard shortcuts",
        "Show settings",
        "History settings",
        "Scrollback settings",
    ] {
        assert!(items.iter().any(|(name, _)| name == label), "{label}");
    }
    for label in profile_actions.into_iter().chain([
        "Connection protocols",
        "Set character password",
        "Logging settings",
        "Bind shortcut",
        "Unbind shortcut",
    ]) {
        assert!(!items.iter().any(|(name, _)| name == label), "{label}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn shortcut_editor_captures_before_dispatch_and_confirms_moves() {
    let (mut app, _rx, root) = test_app();
    let send = |app: &mut App, bytes: &[u8]| {
        let keys = app.controls.feed_raw(bytes, true);
        app.keys(keys);
    };
    send(&mut app, b"\x1bOP\r\x1b[21~");
    assert!(app.frame().0.join("").contains("Move F10 from Quit"));
    send(&mut app, b"\x1b");
    assert_eq!(app.controls.binding("f10"), Some("quit"));
    send(&mut app, b"\r\x1b[21~\r");
    assert_eq!(app.controls.binding("f10"), Some("help"));
    assert_eq!(app.controls.binding("f1"), None);
    send(&mut app, b"+\x1b[24~\x1b[3~");
    assert_eq!(app.controls.binding("f12"), None);
    send(&mut app, b"\x1b[B\r\x1bm");
    assert_eq!(app.controls.binding("alt-m"), Some("menu"));
    assert_eq!(app.controls.binding("f2"), None);
    assert!(app.frame().0[0].contains("Alt+M Menu"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn shortcuts_table_selects_and_edits_individual_cells() {
    let (mut app, _rx, root) = test_app();
    app.menu("Keyboard shortcuts");
    let rows = app.frame().0;
    assert!(rows[2].contains("Primary") && rows[2].contains("Secondary"));
    assert!(rows[3].contains("│\x1b[7m F1"));
    app.key(action("right")).unwrap();
    assert!(app.frame().0[3].contains("│\x1b[7m —"));
    app.key(action("enter")).unwrap();
    app.key(Key::Shortcut("alt-k".into())).unwrap();
    assert_eq!(app.controls.keys_for_action("help"), ["f1", "alt-k"]);
    assert!(app.frame().0[3].contains("│\x1b[7m Alt+K"));
    app.key(Key::Mouse(75, 4, 0, false)).unwrap();
    app.key(Key::Shortcut("f12".into())).unwrap();
    assert_eq!(app.controls.keys_for_action("menu"), ["f2", "f12"]);
    app.key(action("delete")).unwrap();
    assert_eq!(app.controls.keys_for_action("menu"), ["f2"]);
    app.size = (32, 10);
    let rows = app.frame().0;
    assert!(rows[2].contains("2nd"));
    for row in &rows[3..8] {
        assert_eq!(
            row.replace("\x1b[7m", "").replace("\x1b[0m", "").width(),
            32
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn text_origin_form_loads_and_updates_the_selected_pane() {
    let (mut app, _rx, root) = test_app();
    app.quick("127.0.0.1:1").unwrap();
    let panes = &mut app.current().unwrap().panes;
    panes.command("pane split v Pages").unwrap();
    panes.command("pane move main").unwrap();
    app.menu("Panes");
    open_form(&mut app, "Text origin");
    assert!(app.frame().0.join("").contains("‹ bottom ›"));
    for key in ["right", "tab", "right", "tab", "enter"] {
        app.key(action(key)).unwrap();
    }
    let panes = &app.current().unwrap().panes;
    assert_eq!(panes.text_origin("Pages"), mushr::panes::TextOrigin::Top);
    assert_eq!(panes.text_origin("main"), mushr::panes::TextOrigin::Bottom);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn trigger_list_shortcuts_follow_the_selected_rule() {
    let (mut app, _rx, root) = test_app();
    app.quick("127.0.0.1:1").unwrap();
    for name in ["alpha", "beta"] {
        app.current()
            .unwrap()
            .panes
            .command(&format!("trigger add {name} literal hello bell \"copy:Chat Room\" case=insensitive suppress=on"))
            .unwrap();
    }
    app.menu("Automation");
    open_form(&mut app, "List triggers");
    app.key(action("enter")).unwrap();
    let press = |app: &mut App, bytes: &[u8]| {
        for byte in bytes {
            let keys = app.controls.feed_raw(&[*byte], false);
            app.keys(keys);
        }
    };
    let rules = |app: &App| app.sessions[app.active].panes.edit_triggers().to_vec();
    press(&mut app, b"\x1b[Bd");
    assert!(
        !rules(&app)
            .iter()
            .find(|r| r.name == "beta")
            .unwrap()
            .enabled
    );
    press(&mut app, b"e\x1b[1;2A");
    assert!(rules(&app).iter().all(|r| r.enabled));
    let first = |app: &App| app.overlay.as_ref().unwrap().items[0].0.clone();
    assert!(first(&app).contains("beta"));
    press(&mut app, b"\x1b[1;2B");
    assert!(first(&app).contains("alpha"));
    press(&mut app, b"\x1b[3~");
    assert_eq!(rules(&app).len(), 1);
    assert_eq!(rules(&app)[0].name, "alpha");
    press(&mut app, b"\r");
    assert!(app.overlay.as_ref().unwrap().fields.is_some());
    let original = rules(&app);
    press(&mut app, b"\t\t\t\t\r");
    assert!(
        app.overlay.as_ref().is_none_or(|o| o.fields.is_none()),
        "{}",
        app.notice
    );
    app.current().unwrap().panes.reload_automation().unwrap();
    assert_eq!(rules(&app), original);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn alias_list_shortcuts_edit_and_toggle_the_selected_alias() {
    let (mut app, _rx, root) = test_app();
    app.quick("127.0.0.1:1").unwrap();
    let panes = &mut app.current().unwrap().panes;
    panes.command("alias add a attack $*").unwrap();
    panes.command("alias add b buy $1").unwrap();
    app.menu("Automation");
    assert!(
        !app.overlay
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(label, _)| label == "Remove alias")
    );
    open_form(&mut app, "List aliases");
    app.key(action("enter")).unwrap();
    let press = |app: &mut App, bytes: &[u8]| {
        let keys = app.controls.feed_raw(bytes, false);
        app.keys(keys);
    };
    press(&mut app, b"\x1b[Bd");
    assert_eq!(
        app.current().unwrap().panes.expand("b hat").unwrap(),
        "b hat"
    );
    press(&mut app, b"\r");
    assert_eq!(app.overlay.as_ref().unwrap().title, "Edit alias");
    press(&mut app, b"\x1b[Fb\t\x1b[F now\t\r");
    let panes = &mut app.current().unwrap().panes;
    panes.reload_automation().unwrap();
    let rules = panes.edit_aliases();
    assert_eq!(rules.len(), 2);
    let edited = rules.iter().find(|r| r.name == "bb").unwrap();
    assert!(!edited.enabled);
    assert_eq!(edited.template, "buy $1 now");
    press(&mut app, b"\x1b[1;2Ae");
    assert_eq!(
        app.current().unwrap().panes.expand("bb hat").unwrap(),
        "buy hat now"
    );
    press(&mut app, b"\x1b[3~");
    let panes = &mut app.current().unwrap().panes;
    panes.reload_automation().unwrap();
    assert_eq!(panes.edit_aliases().len(), 1);
    assert_eq!(panes.expand("a goblin").unwrap(), "attack goblin");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn backup_prompt_keeps_cursor_with_path_and_centers_content() {
    let (mut app, _rx, root) = test_app();
    app.size = (80, 24);
    app.menu("Settings");
    for operation in [BackupAction::Export, BackupAction::Import] {
        app.choose(Choice::BackupPath(operation)).unwrap();
        let (rows, cursor) = app.frame();
        let (x, y) = cursor.expect("path entry has focus");
        assert!(
            (8..18).contains(&y),
            "prompt should be near the vertical center, got {y}"
        );
        let indent = rows[y].find("Path › ").expect("path row");
        let indent_width = rows[y][..indent].width();
        assert_eq!(x, indent_width + "Path › ".width());
        app.key(Key::Paste("folder/my backup.json".into())).unwrap();
        let (rows, cursor) = app.frame();
        let (x, y) = cursor.unwrap();
        assert_eq!(x, indent_width + "Path › folder/my backup.json".width());
        assert!(rows[y].contains("Path › folder/my backup.json"));
        app.key(action("home")).unwrap();
        let (_, cursor) = app.frame();
        assert_eq!(cursor.unwrap().0, indent_width + "Path › ".width());
        app.key(action("esc")).unwrap();
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn empty_backup_path_keeps_focus_and_shows_feedback() {
    let (mut app, _rx, root) = test_app();
    app.size = (80, 24);
    app.menu("Settings");
    app.choose(Choice::BackupPath(BackupAction::Export))
        .unwrap();
    app.key(action("enter")).unwrap();
    let (rows, cursor) = app.frame();
    let (x, y) = cursor.expect("empty path keeps focus");
    let indent = rows[y].find("Path › ").expect("path row");
    assert_eq!(x, rows[y][..indent].width() + "Path › ".width());
    assert!(rows.join("\n").contains("Enter a backup file path"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn backup_prompt_handles_small_terminal_sizes() {
    let (mut app, _rx, root) = test_app();
    app.menu("Settings");
    app.choose(Choice::BackupPath(BackupAction::Import))
        .unwrap();
    for size in [(1, 1), (12, 6), (24, 8), (40, 12)] {
        app.size = size;
        let (rows, cursor) = app.frame();
        assert_eq!(rows.len(), size.1 as usize);
        if let Some((x, y)) = cursor {
            assert!(x < size.0 as usize && y < size.1 as usize);
        }
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn extensionless_export_gets_json_and_legacy_backup_imports() {
    let (mut app, _rx, root) = test_app();
    app.size = (80, 24);
    profiles::manage(&app.store, "world add Town localhost 4201").unwrap();
    let path = root.join("my backup");
    let json_path = root.join("my backup.json");
    app.menu("Settings");
    app.choose(Choice::BackupPath(BackupAction::Export))
        .unwrap();
    app.key(Key::Paste(path.to_string_lossy().into_owned()))
        .unwrap();
    let preview = app.frame().0.join("\n");
    assert!(preview.contains("Save as") && preview.contains("my backup.json"));
    app.key(action("enter")).unwrap();
    assert!(json_path.exists());
    assert!(!path.exists());

    // Backups created by older versions may have no extension.
    std::fs::copy(&json_path, &path).unwrap();
    app.store.save_worlds(&[]).unwrap();
    app.choose(Choice::BackupPath(BackupAction::Import))
        .unwrap();
    app.key(Key::Paste(path.to_string_lossy().into_owned()))
        .unwrap();
    app.key(action("enter")).unwrap();
    app.key(action("down")).unwrap();
    app.key(action("enter")).unwrap();
    assert_eq!(app.store.load_worlds().unwrap().len(), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tab_suggests_a_json_backup_without_replacing_a_typed_path() {
    let (mut app, _rx, root) = test_app();
    app.size = (80, 24);
    app.menu("Settings");
    app.choose(Choice::BackupPath(BackupAction::Export))
        .unwrap();
    assert!(
        app.frame()
            .0
            .join("\n")
            .contains("Tab to use ~/mushr-backup.json")
    );
    app.key(action("tab")).unwrap();
    assert_eq!(
        app.overlay.as_ref().unwrap().edit.text(),
        "~/mushr-backup.json"
    );
    app.key(action("backspace")).unwrap();
    app.key(action("tab")).unwrap();
    assert_eq!(
        app.overlay.as_ref().unwrap().edit.text(),
        "~/mushr-backup.jso"
    );
    let _ = std::fs::remove_dir_all(root);
}

fn select_rule_target(app: &mut App, world: Option<&str>, character: Option<&str>) {
    let choice = app
        .overlay
        .as_ref()
        .unwrap()
        .items
        .iter()
        .find_map(|(_, choice)| match choice {
            Choice::RuleTarget(_, w, c, _)
                if w.as_deref() == world && c.as_deref() == character =>
            {
                Some(choice.clone())
            }
            _ => None,
        })
        .expect("target in tree");
    app.choose(choice).unwrap();
}

#[test]
fn offline_automation_saves_only_to_the_chosen_profile() {
    let (mut app, _rx, root) = test_app();
    for command in [
        "world add alpha Alpha localhost 1",
        "character add alpha hero Hero hero",
        "world add beta Beta localhost 2",
    ] {
        profiles::manage(&app.store, command).unwrap();
    }
    app.menu("Automation");
    for (action_name, character, values) in [
        ("Add alias", None, ["at", "attack $*"]),
        ("Add macro", Some("hero"), ["alt-g", "at guard"]),
    ] {
        open_form(&mut app, action_name);
        select_rule_target(&mut app, Some("alpha"), character);
        for value in values {
            app.key(Key::Paste(value.into())).unwrap();
            app.key(action("tab")).unwrap();
        }
        app.key(action("enter")).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, "Automation");
    }
    app.overlay = None;
    app.local("trigger add alarm literal alert bell").unwrap();
    select_rule_target(&mut app, Some("alpha"), Some("hero"));
    assert!(app.sessions.is_empty());
    let world = Panes::new(&app.store, Some("alpha"), None).unwrap();
    let hero = Panes::new(&app.store, Some("alpha"), Some("hero")).unwrap();
    let other = Panes::new(&app.store, Some("beta"), None).unwrap();
    assert_eq!(hero.expand("at guard").unwrap(), "attack guard");
    assert_eq!(hero.edit_triggers()[0].name, "alarm");
    assert_eq!(
        hero.macro_command_for_key("alt-g").as_deref(),
        Some("at guard")
    );
    assert!(world.edit_triggers().is_empty());
    assert!(world.effective_macros().is_empty());
    assert!(other.effective_aliases().is_empty());
    assert!(other.effective_triggers().is_empty());
    assert!(other.effective_macros().is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn macro_shortcut_expands_alias_and_preserves_draft() {
    let (mut app, _rx, root) = test_app();
    app.quick("127.0.0.1:1").unwrap();
    let session = app.current().unwrap();
    let (tx, rx) = mpsc::sync_channel(2);
    session.tx = tx;
    session.connected = true;
    session.panes.command("alias add at attack $*").unwrap();
    session.panes.command("macro add alt-g at guard").unwrap();
    session.editor.set_text("unfinished");
    let keys = app.controls.feed_raw(b"\x1bg", false);
    app.keys(keys);
    assert!(
        matches!(rx.try_recv(),Ok(Command::Send(bytes)) if bytes==Telnet::encode_command("attack guard"))
    );
    assert_eq!(app.editor().text(), "unfinished");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn connected_session_can_manage_another_profiles_rules() {
    let (mut app, _rx, root) = test_app();
    for command in [
        "world add alpha Alpha localhost 1",
        "character add alpha hero Hero hero",
        "world add beta Beta localhost 2",
        "character add beta mage Mage mage",
    ] {
        profiles::manage(&app.store, command).unwrap();
    }
    app.quick("127.0.0.1:1").unwrap();
    let panes = Panes::new(&app.store, Some("alpha"), Some("hero")).unwrap();
    let session = app.current().unwrap();
    session.panes = panes;
    session.connected = true;
    session.editor.set_text("unfinished");
    session.panes.command("alias add at attack $*").unwrap();
    let session_id = session.id;

    app.menu("Automation");
    assert!(
        !app.overlay
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(label, _)| label == "Rule scope")
    );
    for (name, values) in [
        ("Add alias", ["at", "assault $*"]),
        ("Add macro", ["alt-g", "at guard"]),
    ] {
        open_form(&mut app, name);
        let tree = app.overlay.as_ref().unwrap();
        assert!(tree.items[tree.index].0.contains("Hero"));
        select_rule_target(&mut app, Some("beta"), Some("mage"));
        assert!(app.frame().0[1].contains("Beta / Mage"));
        for value in values {
            app.key(Key::Paste(value.into())).unwrap();
            app.key(action("tab")).unwrap();
        }
        app.key(action("enter")).unwrap();
    }
    Panes::new(&app.store, Some("beta"), Some("mage"))
        .unwrap()
        .command("trigger add alarm literal alert bell")
        .unwrap();
    open_form(&mut app, "List aliases");
    select_rule_target(&mut app, Some("beta"), Some("mage"));
    app.key(action("enter")).unwrap();
    assert_eq!(app.overlay.as_ref().unwrap().title, "Edit alias");
    // Change the template in the edit form.
    app.key(action("tab")).unwrap();
    app.key(action("end")).unwrap();
    app.key(Key::Paste(" now".into())).unwrap();
    app.key(action("tab")).unwrap();
    app.key(action("enter")).unwrap();

    app.key(action("esc")).unwrap();
    app.key(action("esc")).unwrap();
    open_form(&mut app, "List macros");
    select_rule_target(&mut app, Some("beta"), Some("mage"));
    app.key(action("enter")).unwrap();
    assert_eq!(app.overlay.as_ref().unwrap().title, "Edit macro");
    for key in ["tab", "end"] {
        app.key(action(key)).unwrap();
    }
    app.key(Key::Paste(" now".into())).unwrap();
    for key in ["tab", "enter", "esc"] {
        app.key(action(key)).unwrap();
    }
    app.key(action("esc")).unwrap();
    open_form(&mut app, "List triggers");
    select_rule_target(&mut app, Some("beta"), Some("mage"));
    app.key(action("enter")).unwrap();
    assert_eq!(app.overlay.as_ref().unwrap().title, "Edit trigger");
    for key in ["tab", "tab", "end"] {
        app.key(action(key)).unwrap();
    }
    app.key(Key::Paste(" now".into())).unwrap();
    for key in ["tab", "tab", "enter"] {
        app.key(action(key)).unwrap();
    }

    let mage = Panes::new(&app.store, Some("beta"), Some("mage")).unwrap();
    assert_eq!(mage.expand("at guard").unwrap(), "assault guard now");
    assert_eq!(
        mage.macro_command_for_key("alt-g").as_deref(),
        Some("at guard now")
    );
    assert_eq!(mage.edit_triggers()[0].name, "alarm");
    assert!(
        matches!(&mage.edit_triggers()[0].pattern, mushr::automation::TriggerPattern::Literal(p) if p == "alert now")
    );
    let session = app.current().unwrap();
    assert_eq!(session.id, session_id);
    assert!(session.connected);
    assert_eq!(session.editor.text(), "unfinished");
    assert_eq!(session.panes.expand("at guard").unwrap(), "attack guard");
    assert!(session.panes.effective_macros().is_empty());
    assert!(session.panes.effective_triggers().is_empty());

    // A global change made through the other profile's scope picker must
    // refresh the active session's inherited rules without replacing it.
    app.overlay = None;
    app.menu("Automation");
    open_form(&mut app, "Add alias");
    select_rule_target(&mut app, None, None);
    for value in ["globaltest", "look $*"] {
        app.key(Key::Paste(value.into())).unwrap();
        app.key(action("tab")).unwrap();
    }
    app.key(action("enter")).unwrap();
    open_form(&mut app, "Add alias");
    select_rule_target(&mut app, None, None);
    for value in ["at", "global attack $*"] {
        app.key(Key::Paste(value.into())).unwrap();
        app.key(action("tab")).unwrap();
    }
    app.key(action("enter")).unwrap();
    let session = app.current().unwrap();
    assert_eq!(session.id, session_id);
    assert_eq!(session.editor.text(), "unfinished");
    assert_eq!(
        session.panes.expand("globaltest room").unwrap(),
        "look room"
    );
    assert_eq!(session.panes.expand("at guard").unwrap(), "attack guard");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn automation_lists_copy_and_move_rules_using_the_target_tree() {
    for (list, command, kind) in [
        ("List aliases", "alias add test look $*", "alias"),
        (
            "List triggers",
            "trigger add test literal alert bell",
            "trigger",
        ),
        ("List macros", "macro add f12 look", "macro"),
    ] {
        let (mut app, _rx, root) = test_app();
        for command in [
            "world add alpha Alpha localhost 1",
            "character add alpha hero Hero hero",
            "world add beta Beta localhost 2",
        ] {
            profiles::manage(&app.store, command).unwrap();
        }
        app.menu("Automation");
        Panes::new(&app.store, Some("alpha"), None)
            .unwrap()
            .command(command)
            .unwrap();
        open_form(&mut app, list);
        select_rule_target(&mut app, Some("alpha"), None);

        // Cancel leaves the source untouched and returns to the list.
        let list_title = app.overlay.as_ref().unwrap().title.clone();
        app.key(Key::Text('c')).unwrap();
        app.key(action("esc")).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, list_title);

        app.key(Key::Text('c')).unwrap();
        select_rule_target(&mut app, Some("beta"), None);
        assert_eq!(app.overlay.as_ref().unwrap().title, list_title);
        let source = Panes::new(&app.store, Some("alpha"), None).unwrap();
        let destination = Panes::new(&app.store, Some("beta"), None).unwrap();
        let count = |p: &Panes| match kind {
            "alias" => p.edit_aliases().len(),
            "trigger" => p.edit_triggers().len(),
            _ => p.edit_macros().len(),
        };
        assert_eq!(count(&source), 1);
        assert_eq!(count(&destination), 1);

        // A collision and a same-scope transfer must leave both rules intact.
        for (world, character) in [(Some("beta"), None), (Some("alpha"), None)] {
            app.key(Key::Text('m')).unwrap();
            let choice = app
                .overlay
                .as_ref()
                .unwrap()
                .items
                .iter()
                .find_map(|(_, choice)| match choice {
                    Choice::RuleTarget(_, w, c, _)
                        if w.as_deref() == world && c.as_deref() == character =>
                    {
                        Some(choice.clone())
                    }
                    _ => None,
                })
                .unwrap();
            assert!(app.choose(choice).is_err());
            app.key(action("esc")).unwrap();
            assert_eq!(app.overlay.as_ref().unwrap().title, list_title);
        }

        app.key(Key::Text('c')).unwrap();
        select_rule_target(&mut app, None, None);
        let global = Panes::new(&app.store, None, None).unwrap();
        assert_eq!(count(&global), 1);

        app.key(Key::Text('m')).unwrap();
        select_rule_target(&mut app, Some("alpha"), Some("hero"));
        assert_eq!(app.overlay.as_ref().unwrap().title, list_title);
        let source = Panes::new(&app.store, Some("alpha"), None).unwrap();
        let character = Panes::new(&app.store, Some("alpha"), Some("hero")).unwrap();
        let destination = Panes::new(&app.store, Some("beta"), None).unwrap();
        assert_eq!(count(&source), 0);
        assert_eq!(count(&character), 1);
        assert_eq!(count(&destination), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn idle_commands_follow_profile_edits_and_outbound_activity() {
    let (mut app, _events, root) = test_app();
    profiles::manage(&app.store, "world add Home localhost 4201").unwrap();
    profiles::manage(&app.store, "character add Home Hero Hero").unwrap();
    for (_, profile) in profiles::list(&app.store) {
        let target = SessionTarget::World {
            world_id: profile.world.id.clone(),
            character_id: profile.character.as_ref().map(|c| c.id.clone()),
        };
        app.open_target(
            profile,
            target,
            OpenMode::Restore {
                disconnected: false,
            },
        )
        .unwrap();
    }
    let (tx, rx) = mpsc::sync_channel(8);
    for s in &mut app.sessions {
        s.tx = tx.clone();
        s.connected = true;
        s.player.connected();
        s.tick_idle(Instant::now() + Duration::from_secs(3600))
            .unwrap();
    }
    assert!(rx.try_recv().is_err());
    profiles::manage(&app.store, "world edit Home idle_minutes=1 idle_send=look").unwrap();
    app.refresh_idle_settings().unwrap();
    let minute = Duration::from_secs(60);
    app.sessions[1].tick_idle(Instant::now() + minute).unwrap();
    let s = &mut app.sessions[0];
    s.editor.set_text("draft");
    s.tick_idle(s.last_send + minute - Duration::from_millis(1))
        .unwrap();
    assert!(rx.try_recv().is_err());
    s.tick_idle(s.last_send + minute).unwrap();
    assert!(matches!(rx.try_recv(), Ok(Command::Send(b)) if b == Telnet::encode_command("look")));
    assert_eq!(s.editor.text(), "draft");
    s.last_send -= minute;
    s.send("north").unwrap();
    s.tick_idle(Instant::now()).unwrap();
    assert!(matches!(rx.try_recv(), Ok(Command::Send(b)) if b == Telnet::encode_command("north")));
    s.hidden = true;
    s.tick_idle(s.last_send + minute).unwrap();
    s.hidden = false;
    s.connected = false;
    s.tick_idle(s.last_send + minute).unwrap();
    assert!(rx.try_recv().is_err());
    profiles::manage(
        &app.store,
        "character edit Home Hero idle_minutes=2 idle_send=who",
    )
    .unwrap();
    app.refresh_idle_settings().unwrap();
    let hero = &mut app.sessions[1];
    hero.tick_idle(hero.last_send + minute * 2).unwrap();
    assert!(matches!(rx.try_recv(), Ok(Command::Send(b)) if b == Telnet::encode_command("who")));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn rule_actions_choose_scope_and_return_to_automation() {
    let (mut app, _rx, root) = test_app();
    profiles::manage(&app.store, "world add alpha Alpha localhost 1").unwrap();
    profiles::manage(&app.store, "character add alpha hero Hero hero").unwrap();
    app.menu("Automation");
    assert!(
        !app.overlay
            .as_ref()
            .unwrap()
            .items
            .iter()
            .any(|(label, _)| label == "Rule scope")
    );

    for action_name in [
        "List triggers",
        "List aliases",
        "List macros",
        "Add trigger",
        "Add alias",
        "Add macro",
    ] {
        open_form(&mut app, action_name);
        let tree = app.overlay.as_ref().unwrap();
        assert!(tree.items.iter().any(|(label, _)| label.contains("Hero")));
        select_rule_target(&mut app, Some("alpha"), Some("hero"));
        assert_eq!(app.rule_panes().unwrap().edit_scope(), "character");
        app.key(action("esc")).unwrap();
        let tree = app.overlay.as_ref().unwrap();
        assert!(tree.items.iter().any(|(label, _)| label.contains("Global")));
        select_rule_target(&mut app, Some("alpha"), None);
        assert_eq!(app.rule_panes().unwrap().edit_scope(), "world");
        app.key(action("esc")).unwrap();
        app.key(action("esc")).unwrap();
        assert_eq!(app.overlay.as_ref().unwrap().title, "Automation");
    }
    std::fs::remove_dir_all(root).unwrap();
}
