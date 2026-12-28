use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::filtering::SYNC_FILTER_ROWS;
use super::*;
use crate::i18n::tf;
use crate::log::filter::EMPTY_LEVEL;
use crate::log::watcher::FileNotifier;
use crate::log::{gz, timestamp};
use crate::test_util::append;

fn notifier() -> FileNotifier {
    let (tx, _rx) = crossbeam_channel::unbounded();
    FileNotifier::new(tx, egui::Context::default())
}

fn generic_tab() -> Tab {
    Tab::new(profile::compile_profile(&profile::builtin_profiles()[0]).unwrap())
}

fn tmp(name: &str) -> PathBuf {
    crate::test_util::tmp(&format!("tab_{name}"))
}

/// Does what the app does every frame until no work is left.
fn settle(tab: &mut Tab) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        tab.drain_worker_results();
        let loading = tab.pump_job(Duration::MAX);
        let pending = tab.advance(Duration::MAX);
        let debounce = tab.flush_filter_debounce();
        if !loading && !pending && !debounce && !tab.is_filtering() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the tab doesn't finish: {}",
            tab.status
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn visible_raws(tab: &Tab) -> Vec<String> {
    (0..tab.visible_len())
        .map(|i| {
            tab.store
                .row(tab.visible_row(i).unwrap())
                .unwrap()
                .raw()
                .to_string()
        })
        .collect()
}

fn apply_filter_now(tab: &mut Tab) {
    tab.mark_filter_changed();
    tab.filter_edit_at = None; // without waiting for the debounce
    tab.flush_filter_debounce();
}

#[test]
fn profile_change_keeps_partial_line() {
    let p = tmp("partial.log");
    std::fs::write(
        &p,
        b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:01 INFO pa",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    assert_eq!(tab.store.len(), 1);
    tab.custom_pattern = r"^(?P<msg>.*)$".to_string();
    tab.apply_custom_pattern();
    assert!(tab.regex_error.is_none());
    // The end of the line that was halfway when the profile changed arrives.
    append(&p, b"rtial\n");
    tab.poll_file_changes();
    assert_eq!(tab.store.len(), 2);
    assert_eq!(
        tab.store.row(1).unwrap().raw(),
        "2026-01-01 00:00:01 INFO partial"
    );
    std::fs::remove_file(&p).ok();
}

#[test]
fn rotation_to_bigger_file_reloads() {
    let p = tmp("rotate.log");
    std::fs::write(
        &p,
        b"2026-01-01 00:00:00 INFO old 1\n2026-01-01 00:00:00 INFO old 2\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    assert_eq!(tab.store.len(), 2);
    // Rotated: the new file is already bigger than what was read.
    let new: String = (0..5)
        .map(|i| format!("2026-01-02 00:00:00 WARNING new {i}\n"))
        .collect();
    std::fs::write(&p, new).unwrap();
    tab.poll_file_changes();
    assert_eq!(tab.store.len(), 5);
    assert!(tab.store.row(0).unwrap().raw().ends_with("new 0"));
    assert!((0..tab.visible_len()).all(|i| tab.visible_row(i).is_some_and(|r| r < 5)));
    std::fs::remove_file(&p).ok();
}

#[test]
fn worker_filter_covers_rows_appended_meanwhile() {
    let p = tmp("worker.log");
    let n = SYNC_FILTER_ROWS + 20_000;
    let lines: String = (0..n)
        .map(|i| {
            let level = if i % 3 == 0 { "ERROR" } else { "INFO" };
            format!("2026-01-01 00:00:00 {level} n{i}\n")
        })
        .collect();
    std::fs::write(&p, lines).unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    settle(&mut tab);
    tab.filter.level = Some("ERROR".to_string());
    apply_filter_now(&mut tab);
    assert!(tab.in_flight.is_some(), "with many rows the worker filters");
    // Lines arrive while the worker computes: they must not be lost.
    append(
        &p,
        b"2026-01-01 00:00:01 ERROR new\n2026-01-01 00:00:01 INFO other\n",
    );
    tab.poll_file_changes();
    settle(&mut tab);
    let expected: Vec<usize> = (0..tab.store.len())
        .filter(|&i| tab.store.row(i).unwrap().cell(1) == "ERROR")
        .collect();
    let got: Vec<usize> = (0..tab.visible_len())
        .map(|i| tab.visible_row(i).unwrap())
        .collect();
    assert_eq!(got.len(), n.div_ceil(3) + 1);
    assert_eq!(got, expected);
    assert_eq!(
        visible_raws(&tab).last().unwrap(),
        "2026-01-01 00:00:01 ERROR new"
    );
    // Removing the filter shows everything again without recomputing.
    tab.filter.level = None;
    apply_filter_now(&mut tab);
    assert_eq!(tab.visible_len(), tab.store.len());
    std::fs::remove_file(&p).ok();
}

#[test]
fn levels_are_counted_incrementally() {
    let p = tmp("levels.log");
    std::fs::write(
        &p,
        b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:00 ERROR b\n  at stack\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    settle(&mut tab);
    let count = |tab: &mut Tab, level: &str| {
        tab.levels
            .sorted()
            .iter()
            .find(|(l, _)| l == level)
            .map(|(_, n)| *n)
    };
    assert_eq!(count(&mut tab, "INFO"), Some(1));
    assert_eq!(count(&mut tab, EMPTY_LEVEL), Some(1));
    append(
        &p,
        b"2026-01-01 00:00:01 WARNING c\n2026-01-01 00:00:01 INFO d\n",
    );
    tab.poll_file_changes();
    settle(&mut tab);
    assert_eq!(count(&mut tab, "WARNING"), Some(1));
    assert_eq!(count(&mut tab, "INFO"), Some(2));
    std::fs::remove_file(&p).ok();
}

#[test]
fn profile_without_level_clears_level_filter() {
    let p = tmp("clamp.log");
    std::fs::write(
        &p,
        b"2026-01-01 00:00:00 ERROR a\n2026-01-01 00:00:00 INFO b\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    settle(&mut tab);
    tab.filter.level = Some("ERROR".to_string());
    apply_filter_now(&mut tab);
    assert_eq!(tab.visible_len(), 1);
    tab.custom_pattern = r"^(?P<msg>.*)$".to_string();
    tab.apply_custom_pattern();
    settle(&mut tab);
    assert_eq!(tab.filter.level, None);
    assert_eq!(tab.visible_len(), 2);
    std::fs::remove_file(&p).ok();
}

#[test]
fn background_load_and_append_match_sync_semantics() {
    let p = tmp("bg.log");
    std::fs::write(
        &p,
        b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:00 INFO b\n2026-01-01 00:00:00 INFO pa",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.bg_read_bytes = 1; // everything in the background
    tab.open_file(p.clone(), &notifier());
    assert!(tab.is_loading());
    settle(&mut tab);
    assert_eq!(tab.store.len(), 2, "the half line isn't shown");
    assert_eq!(tab.file_len, std::fs::metadata(&p).unwrap().len());
    append(&p, b"rtial\n2026-01-01 00:00:01 WARNING c\n");
    tab.poll_file_changes();
    assert!(tab.is_loading(), "delta >= threshold: in the background");
    settle(&mut tab);
    assert_eq!(
        visible_raws(&tab),
        [
            "2026-01-01 00:00:00 INFO a",
            "2026-01-01 00:00:00 INFO b",
            "2026-01-01 00:00:00 INFO partial",
            "2026-01-01 00:00:01 WARNING c",
        ]
    );
    assert_eq!(tab.file_len, std::fs::metadata(&p).unwrap().len());
    // Rotated to a bigger file: detected and reloaded in the background.
    let new: String = (0..6)
        .map(|i| format!("2026-01-02 00:00:00 ERROR other {i}\n"))
        .collect();
    std::fs::write(&p, new).unwrap();
    tab.poll_file_changes();
    settle(&mut tab);
    assert_eq!(tab.store.len(), 6);
    assert!(visible_raws(&tab)[0].ends_with("other 0"));
    std::fs::remove_file(&p).ok();
}

#[test]
fn background_reparse_keeps_partial_line_and_filter() {
    let p = tmp("bg_reparse.log");
    std::fs::write(
        &p,
        b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:00 ERROR b\n2026-01-01 00:00:00 INFO pa",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.bg_reparse_rows = 1; // always reparse in the background
    tab.open_file(p.clone(), &notifier());
    tab.filter.query = "error".to_string();
    apply_filter_now(&mut tab);
    tab.custom_pattern = r"^(?P<ts>\S+ \S+) (?P<msg>.*)$".to_string();
    tab.apply_custom_pattern();
    assert!(tab.is_loading());
    settle(&mut tab);
    assert_eq!(tab.compiled.columns, ["ts", "msg"]);
    assert_eq!(visible_raws(&tab), ["2026-01-01 00:00:00 ERROR b"]);
    assert_eq!(tab.store.row(0).unwrap().cell(1), "INFO a");
    append(&p, b"rtial error\n");
    tab.poll_file_changes();
    settle(&mut tab);
    assert_eq!(visible_raws(&tab).len(), 2);
    assert_eq!(tab.store.row(2).unwrap().cell(1), "INFO partial error");
    std::fs::remove_file(&p).ok();
}

#[test]
fn profile_is_tracked_by_id_and_custom_starts_empty() {
    let mut profiles = profile::builtin_profiles();
    let mut tab = generic_tab();
    tab.apply_profile(&profiles[0]);
    assert_eq!(tab.current_profile(&profiles), Some(0));
    // Two profiles with the same pattern: the chosen one counts (by id).
    let copy = LogProfile {
        id: 99,
        name: "Copy".to_string(),
        ..profiles[0].clone()
    };
    profiles.push(copy.clone());
    tab.apply_profile(&copy);
    assert_eq!(tab.current_profile(&profiles), Some(profiles.len() - 1));
    // Reordering doesn't change it.
    profiles.swap(0, 1);
    assert_eq!(tab.current_profile(&profiles), Some(profiles.len() - 1));
    // Custom: empty field and the rows keep the previous regex until one is
    // applied.
    let before = tab.compiled.pattern.clone();
    tab.select_custom();
    assert!(tab.is_custom() && tab.custom_pattern.is_empty());
    assert_eq!(tab.current_profile(&profiles), None);
    tab.apply_custom_pattern();
    assert_eq!(tab.compiled.pattern, before, "empty: nothing is applied");
    tab.custom_pattern = r"^(?P<msg>.*)$".to_string();
    tab.apply_custom_pattern();
    assert_eq!(tab.compiled.columns, ["msg"]);
    assert!(tab.is_custom());
}

#[test]
fn tabs_get_distinct_uids() {
    assert_ne!(generic_tab().uid, generic_tab().uid);
}

#[test]
fn truncate_empties_the_file_and_reloads() {
    let p = tmp("truncate.log");
    std::fs::write(
        &p,
        b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:00 INFO b\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    assert_eq!(tab.store.len(), 2);
    tab.truncate_file();
    assert_eq!(std::fs::metadata(&p).unwrap().len(), 0);
    assert_eq!(tab.store.len(), 0);
    // Read-only: not touched, and explained.
    std::fs::write(&p, b"x\n").unwrap();
    let mut perms = std::fs::metadata(&p).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&p, perms.clone()).unwrap();
    // root (CI containers) can write to read-only files: nothing to check.
    let enforced = cfg!(windows) || std::fs::OpenOptions::new().write(true).open(&p).is_err();
    if enforced {
        tab.truncate_file();
        assert_eq!(std::fs::metadata(&p).unwrap().len(), 2);
        assert_eq!(tab.status, tf("status.truncate_readonly", &[&p.display()]));
    }
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    std::fs::set_permissions(&p, perms).unwrap();
    std::fs::remove_file(&p).ok();
}

#[test]
fn delete_line_removes_only_that_line_and_checks_it_first() {
    let p = tmp("delete_line.log");
    std::fs::write(
        &p,
        b"2026-01-01 00:00:00 INFO one\r\n2026-01-01 00:00:00 INFO two\r\n2026-01-01 00:00:00 INFO three\r\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    tab.delete_line(1);
    assert_eq!(
        std::fs::read(&p).unwrap(),
        b"2026-01-01 00:00:00 INFO one\r\n2026-01-01 00:00:00 INFO three\r\n"
    );
    assert_eq!(tab.store.len(), 2, "the tab is reloaded");
    // The file changed from outside: row 0 is no longer that line.
    std::fs::write(&p, b"something else\n2026-01-01 00:00:00 INFO three\n").unwrap();
    tab.delete_line(0);
    assert_eq!(
        std::fs::read(&p).unwrap(),
        b"something else\n2026-01-01 00:00:00 INFO three\n"
    );
    assert_eq!(tab.status, tf("status.delete_changed", &[&p.display()]));
    std::fs::remove_file(&p).ok();
}

#[test]
fn line_selection_follows_the_filter() {
    let p = tmp("select.log");
    std::fs::write(
        &p,
        b"2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:01 ERROR b\n\
          2026-01-01 00:00:02 INFO c\n2026-01-01 00:00:03 ERROR d\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    // No filter: click on 1 and Shift+click on 3 -> 1..=3.
    tab.click_line(0, false, false);
    tab.click_line(2, false, true);
    assert_eq!(
        tab.selected_lines.iter().copied().collect::<Vec<_>>(),
        [0, 1, 2]
    );
    // Ctrl+click removes the middle one.
    tab.click_line(1, true, false);
    let (text, n) = tab.selected_lines_text().unwrap();
    assert_eq!(n, 2);
    assert!(
        text.ends_with("INFO a\r\n2026-01-01 00:00:02 INFO c"),
        "{text}"
    );
    // With a filter only 1 and 3 are visible (ERROR): the range goes by
    // visible rows and only those are copied.
    tab.visible = Visible::Indices(vec![1, 3]);
    tab.click_line(0, false, false);
    tab.click_line(1, false, true);
    assert_eq!(
        tab.selected_lines.iter().copied().collect::<Vec<_>>(),
        [1, 3]
    );
    tab.select_all_lines();
    let (text, n) = tab.selected_lines_text().unwrap();
    assert_eq!(n, 2);
    assert!(text.contains("ERROR b") && text.contains("ERROR d") && !text.contains("INFO"));
}

fn uda_tab() -> Tab {
    let p = profile::builtin_profiles()
        .into_iter()
        .find(|p| p.name == "Logs UDA")
        .unwrap();
    Tab::new(profile::compile_profile(&p).unwrap())
}

const UDA_START: &str = "##| 2026/09/30 11:57:12:206 ~~ 1 ~~ 127.0.0.1 ~~ U ~~ P ~~ ac58a ~~ AdminServer ~~ Incidence Subsystem ~~ 91 ~~ com.example.Log ~~ ERROR ~~ Failure ~~ java.lang.IllegalStateException: broken";
const UDA_OK: &str = "##| 2026/09/30 11:57:13:000 ~~ 1 ~~ 127.0.0.1 ~~ U ~~ P ~~ ac58a ~~ AdminServer ~~ Trace Subsystem ~~ 91 ~~ com.example.Log ~~ INFO ~~ All good ~~  |##";

#[test]
fn multiline_records_become_one_row() {
    let p = tmp("multiline.log");
    std::fs::write(
        &p,
        format!(
            "{UDA_OK}\n{UDA_START}\n\tat a.B.c(B.java:1)\n\tat d.E.f(E.java:2) |##\n{UDA_OK}\n"
        ),
    )
    .unwrap();
    let mut tab = uda_tab();
    tab.open_file(p.clone(), &notifier());
    assert_eq!(tab.store.len(), 3, "the exception is a single row");
    let row = tab.store.row(1).unwrap();
    assert!(row.matched);
    assert_eq!(row.line(), 1);
    assert_eq!(row.line_count(), 3);
    let level = tab
        .compiled
        .columns
        .iter()
        .position(|c| c == "level")
        .unwrap();
    assert_eq!(row.cell(level), "ERROR");
    let msg = tab
        .compiled
        .columns
        .iter()
        .position(|c| c == "msg")
        .unwrap();
    assert!(
        row.cell(msg).starts_with("Failure ~~ java."),
        "{:?}",
        row.cell(msg)
    );
    assert!(row.cell(msg).ends_with("E.java:2)"), "{:?}", row.cell(msg));
    assert_eq!(tab.store.row(2).unwrap().line(), 4, "physical numbering");
    std::fs::remove_file(&p).ok();
}

#[test]
fn continuation_lines_arriving_later_join_the_last_row() {
    let p = tmp("multiline_tail.log");
    std::fs::write(&p, format!("{UDA_OK}\n{UDA_START}\n")).unwrap();
    let mut tab = uda_tab();
    tab.open_file(p.clone(), &notifier());
    // Filter by text that only appears in the stack trace (not arrived yet).
    tab.filter.query = "E.java".to_string();
    tab.filter_rev += 1;
    tab.flush_filter_debounce();
    settle(&mut tab);
    assert_eq!(tab.visible_len(), 0);
    append(&p, b"\tat d.E.f(E.java:2) |##\n");
    tab.poll_file_changes();
    settle(&mut tab);
    assert_eq!(tab.store.len(), 2, "it joins the previous row");
    assert_eq!(tab.visible_len(), 1, "and the filter evaluates it again");
    assert_eq!(tab.store.row(1).unwrap().line_count(), 2);
    std::fs::remove_file(&p).ok();
}

#[test]
fn deleting_a_multiline_row_removes_all_its_lines() {
    let p = tmp("multiline_delete.log");
    std::fs::write(
        &p,
        format!("{UDA_OK}\n{UDA_START}\n\tat x.Y.z(Y.java:9) |##\n{UDA_OK}\n"),
    )
    .unwrap();
    let mut tab = uda_tab();
    tab.open_file(p.clone(), &notifier());
    tab.delete_line(1);
    assert_eq!(
        std::fs::read_to_string(&p).unwrap(),
        format!("{UDA_OK}\n{UDA_OK}\n")
    );
    std::fs::remove_file(&p).ok();
}

#[test]
fn lines_per_sec_measures_appended_lines() {
    let p = tmp("rate.log");
    std::fs::write(&p, b"2026-01-01 00:00:00 INFO a\n").unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    assert_eq!(tab.lines_per_sec(), 0.0);
    let t0 = Instant::now() - Duration::from_secs(2);
    tab.rate_samples.clear();
    tab.rate_samples.push_back((t0, tab.store.lines()));
    append(&p, "2026-01-01 00:00:01 INFO b\n".repeat(20).as_bytes());
    tab.poll_file_changes();
    let r = tab.lines_per_sec();
    assert!((9.0..=10.5).contains(&r), "{r}");
    std::fs::remove_file(&p).ok();
}

#[test]
fn go_to_line_finds_multiline_records_and_hidden_rows() {
    let p = tmp("goto.log");
    std::fs::write(
        &p,
        format!(
            "{UDA_OK}\n{UDA_START}\n\tat a.B.c(B.java:1)\n\tat d.E.f(E.java:2) |##\n{UDA_OK}\n"
        ),
    )
    .unwrap();
    let mut tab = uda_tab();
    tab.open_file(p.clone(), &notifier());
    // Lines 1..=5: 3 and 4 belong to the record of 2.
    assert_eq!(tab.row_of_line(1), Some(0));
    assert_eq!(tab.row_of_line(3), Some(1));
    assert_eq!(tab.row_of_line(4), Some(1));
    assert_eq!(tab.row_of_line(5), Some(2));
    assert_eq!(tab.row_of_line(6), None);
    assert_eq!(tab.row_of_line(0), None);
    tab.go_to_line(3);
    assert_eq!(tab.view.scroll_to_pos, Some(1));
    assert!(tab.selected_lines.contains(&1) && !tab.follow_tail);
    // Hidden by the filter: the next visible one.
    tab.visible = Visible::Indices(vec![0, 2]);
    tab.go_to_line(2);
    assert_eq!(tab.view.scroll_to_pos, Some(1));
    std::fs::remove_file(&p).ok();
}

#[test]
fn f3_steps_through_matches_and_f4_through_problems() {
    let p = tmp("f3.log");
    std::fs::write(
        &p,
        b"2026-01-01 00:00:00 INFO one\n2026-01-01 00:00:01 ERROR order 7\n\
          2026-01-01 00:00:02 INFO order 8\n2026-01-01 00:00:03 WARN two\n\
          2026-01-01 00:00:04 INFO order 9\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    // Highlight only: the search doesn't filter.
    tab.filter.query = "order".to_string();
    tab.filter.search_only = true;
    tab.mark_filter_changed();
    tab.flush_filter_debounce();
    settle(&mut tab);
    assert_eq!(tab.visible_len(), 5, "no rows hidden");
    assert_eq!(tab.search_counter(), (None, 3));
    assert!(tab.goto_search_hit(true));
    assert_eq!(tab.search_counter(), (Some(1), 3));
    tab.goto_search_hit(true);
    tab.goto_search_hit(true);
    assert_eq!(tab.search_counter(), (Some(3), 3));
    tab.goto_search_hit(true);
    assert_eq!(tab.search_counter(), (Some(1), 3), "wraps around");
    tab.goto_search_hit(false);
    assert_eq!(tab.search_counter(), (Some(3), 3));
    assert_eq!(tab.view.scroll_to_pos, Some(4));
    // F4 from row 4 (index 4): next problem = ERROR (1).
    assert!(tab.goto_problem(true));
    assert_eq!(tab.line_anchor, Some(1));
    assert!(tab.goto_problem(true));
    assert_eq!(tab.line_anchor, Some(3));
    assert!(tab.goto_problem(false));
    assert_eq!(tab.line_anchor, Some(1));
    // Lines arriving later count too.
    append(&p, b"2026-01-01 00:00:05 INFO order 10\n");
    tab.poll_file_changes();
    settle(&mut tab);
    assert_eq!(tab.search_counter().1, 4);
    std::fs::remove_file(&p).ok();
}

#[test]
fn unseen_lines_only_after_new_lines_arrive() {
    let p = tmp("unseen.log");
    std::fs::write(&p, b"2026-01-01 00:00:00 INFO a\n").unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    assert!(!tab.has_unseen_lines(), "opening isn't activity");
    append(&p, b"2026-01-01 00:00:01 INFO b\n");
    tab.poll_file_changes();
    assert!(tab.has_unseen_lines());
    tab.seen_lines = tab.store.lines();
    assert!(!tab.has_unseen_lines());
    std::fs::remove_file(&p).ok();
}

#[test]
fn bookmarks_mark_rows_by_line_and_can_be_stepped() {
    let p = tmp("bookmarks.log");
    std::fs::write(&p, "2026-01-01 00:00:00 INFO x\n".repeat(6)).unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    tab.set_bookmark(1, Some(0));
    tab.set_bookmark(4, Some(2));
    assert_eq!(tab.bookmark_of(4), Some(2));
    assert_eq!(tab.bookmarks.keys().copied().collect::<Vec<_>>(), [1, 4]);
    assert!(tab.goto_bookmark(true));
    assert_eq!(tab.selected_row(), Some(1));
    tab.goto_bookmark(true);
    assert_eq!(tab.selected_row(), Some(4));
    tab.goto_bookmark(true);
    assert_eq!(tab.selected_row(), Some(1), "wraps around");
    tab.goto_bookmark(false);
    assert_eq!(tab.selected_row(), Some(4));
    tab.set_bookmark(4, None);
    assert_eq!(tab.bookmark_of(4), None);
    std::fs::remove_file(&p).ok();
}

#[test]
fn selected_lines_copy_as_markdown_and_csv() {
    let p = tmp("table.log");
    std::fs::write(
        &p,
        "2026-01-01 00:00:00 INFO a|b\n2026-01-01 00:00:01 ERROR says \"hello\", bye\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    tab.select_all_lines();
    let level = tab
        .compiled
        .columns
        .iter()
        .position(|c| c == "level")
        .unwrap();
    let msg = tab
        .compiled
        .columns
        .iter()
        .position(|c| c == "msg")
        .unwrap();
    let (md, n) = tab
        .selected_lines_table(&[level, msg], TableFormat::Markdown)
        .unwrap();
    assert_eq!(n, 2);
    assert_eq!(
        md,
        "| # | level | msg |\n|---|---|---|\n| 1 | INFO | a\\|b |\n| 2 | ERROR | says \"hello\", bye |"
    );
    let (csv, _) = tab
        .selected_lines_table(&[level, msg], TableFormat::Csv)
        .unwrap();
    assert_eq!(
        csv,
        "#,level,msg\r\n1,INFO,a|b\r\n2,ERROR,\"says \"\"hello\"\", bye\""
    );
    std::fs::remove_file(&p).ok();
}

#[test]
fn export_visible_writes_only_filtered_rows() {
    let p = tmp("export_src.log");
    std::fs::write(
        &p,
        "2026-01-01 00:00:00 INFO a\n2026-01-01 00:00:01 ERROR b\n2026-01-01 00:00:02 INFO c\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    tab.visible = Visible::Indices(vec![1]);
    let dest = tmp("export_dest.log");
    assert_eq!(tab.export_visible(&dest).unwrap(), 1);
    assert_eq!(
        std::fs::read_to_string(&dest).unwrap(),
        "2026-01-01 00:00:01 ERROR b\r\n"
    );
    std::fs::remove_file(&p).ok();
    std::fs::remove_file(&dest).ok();
}

#[test]
fn date_range_filters_rows() {
    let p = tmp("dates.log");
    std::fs::write(
        &p,
        "2026-01-01 10:00:00 INFO a\n2026-01-01 11:30:00 INFO b\n2026-01-02 09:00:00 INFO c\nno date\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    assert_eq!(
        tab.last_timestamp().map(timestamp::format).as_deref(),
        Some("2026-01-02 09:00:00")
    );
    tab.filter.date_from = "2026-01-01 11".to_string();
    tab.filter.date_to = "2026-01-01".to_string();
    tab.mark_filter_changed();
    tab.flush_filter_debounce();
    settle(&mut tab);
    assert_eq!(visible_raws(&tab), ["2026-01-01 11:30:00 INFO b"]);
    tab.filter.date_to.clear();
    tab.mark_filter_changed();
    tab.flush_filter_debounce();
    settle(&mut tab);
    assert_eq!(
        tab.visible_len(),
        2,
        "from 11 o'clock with no upper bound (undated rows excluded)"
    );
    std::fs::remove_file(&p).ok();
}

#[test]
fn histogram_counts_rows_per_bucket_by_level() {
    let p = tmp("histogram.log");
    std::fs::write(
        &p,
        "2026-01-01 10:00:10 INFO a\n2026-01-01 10:00:50 ERROR b\n\
         2026-01-01 10:02:05 WARN c\n2026-01-01 10:02:30 INFO d\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    let h = tab.histogram().unwrap();
    assert_eq!(h.bucket_ms, 60_000);
    let counts: Vec<_> = h
        .buckets
        .iter()
        .map(|b| (b.errors, b.warns, b.others, b.first_pos))
        .collect();
    assert_eq!(counts, [(1, 0, 1, 0), (0, 0, 0, usize::MAX), (0, 1, 1, 2)]);
    std::fs::remove_file(&p).ok();
}

#[test]
fn alert_fires_only_for_new_matching_lines() {
    let p = tmp("alert.log");
    std::fs::write(&p, "2026-01-01 00:00:00 ERROR old\n").unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    assert!(tab.set_alert("outofmemory|fatal").is_none());
    assert_eq!(
        tab.check_alert(),
        None,
        "what was already there doesn't alert"
    );
    append(
        &p,
        b"2026-01-01 00:00:01 INFO normal\n2026-01-01 00:00:02 ERROR java.lang.OutOfMemoryError\n",
    );
    tab.poll_file_changes();
    assert_eq!(
        tab.check_alert().as_deref(),
        Some("2026-01-01 00:00:02 ERROR java.lang.OutOfMemoryError")
    );
    assert_eq!(tab.check_alert(), None, "only once");
    assert!(tab.set_alert("(").is_some());
    assert!(tab.alert_invalid());
    std::fs::remove_file(&p).ok();
}

#[test]
fn rotated_series_loads_in_one_tab_and_keeps_tailing() {
    let dir = std::env::temp_dir().join(format!("lv_series_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cur = dir.join("app.log");
    std::fs::write(dir.join("app.log2"), "2026-01-01 00:00:00 INFO one\n").unwrap();
    // No final \n.
    std::fs::write(dir.join("app.log1"), "2026-01-01 00:00:01 INFO two").unwrap();
    std::fs::write(&cur, "2026-01-01 00:00:02 INFO three\n").unwrap();
    let mut tab = generic_tab();
    tab.prefix = gz::rotated_siblings(&cur);
    tab.open_file(cur.clone(), &notifier());
    assert_eq!(visible_raws(&tab).len(), 3);
    assert_eq!(tab.store.row(0).unwrap().cell(2), "one");
    assert_eq!(tab.store.row(2).unwrap().cell(2), "three");
    assert_eq!(tab.prefix_lines, 2);
    append(&cur, b"2026-01-01 00:00:03 INFO four\n");
    tab.poll_file_changes();
    assert_eq!(tab.store.len(), 4, "the current file is still tailed");
    // Deleting a line of a rotated file isn't allowed.
    tab.delete_line(0);
    assert_eq!(
        std::fs::read_to_string(dir.join("app.log2"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Preferences that change the tab's behavior.
#[test]
fn tab_options_change_behavior() {
    let p = tmp("opts.log");
    std::fs::write(
        &p,
        "2026-01-01 10:00:00 INFO a;b\n2026-01-01 10:05:00 DEBUG x\nno date\n2026-01-01 12:00:00 ERROR c\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    // F4 to the chosen levels (here only DEBUG).
    tab.opts.problem_levels = vec!["debug".to_string()];
    assert!(tab.goto_problem(true));
    assert_eq!(tab.selected_row(), Some(1));
    // CSV with semicolons: the cell with ";" is quoted.
    tab.opts.csv_separator = ";".to_string();
    tab.clear_line_selection();
    tab.click_line(0, false, false);
    let level = tab
        .compiled
        .columns
        .iter()
        .position(|c| c == "level")
        .unwrap();
    let msg = tab
        .compiled
        .columns
        .iter()
        .position(|c| c == "msg")
        .unwrap();
    let (csv, _) = tab
        .selected_lines_table(&[level, msg], TableFormat::Csv)
        .unwrap();
    assert_eq!(csv, "#;level;msg\r\n1;INFO;\"a;b\"");
    // Export with Unix line endings.
    tab.opts.export_crlf = false;
    tab.visible = Visible::Indices(vec![0, 1]);
    let dest = tmp("opts_export.log");
    tab.export_visible(&dest).unwrap();
    assert!(!std::fs::read_to_string(&dest).unwrap().contains('\r'));
    // Date range showing the undated rows.
    tab.opts.keep_undated = true;
    tab.filter.date_from = "2026-01-01 11".to_string();
    tab.mark_filter_changed();
    tab.flush_filter_debounce();
    settle(&mut tab);
    assert_eq!(
        visible_raws(&tab),
        ["no date", "2026-01-01 12:00:00 ERROR c"]
    );
    // Histogram with a fixed 1 h bucket.
    tab.opts.histogram_bucket_min = 60;
    assert_eq!(tab.histogram().unwrap().bucket_ms, 3_600_000);
    std::fs::remove_file(&p).ok();
    std::fs::remove_file(&dest).ok();
}

#[test]
fn clear_filters_resets_every_filter() {
    let mut tab = generic_tab();
    tab.filter.query = "x".to_string();
    tab.filter.level = Some("ERROR".to_string());
    tab.filter.column_filters = vec!["a".to_string(), "b".to_string()];
    tab.filter.date_from = "2026-01-01".to_string();
    tab.filter.date_to = "2026-01-02".to_string();
    let rev = tab.filter_rev;
    tab.clear_filters();
    let f = &tab.filter;
    assert!(f.query.is_empty() && f.level.is_none());
    assert!(f.column_filters.iter().all(String::is_empty));
    assert!(f.date_from.is_empty() && f.date_to.is_empty());
    assert!(tab.filter_rev > rev);
}

fn minimap_log(name: &str) -> (PathBuf, Tab) {
    let p = tmp(name);
    let lines: String = (0..10)
        .map(|i| {
            let level = match i {
                3 => "ERROR",
                7 => "WARN",
                _ => "INFO",
            };
            let msg = if i == 5 {
                "x".repeat(300)
            } else {
                "m".to_string()
            };
            format!("2026-01-01 00:00:00 {level} {msg}\n")
        })
        .collect();
    std::fs::write(&p, lines).unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    settle(&mut tab);
    assert!(!tab.update_minimap_tones(Duration::MAX));
    (p, tab)
}

#[test]
fn minimap_bands_group_rows_and_keep_their_strongest_level() {
    let (p, mut tab) = minimap_log("minimap.log");
    // Room for every row: one band each.
    let bands = tab.minimap_bands(100).to_vec();
    assert_eq!(bands.len(), 10);
    assert_eq!(bands[3].tone, Tone::Error);
    assert_eq!(bands[7].tone, Tone::Warn);
    assert_eq!(bands[0].tone, Tone::Other);
    // Only the message, up to the width of the widest minimap.
    assert_eq!(bands[0].words, [(0, 1)]);
    assert_eq!(bands[5].words, [(0, 200)]);
    // Two rows per band: the ERROR isn't lost and, with the same level, the
    // first row is shown instead of a mix of both.
    let bands = tab.minimap_bands(5).to_vec();
    assert_eq!(bands.len(), 5);
    assert_eq!(bands[1].tone, Tone::Error);
    assert_eq!(bands[2].words, [(0, 1)]);
    assert_eq!(bands[3].tone, Tone::Warn);
    assert_eq!(bands[4].tone, Tone::Other);
    // With a filter only the rows it leaves count.
    tab.filter.level = Some("WARN".to_string());
    apply_filter_now(&mut tab);
    settle(&mut tab);
    let bands = tab.minimap_bands(100).to_vec();
    assert_eq!(bands.len(), 1);
    assert_eq!(bands[0].tone, Tone::Warn);
    std::fs::remove_file(&p).ok();
}

#[test]
fn minimap_follows_appended_lines() {
    let (p, mut tab) = minimap_log("minimap_tail.log");
    append(&p, b"2026-01-01 00:00:01 ERROR new\n");
    tab.poll_file_changes();
    settle(&mut tab);
    assert!(!tab.update_minimap_tones(Duration::MAX));
    let bands = tab.minimap_bands(100).to_vec();
    assert_eq!(bands.len(), 11);
    assert_eq!(bands[10].tone, Tone::Error);
    std::fs::remove_file(&p).ok();
}

#[test]
fn minimap_lines_are_the_words_of_the_message() {
    let p = tmp("minimap_words.log");
    std::fs::write(
        &p,
        "2026-01-01 00:00:00 INFO  señal de  prueba\nno date here\n",
    )
    .unwrap();
    let mut tab = generic_tab();
    tab.open_file(p.clone(), &notifier());
    settle(&mut tab);
    tab.update_minimap_tones(Duration::MAX);
    let bands = tab.minimap_bands(100).to_vec();
    // Characters, not bytes, without the date and the level.
    assert_eq!(bands[0].words, [(0, 5), (6, 8), (10, 16)]);
    // A continuation or a row that doesn't match the profile: no panic.
    assert!(bands.len() <= 2);
    assert!(tab.minimap_bands(0).is_empty());
    std::fs::remove_file(&p).ok();
}

#[test]
fn message_column_has_a_fallback() {
    let column = |pattern: &str| crate::test_util::compiled(pattern).message_column();
    assert_eq!(column(r"(?P<Message>\w+) (?P<thread>\w+)"), Some(0));
    assert_eq!(column(r"(?P<request>\w+) (?P<agent>\w+)"), Some(0));
    assert_eq!(column(r"(?P<a>\w+) (?P<b>\w+)"), Some(1));
}

#[test]
fn minimap_positions_map_to_fractions_of_the_height() {
    assert_eq!(pos_at(0.0, 100), 0);
    assert_eq!(pos_at(0.5, 100), 50);
    assert_eq!(pos_at(1.0, 100), 99);
    assert_eq!(pos_at(-3.0, 100), 0);
    assert_eq!(pos_at(0.5, 0), 0);
    assert_eq!(frac_of(0, 100), 0.0);
    assert_eq!(frac_of(30, 100), 0.3);
    assert_eq!(frac_of(5, 0), 0.0);
}
