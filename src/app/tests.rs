use std::path::Path;
use std::time::Duration;

use super::open::GZ_MODAL_DELAY;
use super::preferences::PREFS_PAGES;
use super::table::{DEFAULT_LOOK, cell_job, highlighted_job};
use super::*;
use crate::config::favorites::{FavNode, Favorite};
use crate::config::settings::SavedTab;
use crate::i18n::tf;
use crate::log::filter::{self, FilterState};
use crate::tab::FILTER_DEBOUNCE;
use crate::test_util::tmp;

/// App with the built-in profiles and default settings. Not
/// `load_profiles()`: tests must not write (nor migrate) the user's real
/// profiles.json.
fn test_harness() -> LogViewerApp {
    LogViewerApp::from_parts(
        profile::builtin_profiles(),
        Settings::default(),
        FavoritesFile::default(),
        egui::Context::default(),
    )
}

fn write_lines(path: &Path, n: usize, tag: &str) {
    std::fs::write(path, format!("2026-01-01 00:00:00 INFO {tag}\n").repeat(n)).unwrap();
}

/// Context with the app style, as in the real app.
fn styled_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    style::apply(&ctx, true);
    ctx
}

#[test]
fn reopening_smaller_file_resets_stale_filter_indices() {
    let mut app = test_harness();
    let a = tmp("reopen_a.log");
    let b = tmp("reopen_b.log");
    write_lines(&a, 7000, "x");
    write_lines(&b, 6484, "y");
    let tx = app.notifier.clone();
    app.tabs[0].open_file(a.clone(), &tx);
    assert_eq!(app.tabs[0].store.len(), 7000);
    // An active filter: indices of file A (up to 6999).
    app.tabs[0].filter.query = "2026".to_string();
    app.tabs[0].mark_filter_changed();
    std::thread::sleep(FILTER_DEBOUNCE);
    app.tabs[0].flush_filter_debounce();
    assert_eq!(app.tabs[0].visible_len(), 7000);
    // Simulates a truncation to file B (smaller) in the same tab.
    let tx = app.notifier.clone();
    app.tabs[0].open_file(b.clone(), &tx);
    let tab = &app.tabs[0];
    assert_eq!(tab.store.len(), 6484);
    assert_eq!(tab.visible_len(), 6484);
    let all_valid = (0..tab.visible_len()).all(|i| {
        tab.visible_row(i)
            .and_then(|idx| tab.store.row(idx))
            .is_some()
    });
    assert!(
        all_valid,
        "stale indices of the previous file after reopening"
    );
    std::fs::remove_file(&a).ok();
    std::fs::remove_file(&b).ok();
}

#[test]
fn opening_second_file_creates_new_tab_and_close_keeps_one() {
    let mut app = test_harness();
    let a = tmp("tabs_a.log");
    let b = tmp("tabs_b.log");
    write_lines(&a, 10, "a");
    write_lines(&b, 20, "b");
    // The first opening reuses the empty tab.
    app.open_path(a.clone(), None);
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.active, 0);
    assert_eq!(app.tabs[0].store.len(), 10);
    // The second opening creates a new tab and activates it.
    app.open_path(b.clone(), None);
    assert_eq!(app.tabs.len(), 2);
    assert_eq!(app.active, 1);
    assert_eq!(app.tabs[1].store.len(), 20);
    // The first one keeps its data.
    assert_eq!(app.tabs[0].store.len(), 10);
    // Closing the active one goes back to the previous one.
    app.close_tab(1);
    assert_eq!(app.tabs.len(), 1);
    assert_eq!(app.active, 0);
    // Closing the last one doesn't leave zero tabs.
    app.close_tab(0);
    assert_eq!(app.tabs.len(), 1);
    assert!(app.tabs[0].is_empty());
    std::fs::remove_file(&a).ok();
    std::fs::remove_file(&b).ok();
}

#[test]
fn session_snapshot_and_restore_reopen_tabs() {
    let mut app = test_harness();
    let a = tmp("session_a.log");
    let b = tmp("session_b.log");
    write_lines(&a, 3, "a");
    write_lines(&b, 4, "b");
    app.open_path(a.clone(), None);
    app.open_path(b.clone(), None);
    app.tabs[1].custom_pattern = r"^(?P<msg>.*)$".to_string();
    app.tabs[1].apply_custom_pattern();
    app.active = 0;
    let snap = app.session_snapshot();
    assert_eq!(snap.tabs.len(), 2);
    assert_eq!(snap.active_tab, 0);
    // With a profile: only its id; in Custom: the regex.
    assert!(snap.tabs[0].profile_id.is_some() && snap.tabs[0].pattern.is_empty());
    assert_eq!(snap.tabs[1].profile_id, None);
    assert_eq!(snap.tabs[1].pattern, r"^(?P<msg>.*)$");
    // New app with that session (plus a path that no longer exists).
    let mut restored = test_harness();
    restored.settings = snap;
    restored.settings.tabs.insert(
        0,
        SavedTab {
            path: tmp("session_missing.log").display().to_string(),
            profile_id: None,
            pattern: ".*".to_string(),
            fav_id: None,
            alert: String::new(),
        },
    );
    restored.settings.active_tab = 2;
    restored.restore_session();
    assert_eq!(restored.tabs.len(), 2);
    assert_eq!(restored.tabs[0].store.len(), 3);
    assert_eq!(restored.tabs[1].store.len(), 4);
    assert_eq!(restored.tabs[1].compiled.columns, ["msg"]);
    assert_eq!(restored.active, 1);
    std::fs::remove_file(&a).ok();
    std::fs::remove_file(&b).ok();
}

#[test]
fn profile_manager_saves_edits_and_deletes() {
    let mut app = test_harness();
    let n = app.profiles.len();
    app.open_profile_manager();
    assert_eq!(app.profile_manager.selected, Some(0));
    // New profile.
    app.profile_manager.start_new();
    app.profile_manager.name = "Mine".to_string();
    app.profile_manager.pattern = r"^(?P<msg>.*)$".to_string();
    app.pm_save();
    assert_eq!(app.profiles.len(), n + 1);
    assert_eq!(app.profile_manager.selected, Some(n));
    // Repeated name: error and no changes.
    app.pm_select(1);
    app.profile_manager.name = "Mine".to_string();
    app.pm_save();
    assert!(matches!(app.profile_manager.msg, Some((false, _))));
    // Editing the profile in use updates the tab.
    app.pm_select(0);
    app.profile_manager.pattern = r"^(?P<level>\w+) (?P<msg>.*)$".to_string();
    app.pm_save();
    assert_eq!(app.tabs[0].compiled.columns, ["level", "msg"]);
    // Delete the new one.
    app.pm_select(n);
    app.pm_delete();
    assert_eq!(app.profiles.len(), n);
}

#[test]
fn profile_manager_modal_keeps_its_height() {
    let mut app = test_harness();
    app.open_profile_manager();
    let ctx = egui::Context::default();
    let mut heights = Vec::new();
    for _ in 0..8 {
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let ctx = ui.ctx().clone();
            app.profile_manager_ui(&ctx);
        });
        out.textures_delta.clear();
        let rect = ctx.memory(|m| m.area_rect(egui::Id::new("profile_manager")));
        heights.push(rect.expect("the modal wasn't drawn").height());
    }
    let last = heights[heights.len() - 1];
    assert!(
        (heights[3] - last).abs() < 1.0 && last < 1000.0,
        "the modal changes its height: {heights:?}"
    );
}

#[test]
fn default_profile_applies_only_to_logs_without_their_own_regex() {
    let mut app = test_harness();
    let a = tmp("default_a.log");
    let b = tmp("default_b.log");
    write_lines(&a, 2, "a");
    write_lines(&b, 2, "b");
    let syslog = app
        .profiles
        .iter()
        .position(|p| p.name == "Syslog")
        .unwrap();
    app.set_default_profile(Some(syslog));
    // A normal log: opened with the default profile.
    app.open_path(a.clone(), None);
    assert_eq!(app.tabs[0].current_profile(&app.profiles), Some(syslog));
    // A favorite carries its own regex: it is respected.
    let fid = app.favorites.alloc_id();
    app.favorites.roots.push(FavNode::Log {
        id: fid,
        favorite: Favorite {
            pattern: r"^(?P<msg>.*)$".to_string(),
            ..Favorite::new(&b)
        },
    });
    app.open_path(b.clone(), Some(fid));
    assert_eq!(app.tabs[1].compiled.columns, ["msg"]);
    // Renaming the default profile keeps the mark; deleting it removes it.
    app.pm_select(syslog);
    app.profile_manager.name = "My Syslog".to_string();
    app.pm_save();
    assert_eq!(app.settings.default_profile.as_deref(), Some("My Syslog"));
    app.pm_delete();
    assert_eq!(app.settings.default_profile, None);
    std::fs::remove_file(&a).ok();
    std::fs::remove_file(&b).ok();
}

/// Draws only the grid of the active tab `frames` times in a 1000x600
/// window and returns the vertical offset after each frame.
fn render_table(app: &mut LogViewerApp, ctx: &egui::Context, frames: usize) -> Vec<f32> {
    let mut offsets = Vec::new();
    for _ in 0..frames {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 600.0),
            )),
            // Time advances 1/60 s per frame (scroll animations).
            time: Some(ctx.input(|i| i.time) + 1.0 / 60.0),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            app.table_ui(ui, &ctx);
        });
        out.textures_delta.clear();
        offsets.push(app.active_tab().view.last_scroll_y);
    }
    offsets
}

#[test]
fn table_scroll_settles_at_the_bottom() {
    let mut app = test_harness();
    let p = tmp("table_bottom.log");
    write_lines(&p, 3000, "row");
    app.open_path(p.clone(), None);
    let tab = &mut app.tabs[0];
    tab.follow_tail = true;
    tab.view.scroll_to_bottom_req = true;
    let ctx = styled_ctx();
    let offsets = render_table(&mut app, &ctx, 30);
    let tail = &offsets[20..];
    assert!(
        tail.windows(2).all(|w| (w[0] - w[1]).abs() < 0.5),
        "the scroll doesn't settle at the bottom: {tail:?}"
    );
    assert!(tail[0] > 1000.0, "it didn't reach the end: {tail:?}");
    std::fs::remove_file(&p).ok();
}

#[test]
fn autosize_uses_the_same_id_as_the_resize_handle() {
    // If egui_extras changes how it computes the id of the column handle,
    // double clicking to autosize would stop being detected silently.
    let mut app = test_harness();
    let p = tmp("table_ids.log");
    write_lines(&p, 5, "row");
    app.open_path(p.clone(), None);
    let ctx = egui::Context::default();
    let uid = app.tabs[0].uid;
    let mut found = false;
    for _ in 0..3 {
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let ctx = ui.ctx().clone();
            egui::ScrollArea::horizontal()
                .id_salt(("log_hscroll", uid))
                .show(ui, |ui| {
                    let state_id = ui.id().with(egui::IdSalt::new(("log_table", uid)));
                    found |= ctx
                        .read_response(state_id.with("resize_column").with(1))
                        .is_some();
                });
            app.table_ui(ui, &ctx);
        });
        out.textures_delta.clear();
    }
    assert!(found, "the handle of column 1 isn't found");
    std::fs::remove_file(&p).ok();
}

#[test]
fn hidden_columns_are_kept_per_file() {
    let mut app = test_harness();
    let a = tmp("hidden_a.log");
    let b = tmp("hidden_b.log");
    write_lines(&a, 2, "a");
    write_lines(&b, 2, "b");
    app.open_path(a.clone(), None);
    app.set_column_hidden("timestamp", true);
    app.open_path(b.clone(), None);
    assert!(app.tabs[1].hidden_columns.is_empty(), "only in file A");
    // When A is reopened (e.g. in another session) they are hidden again.
    app.close_tab(0);
    app.open_path(a.clone(), None);
    assert!(app.tabs[1].hidden_columns.contains("timestamp"));
    app.set_column_hidden("timestamp", false);
    assert!(app.settings.hidden_columns.is_empty());
    std::fs::remove_file(&a).ok();
    std::fs::remove_file(&b).ok();
}

#[test]
fn profiles_can_be_reordered() {
    let mut app = test_harness();
    let (a, b) = (app.profiles[0].name.clone(), app.profiles[1].name.clone());
    app.active_apply_profile(0);
    app.pm_select(0);
    app.pm_move(-1); // already the first one: not moved
    assert_eq!(app.profiles[0].name, a);
    app.pm_move(1);
    assert_eq!(
        (app.profiles[0].name.clone(), app.profiles[1].name.clone()),
        (b, a)
    );
    assert_eq!(app.profile_manager.selected, Some(1));
    assert_eq!(
        app.tabs[0].current_profile(&app.profiles),
        Some(1),
        "the tab follows its profile"
    );
    app.profile_manager.start_new();
    assert!(
        app.profile_manager.pattern.is_empty(),
        "New leaves the regex empty"
    );
}

#[test]
fn default_profile_applies_to_favorites_without_assigned_profile() {
    let mut app = test_harness();
    let p = tmp("default_fav.log");
    write_lines(&p, 2, "a");
    let syslog = app
        .profiles
        .iter()
        .position(|p| p.name == "Syslog")
        .unwrap();
    app.set_default_profile(Some(syslog));
    // Favorite without an assigned profile: the default profile.
    let fid = app.favorites.alloc_id();
    app.favorites.roots.push(FavNode::Log {
        id: fid,
        favorite: Favorite::new(&p),
    });
    app.open_path(p.clone(), Some(fid));
    assert_eq!(app.tabs[0].current_profile(&app.profiles), Some(syslog));
    // Choosing another profile in that tab assigns it to the favorite (its
    // id, without regex).
    app.active_apply_profile(0);
    let fav = app.favorites.favorite(fid).unwrap();
    assert_eq!(fav.profile_id, Some(app.profiles[0].id));
    assert!(fav.pattern.is_empty());
    std::fs::remove_file(&p).ok();
}

#[test]
fn follow_tail_stays_on_and_reaches_the_end_while_the_log_grows() {
    use std::io::Write;
    let mut app = test_harness();
    let p = tmp("follow_growing.log");
    write_lines(&p, 2000, "initial");
    app.open_path(p.clone(), None);
    let ctx = styled_ctx();
    // The user was at the top and without follow.
    app.tabs[0].follow_tail = false;
    render_table(&mut app, &ctx, 3);
    // Ticks Follow tail (the same as the switch of the top bar does).
    app.tabs[0].follow_tail = true;
    app.tabs[0].view.scroll_to_bottom_req = true;
    let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
    for frame in 0..80 {
        if frame % 2 == 0 {
            // New lines arrive meanwhile.
            for k in 0..5 {
                writeln!(f, "2026-01-01 00:00:01 INFO new {frame} {k}").unwrap();
            }
            f.flush().unwrap();
            app.tabs[0].poll_file_changes();
            app.tabs[0].advance(Duration::from_millis(50));
        }
        render_table(&mut app, &ctx, 1);
        assert!(
            app.tabs[0].follow_tail,
            "Follow tail got unchecked in frame {frame}"
        );
    }
    // Once lines stop arriving, the view ends up stuck at the end.
    render_table(&mut app, &ctx, 40);
    let tab = &app.tabs[0];
    assert!(tab.follow_tail);
    assert!(tab.view.at_bottom, "it isn't at the end");
    std::fs::remove_file(&p).ok();
}

#[test]
fn wheel_up_unchecks_follow_and_wheel_to_the_end_rechecks_it() {
    let mut app = test_harness();
    let p = tmp("follow_wheel.log");
    write_lines(&p, 3000, "row");
    app.open_path(p.clone(), None);
    let ctx = styled_ctx();
    render_table(&mut app, &ctx, 20);
    assert!(app.tabs[0].follow_tail && app.tabs[0].view.at_bottom);
    let wheel = |app: &mut LogViewerApp, dy: f32, frames: usize| {
        for f in 0..frames {
            let mut events = vec![egui::Event::PointerMoved(egui::pos2(500.0, 300.0))];
            if f < frames / 2 {
                events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, dy),
                    modifiers: Default::default(),
                    phase: egui::TouchPhase::Move,
                });
            }
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 600.0),
                )),
                events,
                time: Some(ctx.input(|i| i.time) + 1.0 / 60.0),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let ctx = ui.ctx().clone();
                app.table_ui(ui, &ctx);
            });
            out.textures_delta.clear();
        }
    };
    wheel(&mut app, 3000.0, 30); // up
    assert!(
        !app.tabs[0].follow_tail,
        "going up with the wheel unchecks Follow tail"
    );
    wheel(&mut app, -200_000.0, 60); // down to the end
    assert!(
        app.tabs[0].follow_tail,
        "going back to the end checks it again"
    );
    std::fs::remove_file(&p).ok();
}

#[test]
fn clear_log_modal_stays_narrow_with_long_paths() {
    let mut app = test_harness();
    let dir = tmp("a_folder_with_a_rather_long_name");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("standard_output_aa08a_AdminServer_with_a_long_file_name.log");
    write_lines(&p, 2, "a");
    app.open_path(p.clone(), None);
    app.confirm_truncate = Some(app.tabs[0].uid);
    let ctx = styled_ctx();
    for _ in 0..3 {
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let ctx = ui.ctx().clone();
            app.confirm_truncate_ui(&ctx);
        });
        out.textures_delta.clear();
    }
    let rect = ctx
        .memory(|m| m.area_rect(egui::Id::new("confirm_truncate_modal")))
        .expect("the modal wasn't drawn");
    assert!(rect.width() < 520.0, "too wide: {}", rect.width());
    std::fs::remove_file(&p).ok();
    std::fs::remove_dir(&dir).ok();
}

// Column detector (`log::detect`).
#[test]
fn detect_button_fills_the_profile_manager() {
    let mut app = test_harness();
    app.open_profile_manager();
    app.pm_detect();
    assert!(
        matches!(app.profile_manager.msg, Some((false, _))),
        "no file"
    );
    let p = tmp("detect_custom.log");
    // Own format that isn't among the built-in profiles.
    let lines: String = (0..30)
        .map(|i| format!("2026/09/28 10:15:{i:02} | 10.0.0.{i} | INFO | message {i}\n"))
        .collect();
    std::fs::write(&p, lines).unwrap();
    app.open_path(p.clone(), None);
    app.pm_detect();
    let pm = &app.profile_manager;
    assert_eq!(
        pm.selected, None,
        "it proposes a new profile, without saving it"
    );
    assert!(pm.pattern.contains("(?P<level>"), "{}", pm.pattern);
    assert!(pm.pattern.contains("(?P<ip>"), "{}", pm.pattern);
    assert!(matches!(pm.msg, Some((true, _))));
    let n = app.profiles.len();
    // A log fitting an existing profile: it is selected.
    let q = tmp("detect_spring.log");
    let spring: String = (0..30)
        .map(|i| {
            format!(
                "2026-09-26 10:00:{i:02}.100  INFO 1234 --- [main] com.example.App : step {i}\n"
            )
        })
        .collect();
    std::fs::write(&q, spring).unwrap();
    app.open_path(q.clone(), None);
    app.pm_detect();
    let idx = app.profile_manager.selected.expect("an existing profile");
    assert_eq!(app.profiles[idx].name, "Spring Boot");
    assert_eq!(app.profiles.len(), n, "it doesn't save anything by itself");
    std::fs::remove_file(&p).ok();
    std::fs::remove_file(&q).ok();
}

#[test]
fn save_and_apply_applies_the_profile_to_the_active_tab() {
    let mut app = test_harness();
    app.open_profile_manager();
    app.profile_manager.start_new();
    app.profile_manager.name = "Message only".to_string();
    app.profile_manager.pattern = r"^(?P<msg>.*)$".to_string();
    app.pm_save_and_apply();
    let idx = app
        .profiles
        .iter()
        .position(|p| p.name == "Message only")
        .unwrap();
    assert_eq!(app.tabs[0].current_profile(&app.profiles), Some(idx));
    assert_eq!(app.tabs[0].compiled.columns, ["msg"]);
    assert!(app.tabs[0].view.pending_autofit, "autofit enabled");
    app.tabs[0].view.pending_autofit = false;
    app.settings.autofit_on_open = false;
    app.pm_save_and_apply();
    assert!(!app.tabs[0].view.pending_autofit, "autofit disabled");
    // Invalid regex: neither saved nor applied.
    app.profile_manager.start_new();
    app.profile_manager.name = "Broken".to_string();
    app.profile_manager.pattern = "(".to_string();
    app.pm_save_and_apply();
    assert!(app.profiles.iter().all(|p| p.name != "Broken"));
    assert_eq!(app.tabs[0].current_profile(&app.profiles), Some(idx));
}

#[test]
fn profile_hidden_columns_apply_unless_the_file_has_its_own() {
    let mut app = test_harness();
    app.open_profile_manager();
    app.profile_manager.start_new();
    app.profile_manager.name = "Level and message".to_string();
    app.profile_manager.pattern = r"^(?P<level>\w+) (?P<msg>.*)$".to_string();
    app.profile_manager.hidden.insert("level".to_string());
    // A column that isn't in the regex is not saved.
    app.profile_manager.hidden.insert("ghost".to_string());
    app.pm_save_and_apply();
    let idx = app
        .profiles
        .iter()
        .position(|p| p.name == "Level and message")
        .unwrap();
    assert_eq!(app.profiles[idx].hidden_columns, ["level"]);
    assert!(app.tabs[0].hidden_columns.contains("level"));
    // The file's own choice (grid header) wins over the profile.
    let file = tmp("profile_hidden.log");
    app.tabs[0].current_file = Some(file.clone());
    app.settings
        .hidden_columns
        .insert(file_key(&file), ["msg".to_string()].into_iter().collect());
    app.load_hidden_columns(0);
    assert!(app.tabs[0].hidden_columns.contains("msg"));
    assert!(!app.tabs[0].hidden_columns.contains("level"));
}

#[test]
fn duplicate_tabs_can_be_disabled() {
    let mut app = test_harness();
    let p = tmp("dup_tabs.log");
    std::fs::write(&p, b"line\n").unwrap();
    app.open_path(p.clone(), None);
    app.open_path(p.clone(), None);
    assert_eq!(app.tabs.len(), 2, "duplicates are allowed by default");
    app.settings.allow_duplicate_tabs = false;
    app.active = 0;
    app.spawn_tab_like_active();
    app.open_path(p.clone(), None);
    assert_eq!(app.tabs.len(), 3, "no other tab is created with the log");
    assert_eq!(app.active_tab().current_file.as_deref(), Some(p.as_path()));
    std::fs::remove_file(&p).ok();
}

/// Click held outside the grid (e.g. on the tab strip) while lines arrive:
/// Follow tail must not be turned off on release.
#[test]
fn click_outside_grid_while_lines_arrive_keeps_follow_tail() {
    use std::io::Write as _;
    let mut app = test_harness();
    let p = tmp("follow_click.log");
    write_lines(&p, 3000, "row");
    app.open_path(p.clone(), None);
    app.tabs[0].follow_tail = true;
    app.tabs[0].view.scroll_to_bottom_req = true;
    let ctx = styled_ctx();
    // The grid takes from y=40 down; the click goes at y=10 (outside).
    let outside = egui::pos2(300.0, 10.0);
    let frame = |app: &mut LogViewerApp, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 600.0),
            )),
            time: Some(ctx.input(|i| i.time) + 1.0 / 60.0),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            ui.allocate_space(egui::vec2(1000.0, 40.0));
            app.table_ui(ui, &ctx);
        });
        out.textures_delta.clear();
    };
    let button = |pressed| egui::Event::PointerButton {
        pos: outside,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let append = |n: usize| {
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all("2026-01-01 00:00:00 INFO new\n".repeat(n).as_bytes())
            .unwrap();
    };
    for _ in 0..30 {
        frame(&mut app, vec![]);
    }
    // Lines keep arriving (bursts of varying size, as with a very active log)
    // and halfway there is a click outside the grid.
    for k in 0..120usize {
        append(1 + (k * 37) % 90);
        app.tabs[0].poll_file_changes();
        app.tabs[0].advance(Duration::from_millis(50));
        let events = match k % 12 {
            3 => vec![egui::Event::PointerMoved(outside), button(true)],
            8 => vec![button(false)],
            _ => vec![],
        };
        frame(&mut app, events);
        assert!(
            app.tabs[0].follow_tail,
            "Follow tail got turned off in frame {k}"
        );
    }
    std::fs::remove_file(&p).ok();
}

/// Multiline records: variable-height rows; Follow tail still reaches the
/// end and the content measures what their lines add up to.
#[test]
fn multiline_rows_are_tall_and_scroll_to_the_bottom() {
    let mut app = test_harness();
    let p = tmp("table_multiline.log");
    let record = "START message\n  at one\n  at two\n  at three\n";
    std::fs::write(&p, record.repeat(500)).unwrap();
    app.open_path(p.clone(), None);
    app.tabs[0].custom_pattern = r"^START (?P<msg>.*)$".to_string();
    app.tabs[0].apply_custom_pattern();
    let tab = &mut app.tabs[0];
    while tab.pump_job(Duration::from_millis(50)) {}
    assert_eq!(tab.store.len(), 500);
    assert!(tab.store.has_multiline());
    tab.follow_tail = true;
    tab.view.scroll_to_bottom_req = true;
    let ctx = styled_ctx();
    let offsets = render_table(&mut app, &ctx, 40);
    let tail = &offsets[30..];
    assert!(
        tail.windows(2).all(|w| (w[0] - w[1]).abs() < 0.5),
        "the scroll doesn't settle: {tail:?}"
    );
    // 500 rows of 4 lines: much more than 500 rows of one.
    assert!(
        tail[0] > 500.0 * 20.0 * 2.0,
        "rows without extra height: {tail:?}"
    );
    assert!(app.tabs[0].view.at_bottom, "it didn't reach the end");
    std::fs::remove_file(&p).ok();
}

#[test]
fn favorites_multiselect_with_ctrl_and_shift() {
    let mut app = test_harness();
    let ids: Vec<u64> = (0..4)
        .map(|n| {
            let id = app.favorites.alloc_id();
            app.favorites.push_into(
                None,
                FavNode::Log {
                    id,
                    favorite: Favorite::new(Path::new(&format!("C:/f{n}.log"))),
                },
            );
            id
        })
        .collect();
    let click = |app: &mut LogViewerApp, i: usize, ctrl: bool, shift: bool| {
        app.fav.click_log(&app.favorites, ids[i], ctrl, shift);
    };
    let selection = |app: &LogViewerApp| app.fav.selection_in_order(&app.favorites);
    click(&mut app, 0, false, false);
    click(&mut app, 2, false, true);
    assert_eq!(selection(&app), [ids[0], ids[1], ids[2]]);
    // Ctrl removes one and adds another one.
    click(&mut app, 1, true, false);
    click(&mut app, 3, true, false);
    assert_eq!(selection(&app), [ids[0], ids[2], ids[3]]);
    // Normal click: only that one.
    click(&mut app, 1, false, false);
    assert_eq!(selection(&app), [ids[1]]);
}

fn key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }
}

#[test]
fn enter_in_new_folder_modal_creates_the_folder() {
    let mut app = test_harness();
    app.fav.show_folder_modal = true;
    app.fav.name_buf = "New".to_string();
    let ctx = egui::Context::default();
    let frame = |app: &mut LogViewerApp, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            app.folder_modal_ui(&ctx);
        });
        out.textures_delta.clear();
    };
    // First frame: the field takes the focus.
    frame(&mut app, vec![]);
    frame(&mut app, vec![]);
    frame(&mut app, vec![key_event(egui::Key::Enter)]);
    assert!(!app.fav.show_folder_modal, "Enter closes the modal");
    assert!(
        app.favorites.roots.iter().any(|n| n.label() == "New"),
        "and creates the folder"
    );
}

/// Modals are moved by dragging the title bar (from side to side), and only
/// from there.
#[test]
fn modals_can_be_dragged() {
    let mut app = test_harness();
    app.fav.show_folder_modal = true;
    let ctx = egui::Context::default();
    let id = egui::Id::new("new_folder_modal");
    let frame = |app: &mut LogViewerApp, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            app.folder_modal_ui(&ctx);
        });
        out.textures_delta.clear();
    };
    frame(&mut app, vec![]);
    frame(&mut app, vec![]);
    let before = ctx.memory(|m| m.area_rect(id)).expect("modal visible");
    assert!(
        (before.center() - egui::pos2(500.0, 350.0)).length() < 2.0,
        "it starts centered: {before:?}"
    );
    // Press on the title bar, between the text and the ✕, and drag.
    let start = egui::pos2(before.max.x - 80.0, before.min.y + 14.0);
    let end = start + egui::vec2(-150.0, -100.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(
        &mut app,
        vec![egui::Event::PointerMoved(start), button(start, true)],
    );
    for k in 1..=10 {
        let pos = start + (end - start) * (k as f32 / 10.0);
        frame(&mut app, vec![egui::Event::PointerMoved(pos)]);
    }
    frame(&mut app, vec![button(end, false)]);
    frame(&mut app, vec![]);
    let after = ctx.memory(|m| m.area_rect(id)).unwrap();
    let moved = after.min - before.min;
    assert!(
        (moved - egui::vec2(-150.0, -100.0)).length() < 5.0,
        "it didn't move what was dragged: {moved:?}"
    );
    assert!(app.fav.show_folder_modal, "dragging doesn't close it");
    // Dragging from another area (the text field) doesn't move it.
    let field = after.min + egui::vec2(after.width() / 2.0, after.height() / 2.0);
    frame(
        &mut app,
        vec![egui::Event::PointerMoved(field), button(field, true)],
    );
    for k in 1..=5 {
        let pos = field + egui::vec2(10.0 * k as f32, 10.0 * k as f32);
        frame(&mut app, vec![egui::Event::PointerMoved(pos)]);
    }
    frame(
        &mut app,
        vec![button(field + egui::vec2(50.0, 50.0), false)],
    );
    let still = ctx.memory(|m| m.area_rect(id)).unwrap();
    assert!(
        (still.min - after.min).length() < 0.5,
        "only the title moves it"
    );
    frame(&mut app, vec![key_event(egui::Key::Escape)]);
    assert!(!app.fav.show_folder_modal, "Esc closes it");
}

/// Custom in the combo: empty field; when a regex is applied, the favorite
/// saves it; when going back to a profile, only its id. Deleting a profile
/// leaves its logs in Custom with its regex. Reordering doesn't affect them.
#[test]
fn custom_profile_and_favorites_by_id() {
    let mut app = test_harness();
    let p = tmp("custom_fav.log");
    write_lines(&p, 2, "a");
    let fid = app.favorites.alloc_id();
    app.favorites.roots.push(FavNode::Log {
        id: fid,
        favorite: Favorite::new(&p),
    });
    app.open_path(p.clone(), Some(fid));
    // Custom: no regex yet, the favorite doesn't change.
    app.tabs[0].select_custom();
    assert!(app.tabs[0].custom_pattern.is_empty());
    app.active_apply_custom();
    assert!(app.favorites.favorite(fid).unwrap().pattern.is_empty());
    app.tabs[0].custom_pattern = r"^(?P<msg>.*)$".to_string();
    app.active_apply_custom();
    let fav = app.favorites.favorite(fid).unwrap();
    assert_eq!(
        (fav.profile_id, fav.pattern.as_str()),
        (None, r"^(?P<msg>.*)$")
    );
    // A profile: only its id.
    let syslog = app
        .profiles
        .iter()
        .position(|p| p.name == "Syslog")
        .unwrap();
    let syslog_id = app.profiles[syslog].id;
    app.active_apply_profile(syslog);
    let fav = app.favorites.favorite(fid).unwrap();
    assert_eq!(
        (fav.profile_id, fav.pattern.as_str()),
        (Some(syslog_id), "")
    );
    // Reordering the profiles doesn't change the profile of the log.
    app.pm_select(syslog);
    app.pm_move(-1);
    app.open_path(p.clone(), Some(fid));
    assert_eq!(app.active_tab().profile_id, Some(syslog_id));
    // Deleting the profile: tabs and favorite switch to Custom with its regex.
    let syslog_pattern = app.profiles[syslog - 1].pattern.clone();
    app.pm_select(syslog - 1);
    app.pm_delete();
    assert!(app.tabs.iter().all(|t| t.profile_id != Some(syslog_id)));
    let fav = app.favorites.favorite(fid).unwrap();
    assert_eq!((fav.profile_id, &fav.pattern), (None, &syslog_pattern));
    std::fs::remove_file(&p).ok();
}

/// Old configuration (literal regex in favorites and session): the ones
/// belonging to a profile switch to its id; the rest stay in Custom.
#[test]
fn old_config_patterns_become_profile_ids() {
    let mut app = test_harness();
    let uda = app
        .profiles
        .iter()
        .find(|p| p.name == "Logs UDA")
        .unwrap()
        .clone();
    let mut ids = Vec::new();
    for pattern in [uda.pattern.as_str(), r"^(?P<msg>.*)$", ""] {
        let id = app.favorites.alloc_id();
        app.favorites.roots.push(FavNode::Log {
            id,
            favorite: Favorite {
                pattern: pattern.to_string(),
                ..Favorite::new(Path::new("C:/x.log"))
            },
        });
        ids.push(id);
    }
    app.settings.tabs = vec![SavedTab {
        path: "C:/x.log".to_string(),
        profile_id: None,
        pattern: uda.pattern.clone(),
        fav_id: None,
        alert: String::new(),
    }];
    app.migrate_patterns_to_profile_ids();
    let fav = |i: usize| app.favorites.favorite(ids[i]).unwrap().clone();
    assert_eq!(
        (fav(0).profile_id, fav(0).pattern.as_str()),
        (Some(uda.id), "")
    );
    assert_eq!(
        (fav(1).profile_id, fav(1).pattern.as_str()),
        (None, r"^(?P<msg>.*)$")
    );
    assert_eq!((fav(2).profile_id, fav(2).pattern.as_str()), (None, ""));
    assert_eq!(app.settings.tabs[0].profile_id, Some(uda.id));
    assert!(app.settings.tabs[0].pattern.is_empty());
    // In the JSON, the regex only appears in the Custom one.
    let json = serde_json::to_string(&app.favorites).unwrap();
    assert_eq!(json.matches("\"pattern\"").count(), 1, "{json}");
}

/// Two profiles can't have the same name (not even changing case or
/// spaces), nor "Custom".
#[test]
fn profile_names_must_be_unique() {
    let mut app = test_harness();
    app.open_profile_manager();
    let existing = app.profiles[1].name.clone();
    let n = app.profiles.len();
    for name in [
        existing.clone(),
        format!("  {}  ", existing.to_uppercase()),
        "custom".to_string(),
        " ".to_string(),
    ] {
        app.profile_manager.start_new();
        app.profile_manager.name = name.clone();
        app.profile_manager.pattern = r"^(?P<msg>.*)$".to_string();
        assert!(
            app.profile_manager.name_problem(&app.profiles).is_some(),
            "{name:?} should be rejected"
        );
        app.pm_save();
        assert_eq!(app.profiles.len(), n, "{name:?} isn't saved");
    }
    // Renaming a profile to another one's name isn't allowed either; to its
    // own name, it is.
    app.pm_select(0);
    app.profile_manager.name = existing.clone();
    assert!(app.profile_manager.name_problem(&app.profiles).is_some());
    app.pm_select(1);
    assert!(app.profile_manager.name_problem(&app.profiles).is_none());
}

/// The search highlights only the matching text (case-insensitive by
/// default, or the regex), not the whole cell.
#[test]
fn search_highlights_only_the_matching_text() {
    let base = egui::TextFormat::default();
    let mut filter = FilterState {
        query: "err".to_string(),
        ..Default::default()
    };
    let pieces = |filter: &FilterState, cell: &str| {
        let hl = filter::search_regex(filter);
        highlighted_job(cell, base.clone(), hl.as_ref(), DEFAULT_LOOK.highlight, &[])
            .sections
            .iter()
            .filter(|s| s.format.background == DEFAULT_LOOK.highlight)
            .map(|s| cell[s.byte_range.start.0..s.byte_range.end.0].to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pieces(&filter, "Error: ERR 500 on the network"),
        ["Err", "ERR"]
    );
    filter.case_sensitive = true;
    assert!(pieces(&filter, "Error: ERR 500 on the network").is_empty());
    filter.case_sensitive = false;
    filter.query = r"\d+".to_string();
    filter.use_regex = true;
    assert_eq!(pieces(&filter, "code 404 in 12ms"), ["404", "12"]);
    // Invalid regex or empty search: no highlight.
    filter.query = "(".to_string();
    assert!(pieces(&filter, "a(b").is_empty());
    filter.query.clear();
    assert!(pieces(&filter, "abc").is_empty());
}

/// Opening a large log (background read) shows the progress modal if it
/// takes long; Cancel closes the tab.
#[test]
fn opening_a_big_log_shows_progress_and_can_be_cancelled() {
    let mut app = test_harness();
    let p = tmp("open_progress.log");
    write_lines(&p, 40_000, "row"); // ~1.6 MB
    app.settings.bg_read_mb = 1;
    app.tabs[0].bg_read_bytes = 1; // everything in the background
    app.open_path(p.clone(), None);
    let (since, progress) = app.tabs[0].opening_progress().expect("loading in progress");
    assert!(since.elapsed() < GZ_MODAL_DELAY && (0.0..=1.0).contains(&progress));
    app.cancel_opening(app.tabs[0].uid);
    assert!(app.tabs[0].is_empty(), "cancelling closes the tab");
    assert!(app.tabs[0].opening_progress().is_none());
    // Once loading ends, there is no progress to show.
    app.open_path(p.clone(), None);
    while app.tabs[0].pump_job(Duration::from_millis(50)) {}
    assert!(app.tabs[0].opening_progress().is_none());
    std::fs::remove_file(&p).ok();
}

/// A log name that doesn't fit in the panel is cut with "…" on a single
/// line (before, it took several).
#[test]
fn long_favorite_names_are_truncated_to_one_line() {
    let mut app = test_harness();
    let id = app.favorites.alloc_id();
    app.favorites.roots.push(FavNode::Log {
        id,
        favorite: Favorite::new(Path::new(
            "C:/logs/standard_output_ac58a_AdminServer_with_a_very_long_name.log",
        )),
    });
    let ctx = styled_ctx();
    let mut height = 0.0;
    for _ in 0..2 {
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let ctx = ui.ctx().clone();
            ui.allocate_ui(egui::vec2(150.0, 500.0), |ui| {
                app.fav_node_ui(ui, &ctx, id);
                height = ui.min_rect().height();
            });
        });
        out.textures_delta.clear();
    }
    let one_line = ctx.global_style().spacing.interact_size.y;
    assert!(
        height <= one_line + 0.5,
        "it takes {height} px (one line: {one_line})"
    );
}

/// A cell with thousands of lines is drawn truncated (with the notice of
/// the missing ones); normal ones, entirely.
#[test]
fn huge_cells_are_capped() {
    let base = egui::TextFormat::default();
    let lines = |n: usize| {
        (0..n)
            .map(|i| format!("l{i}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let small = lines(5);
    assert_eq!(
        cell_job(&small, base.clone(), None, DEFAULT_LOOK).text,
        small
    );
    let exact = lines(DEFAULT_LOOK.max_lines);
    assert_eq!(
        cell_job(&exact, base.clone(), None, DEFAULT_LOOK).text,
        exact
    );
    let huge = lines(2000);
    let job = cell_job(&huge, base, None, DEFAULT_LOOK);
    assert_eq!(job.text.lines().count(), DEFAULT_LOOK.max_lines + 1);
    assert!(job.text.lines().nth(DEFAULT_LOOK.max_lines - 1) == Some("l199"));
    assert!(
        job.text.ends_with(&tf("grid.more_lines", &[&1800])),
        "{:?}",
        job.text.lines().last()
    );
}

#[test]
fn opening_a_folder_opens_all_its_logs() {
    let mut app = test_harness();
    let a = tmp("folder_a.log");
    let b = tmp("folder_b.log");
    write_lines(&a, 2, "a");
    write_lines(&b, 2, "b");
    let folder = app.favorites.alloc_id();
    let sub = app.favorites.alloc_id();
    let mk = |app: &mut LogViewerApp, path: &Path| {
        let id = app.favorites.alloc_id();
        FavNode::Log {
            id,
            favorite: Favorite::new(path),
        }
    };
    let log_a = mk(&mut app, &a);
    let log_b = mk(&mut app, &b);
    let missing = mk(&mut app, &tmp("folder_missing.log"));
    app.favorites.roots.push(FavNode::Folder {
        id: folder,
        name: "F".to_string(),
        collapsed: false,
        children: vec![
            log_a,
            FavNode::Folder {
                id: sub,
                name: "S".to_string(),
                collapsed: true,
                children: vec![log_b, missing],
            },
        ],
    });
    assert_eq!(app.favorites.logs_under(folder).len(), 3);
    app.open_fav_folder(folder);
    let opened: Vec<_> = app
        .tabs
        .iter()
        .filter_map(|t| t.current_file.clone())
        .collect();
    assert_eq!(opened, [a.clone(), b.clone()]);
    std::fs::remove_file(&a).ok();
    std::fs::remove_file(&b).ok();
}

/// Opening a log with rotated files next to it asks; "Load the series"
/// opens everything in one tab (the .gz ones decompressed).
#[test]
fn opening_a_log_offers_its_rotated_series() {
    use std::io::Write as _;
    let mut app = test_harness();
    let dir = std::env::temp_dir().join(format!("lv_app_series_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cur = dir.join("app.log");
    std::fs::write(&cur, "2026-01-01 00:00:02 INFO three\n").unwrap();
    std::fs::write(dir.join("app.log1"), "2026-01-01 00:00:01 INFO two\n").unwrap();
    let gz_file = std::fs::File::create(dir.join("app.log2.gz")).unwrap();
    let mut enc = flate2::write::GzEncoder::new(gz_file, flate2::Compression::default());
    enc.write_all(b"2026-01-01 00:00:00 INFO one\n").unwrap();
    enc.finish().unwrap();
    assert!(app.offer_rotated(&cur, None));
    let pending = app.pending_rotated.take().unwrap();
    assert_eq!(pending.siblings.len(), 2);
    app.open_series(pending, true);
    let tab = &app.tabs[0];
    assert_eq!(tab.store.len(), 3);
    assert_eq!(tab.store.row(0).unwrap().cell(2), "one");
    assert!(app.next_prefix.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// With wrapping, long messages take several lines (the row grows) and
/// Follow tail still reaches the end.
#[test]
fn wrapped_last_column_makes_rows_taller() {
    let mut app = test_harness();
    app.settings.wrap_last_col = true;
    let p = tmp("wrap.log");
    let long = "word ".repeat(80);
    std::fs::write(&p, format!("2026-01-01 00:00:00 INFO {long}\n").repeat(200)).unwrap();
    app.open_path(p.clone(), None);
    app.tabs[0].follow_tail = true;
    app.tabs[0].view.scroll_to_bottom_req = true;
    let ctx = styled_ctx();
    let offsets = render_table(&mut app, &ctx, 40);
    let view = &app.tabs[0].view;
    assert!(view.last_col_width > 0.0);
    assert_eq!(view.wrap_lines.len(), 200, "all of them measured");
    assert!(
        view.wrap_lines.iter().all(|&n| n > 1),
        "{:?}",
        &view.wrap_lines[..3]
    );
    let tail = &offsets[30..];
    assert!(
        tail.windows(2).all(|w| (w[0] - w[1]).abs() < 0.5),
        "{tail:?}"
    );
    assert!(view.at_bottom);
    std::fs::remove_file(&p).ok();
}

/// Dropping files: on the favorites panel they are added; outside, opened.
#[test]
fn dropped_files_go_to_favorites_or_open_by_position() {
    let mut app = test_harness();
    let p = tmp("drop.log");
    write_lines(&p, 2, "a");
    app.fav.panel_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(200.0, 600.0),
    ));
    app.handle_dropped(vec![p.clone()], Some(egui::pos2(50.0, 100.0)));
    assert!(app.favorites.contains_path(&p));
    assert!(
        app.tabs[0].current_file.is_none(),
        "dropped on the panel it isn't opened"
    );
    app.handle_dropped(
        vec![p.clone(), std::env::temp_dir()],
        Some(egui::pos2(600.0, 100.0)),
    );
    assert_eq!(app.tabs[0].current_file.as_deref(), Some(p.as_path()));
    assert_eq!(app.tabs.len(), 1, "folders are ignored");
    std::fs::remove_file(&p).ok();
}

/// The Preferences modal doesn't grow frame after frame (in any group).
#[test]
fn prefs_modal_keeps_its_height() {
    let mut app = test_harness();
    app.prefs.open = true;
    let ctx = egui::Context::default();
    for page in 0..PREFS_PAGES.len() {
        app.prefs.page = page;
        let mut heights = Vec::new();
        for _ in 0..10 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let ctx = ui.ctx().clone();
                app.prefs_modal_ui(&ctx);
            });
            out.textures_delta.clear();
            let rect = ctx.memory(|m| m.area_rect(egui::Id::new("prefs_modal")));
            heights.push(rect.expect("the modal wasn't drawn").height());
        }
        let last = heights[heights.len() - 1];
        assert!(
            (heights[4] - last).abs() < 1.0 && last < 900.0,
            "group {page}: the modal changes its height: {heights:?}"
        );
    }
}

/// Dragging the edge of the minimap changes its width, within its limits.
#[test]
fn minimap_width_is_changed_by_dragging_its_edge() {
    let mut app = test_harness();
    let p = tmp("minimap_edge.log");
    write_lines(&p, 50, "a");
    app.open_path(p.clone(), None);
    let ctx = styled_ctx();
    let frame = |app: &mut LogViewerApp, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 500.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            app.grid_area_ui(ui, &ctx);
        });
        out.textures_delta.clear();
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    // Drags the edge from where it is to `x`; returns the resulting width.
    let drag = |app: &mut LogViewerApp, x: f32| {
        let start = egui::pos2(600.0 - app.settings.minimap_width - 2.0, 250.0);
        let end = egui::pos2(x, 250.0);
        frame(app, vec![egui::Event::PointerMoved(start)]);
        frame(app, vec![button(start, true)]);
        for k in 1..=5 {
            let pos = start + (end - start) * (k as f32 / 5.0);
            frame(app, vec![egui::Event::PointerMoved(pos)]);
        }
        frame(app, vec![button(end, false)]);
        frame(app, vec![]);
        app.settings.minimap_width
    };
    frame(&mut app, vec![]);
    frame(&mut app, vec![]);
    assert_eq!(app.settings.minimap_width, 80.0);
    assert_eq!(drag(&mut app, 478.0), 120.0);
    // A quarter of the width at most: beyond it, it would be hidden.
    assert_eq!(drag(&mut app, 100.0), 150.0);
    assert_eq!(drag(&mut app, 599.0), 30.0);
    // And back from the minimum.
    assert_eq!(drag(&mut app, 518.0), 80.0);
    std::fs::remove_file(&p).ok();
}

/// The names of the tabs (and their ✕) are at the same height.
#[test]
fn tab_titles_are_aligned() {
    let mut app = test_harness();
    let a = tmp("tab_align_a.log");
    let b = tmp("tab_align_bb.log");
    write_lines(&a, 2, "a");
    write_lines(&b, 2, "b");
    app.open_path(a.clone(), None);
    app.open_path(b.clone(), None);
    let ctx = styled_ctx();
    for _ in 0..3 {
        let mut out = ctx.run_ui(Default::default(), |ui| {
            app.tabs_strip_ui(ui);
        });
        out.textures_delta.clear();
    }
    // The clickable parts of the tabs: name and ✕ of each one (the buttons
    // on the right are left out by their position).
    let rects: Vec<egui::Rect> = ctx.viewport(|vp| {
        vp.prev_pass
            .widgets
            .layers()
            .flat_map(|(_, ws)| ws.iter())
            .filter(|w| w.sense.senses_click() && w.rect.left() < 2000.0)
            .map(|w| w.rect)
            .collect()
    });
    assert_eq!(rects.len(), 4, "{rects:?}");
    let (title_a, close_a, title_b, close_b) = (rects[0], rects[1], rects[2], rects[3]);
    assert!(
        (title_a.center().y - title_b.center().y).abs() < 0.5,
        "{rects:?}"
    );
    assert!(
        (close_a.center().y - close_b.center().y).abs() < 0.5,
        "{rects:?}"
    );
    assert!(
        (title_a.center().y - close_a.center().y).abs() < 0.5,
        "name and ✕ centered"
    );
    std::fs::remove_file(&a).ok();
    std::fs::remove_file(&b).ok();
}

#[test]
fn tabs_can_be_reordered() {
    let mut app = test_harness();
    let paths: Vec<_> = (0..3).map(|n| tmp(&format!("reorder_{n}.log"))).collect();
    for p in &paths {
        write_lines(p, 1, "x");
        app.open_path(p.clone(), None);
    }
    app.active = 1;
    let names =
        |app: &LogViewerApp| -> Vec<String> { app.tabs.iter().map(|t| t.title()).collect() };
    let before = names(&app);
    // The first one to the end; the active one (1) stays active.
    app.move_tab(0, 3);
    assert_eq!(
        names(&app),
        [before[1].clone(), before[2].clone(), before[0].clone()]
    );
    assert_eq!(app.active_tab().title(), before[1]);
    // The last one to the start.
    app.move_tab(2, 0);
    assert_eq!(names(&app), before);
    app.move_tab(1, 1);
    app.move_tab(1, 2);
    assert_eq!(
        names(&app),
        before,
        "dropping it in its place doesn't move it"
    );
    for p in &paths {
        std::fs::remove_file(p).ok();
    }
}

/// With "Autofit the columns on open", the level column ends up fitted to
/// its content (narrower than the default width).
#[test]
fn columns_are_autofitted_on_open() {
    let mut app = test_harness();
    app.settings.autofit_on_open = true;
    let p = tmp("autofit.log");
    write_lines(&p, 20, "x");
    app.open_path(p.clone(), None);
    assert!(app.tabs[0].view.pending_autofit);
    let ctx = styled_ctx();
    render_table(&mut app, &ctx, 5);
    assert!(!app.tabs[0].view.pending_autofit, "it was applied");
    assert!(app.tabs[0].view.autosize.is_none(), "and it finished");
    std::fs::remove_file(&p).ok();
}

/// Rectangles of the texts drawn in a frame that are exactly `text`.
fn text_rects(shapes: &[egui::epaint::ClippedShape], text: &str) -> Vec<egui::Rect> {
    fn visit(shape: &egui::Shape, text: &str, out: &mut Vec<egui::Rect>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| visit(s, text, out)),
            egui::Shape::Text(t) if t.galley.text() == text => out.push(t.visual_bounding_rect()),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in shapes {
        visit(&s.shape, text, &mut out);
    }
    out
}

/// The Columns menu stays open when clicking on its switches, and the columns
/// left are fitted to their content.
#[test]
fn columns_menu_stays_open_and_refits_the_columns() {
    let mut app = test_harness();
    app.settings.autofit_on_open = false;
    let p = tmp("columns_menu.log");
    write_lines(&p, 20, "x");
    app.open_path(p.clone(), None);
    let ctx = styled_ctx();
    // A frame with the controls and the grid; returns what was drawn.
    let frame = |app: &mut LogViewerApp, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            app.controls_ui(ui, &ctx);
            app.table_ui(ui, &ctx);
        });
        out.textures_delta.clear();
        out.shapes
    };
    let click = |app: &mut LogViewerApp, pos: egui::Pos2| {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(app, vec![egui::Event::PointerMoved(pos)]);
        frame(app, vec![button(true)]);
        frame(app, vec![button(false)]);
        for _ in 0..4 {
            frame(app, vec![]);
        }
        frame(app, vec![])
    };
    // Width of the level column: from its title to the one of the message
    // (the titles are drawn before the menu, on top of the grid).
    let level_width = |shapes: &[egui::epaint::ClippedShape]| {
        let x = |name| text_rects(shapes, name)[0].left();
        x("msg") - x("level")
    };
    for _ in 0..3 {
        frame(&mut app, vec![]);
    }
    let shapes = frame(&mut app, vec![]);
    let before = level_width(&shapes);
    assert!(before > 100.0, "default width: {before}");
    let menu = icons::with(icons::COLUMNS, &t("filter.columns_menu"));
    let shapes = click(&mut app, text_rects(&shapes, &menu)[0].center());
    assert!(egui::Popup::is_any_open(&ctx), "the menu opens");
    // The switch of the menu: the last text with that name.
    let entry = *text_rects(&shapes, "timestamp").last().unwrap();
    let shapes = click(&mut app, entry.center());
    assert!(app.tabs[0].hidden_columns.contains("timestamp"));
    assert!(egui::Popup::is_any_open(&ctx), "still open after a change");
    let after = level_width(&shapes);
    assert!(after < before - 20.0, "fitted: {before} -> {after}");
    // A second change without opening it again.
    let shapes = click(&mut app, entry.center());
    assert!(app.tabs[0].hidden_columns.is_empty(), "shown again");
    assert!(egui::Popup::is_any_open(&ctx));
    assert!(level_width(&shapes) < before - 20.0);
    // A click outside closes it.
    click(&mut app, egui::pos2(1100.0, 650.0));
    assert!(!egui::Popup::is_any_open(&ctx));
    std::fs::remove_file(&p).ok();
}
