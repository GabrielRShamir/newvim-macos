use super::*;
use std::path::Path;

fn apply(text: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_unstable_by_key(|edit| edit.range.start);
    assert!(
        edits
            .windows(2)
            .all(|pair| pair[0].range.end <= pair[1].range.start)
    );
    let mut result = text.to_owned();
    for edit in edits.into_iter().rev() {
        result.replace_range(edit.range, &edit.text);
    }
    result
}

#[test]
fn org_outline_extracts_metadata_and_subtrees() {
    let text = "intro\n* OPEN [#A] Café :food:work:\n:PROPERTIES:\n* fake\n:END:\n*** Child\nbody\n* CLOSED :empty:\n#+SEQ_TODO: OPEN(o) WAIT | CLOSED(c!)";
    assert_eq!(
        outline(text, Flavor::Org),
        [
            Heading {
                level: 1,
                todo: Some("OPEN"),
                priority: Some('A'),
                title: "Café",
                tags: vec!["food", "work"],
                lines: 1..7
            },
            Heading {
                level: 3,
                todo: None,
                priority: None,
                title: "Child",
                tags: vec![],
                lines: 5..7
            },
            Heading {
                level: 1,
                todo: Some("CLOSED"),
                priority: None,
                title: "",
                tags: vec!["empty"],
                lines: 7..9
            },
        ]
    );
    assert_eq!(fold_range(&outline(text, Flavor::Org)[0]), Some(2..7));
    assert_eq!(fold_range(&outline("* leaf\n", Flavor::Org)[0]), None);
}

#[test]
fn markdown_atx_respects_fence_type_length_and_indentation() {
    let text = "# TODO [#A] Plain #\n  ~~~~rust\n## fake\n~~~\n# still fenced\n~~~~\n   ### Café ###\n    # code\n#bad\n####### bad\n```\n# also fake\n```\n#";
    let rows: Vec<_> = outline(text, Flavor::Markdown)
        .into_iter()
        .map(|h| (h.level, h.title, h.todo, h.lines))
        .collect();
    assert_eq!(
        rows,
        [
            (1, "TODO [#A] Plain", None, 0..13),
            (3, "Café", None, 6..13),
            (1, "", None, 13..14),
        ]
    );
}

#[test]
fn cycles_visibility_for_both_flavors() {
    for (flavor, text) in [
        (
            Flavor::Org,
            "* A\nintro\n** B\nbody\n*** C\ntext\n** D\n* E\nend",
        ),
        (
            Flavor::Markdown,
            "# A\nintro\n## B\nbody\n### C\ntext\n## D\n# E\nend",
        ),
    ] {
        assert_eq!(
            cycle_visibility(text, flavor, 0, &[1..7, 8..9]),
            [1..2, 3..6, 8..9]
        );
        assert_eq!(
            cycle_visibility(text, flavor, 0, &[1..2, 3..4, 4..6, 8..9]),
            [8..9]
        );
        assert_eq!(cycle_visibility(text, flavor, 0, &[8..9]), [1..7, 8..9]);
        assert_eq!(cycle_visibility(text, flavor, 7, &[8..9]), []);
        assert_eq!(cycle_global_visibility(text, flavor, &[]), [1..7, 8..9]);
        assert_eq!(
            cycle_global_visibility(text, flavor, &[8..9, 1..7]),
            [1..2, 3..4, 5..6, 8..9]
        );
        assert_eq!(
            cycle_global_visibility(text, flavor, &[1..2, 3..4, 5..6, 8..9]),
            []
        );
    }
}

#[test]
fn todo_cycles_default_and_multiple_sequences_with_byte_edits() {
    let mut text = "Préface\r\n**  [#A] Café :work:\r\n".to_owned();
    for state in ["TODO ", "DONE ", ""] {
        let edit = cycle_todo(&text, 1).unwrap();
        text = apply(&text, vec![edit]);
        assert_eq!(text, format!("Préface\r\n**  {state}[#A] Café :work:\r\n"));
    }
    let text = "#+TODO: OPEN(o) WORK | FINISHED\n#+SEQ_TODO: BLOCKED | CANCELLED\n* BLOCKED entrée";
    assert_eq!(
        apply(text, vec![cycle_todo(text, 2).unwrap()]),
        "#+TODO: OPEN(o) WORK | FINISHED\n#+SEQ_TODO: BLOCKED | CANCELLED\n* CANCELLED entrée"
    );
    assert_eq!(cycle_todo(text, 0), None);
    let text = "#+TODO: WAIT RUN | DONE CANCEL\n* WAIT";
    assert_eq!(
        apply(text, vec![cycle_todo(text, 1).unwrap()]),
        "#+TODO: WAIT RUN | DONE CANCEL\n* RUN"
    );
}

#[test]
fn checkboxes_refresh_nested_parent_and_heading_cookies() {
    for (flavor, marker) in [(Flavor::Org, "*"), (Flavor::Markdown, "#")] {
        let text = format!(
            "{marker} Café [0/2] [0%]\r\n- [ ] Parent [0/3] [%]\r\n  - [ ] First\r\n  - [ ] Second\r\n  - [ ] Third\r\n- [ ] Other"
        );
        let one = apply(&text, toggle_checkbox(&text, flavor, 2));
        assert_eq!(
            one,
            format!(
                "{marker} Café [0/2] [0%]\r\n- [-] Parent [1/3] [33%]\r\n  - [X] First\r\n  - [ ] Second\r\n  - [ ] Third\r\n- [ ] Other"
            )
        );
        let all = apply(&one, toggle_checkbox(&one, flavor, 1));
        assert_eq!(
            all,
            format!(
                "{marker} Café [1/2] [50%]\r\n- [X] Parent [3/3] [100%]\r\n  - [X] First\r\n  - [X] Second\r\n  - [X] Third\r\n- [ ] Other"
            )
        );
        assert_eq!(
            apply(&all, toggle_checkbox(&all, flavor, 1)),
            text.replace("[%]", "[0%]")
        );
    }
    assert_eq!(
        toggle_checkbox("```\n- [ ] ignore\n```", Flavor::Markdown, 1),
        []
    );
    assert_eq!(
        toggle_checkbox("* Task\n:PROPERTIES:\n- [ ] ignore\n:END:", Flavor::Org, 2),
        []
    );
}

#[test]
fn structure_changes_only_heading_markers_and_checks_level_bounds() {
    let org = "* A\n** B\nBody\n**** C\n** D";
    assert_eq!(
        apply(org, promote_heading(org, Flavor::Org, 1, true)),
        "* A\n* B\nBody\n*** C\n** D"
    );
    assert_eq!(promote_heading(org, Flavor::Org, 0, true), []);
    assert_eq!(
        apply(org, demote_heading(org, Flavor::Org, 1, false)),
        "* A\n*** B\nBody\n**** C\n** D"
    );
    let md = "# A\n  ## B ##\n###### C";
    assert_eq!(demote_heading(md, Flavor::Markdown, 1, true), []);
    assert_eq!(
        apply(md, demote_heading(md, Flavor::Markdown, 1, false)),
        "# A\n  ### B ##\n###### C"
    );
}

#[test]
fn table_aligns_ragged_cells_rules_and_preserves_utf8_cursor() {
    let text = "pré\r\n  |東| a|\r\n  |-+-|\r\n  |b| long|\r\n  |x|\r\nnext";
    let cursor = text.find('東').unwrap();
    let (edit, after) = edit_table(text, cursor, TableMotion::Align).unwrap();
    assert_eq!(
        &text[edit.range.clone()],
        "  |東| a|\r\n  |-+-|\r\n  |b| long|\r\n  |x|\r\n"
    );
    let result = apply(text, vec![edit]);
    assert_eq!(
        result,
        "pré\r\n  | 東 | a    |\r\n  |----+------|\r\n  | b  | long |\r\n  | x  |      |\r\nnext"
    );
    assert_eq!(after, result.find('東').unwrap());
    assert_eq!(edit_table(text, cursor + 1, TableMotion::Align), None);
}

#[test]
fn table_navigation_skips_rules_and_appends_after_last_cell() {
    let text = "|a|b|\n|-+-|\n|c|d|";
    let (edit, cursor) = edit_table(text, text.find('b').unwrap(), TableMotion::NextCell).unwrap();
    let result = apply(text, vec![edit]);
    assert_eq!(&result[cursor..cursor + 1], "c");
    let (edit, cursor) = edit_table(&result, cursor, TableMotion::PreviousCell).unwrap();
    assert_eq!(&apply(&result, vec![edit])[cursor..cursor + 1], "b");
    let (edit, cursor) = edit_table(text, text.find('d').unwrap(), TableMotion::NextCell).unwrap();
    let result = apply(text, vec![edit]);
    assert_eq!(result, "| a | b |\n|---+---|\n| c | d |\n|   |   |");
    assert_eq!(cursor, result.rfind('\n').unwrap() + 3);
    assert_eq!(edit_table("outside\n|a|", 0, TableMotion::NextCell), None);
}

#[test]
fn table_commands_leave_block_contents_alone() {
    let text = "#+BEGIN_SRC haskell\n| x > 0 = 1\n#+end_src\n|a|b|\n";
    let guard = text.find("| x").unwrap();
    assert_eq!(edit_table(text, guard, TableMotion::Align), None);
    assert!(edit_table(text, text.find("|a").unwrap(), TableMotion::Align).is_some());
}

#[test]
fn links_are_classified_and_cover_only_their_range() {
    let text = "é [[file:notes.org::*Café][Résumé]] [[*Head]] [[#here]] [[id:uuid]] [[word]] (https://example.org/a(b)).";
    for (raw, target, description) in [
        (
            "[[file:notes.org::*Café][Résumé]]",
            LinkTarget::File {
                path: "notes.org",
                search: Some("*Café"),
            },
            Some("Résumé"),
        ),
        ("[[*Head]]", LinkTarget::Heading("Head"), None),
        ("[[#here]]", LinkTarget::CustomId("here"), None),
        ("[[id:uuid]]", LinkTarget::Id("uuid"), None),
        ("[[word]]", LinkTarget::Fuzzy("word"), None),
        (
            "https://example.org/a(b)",
            LinkTarget::Url("https://example.org/a(b)"),
            None,
        ),
    ] {
        let start = text.find(raw).unwrap();
        assert_eq!(
            link_at(text, start + raw.len() - 1),
            Some(Link {
                range: start..start + raw.len(),
                target,
                description
            })
        );
        assert_eq!(link_at(text, start + raw.len()), None);
    }
    assert_eq!(link_at(text, 1), None);
    assert_eq!(link_at(":PROPERTIES:\n[[id:hid]]\n:END:", 16), None);
}

#[test]
fn bracket_links_can_wrap_and_escape_delimiters() {
    let text = "* Head\nVisit [[https://example.org][description\ncontinues with \\]]] today.\n\n[[unterminated\n* Heading]]";
    let start = text.find("[[").unwrap();
    let end = text.find(" today").unwrap();
    assert_eq!(
        link_at(text, text.find("continues").unwrap()),
        Some(Link {
            range: start..end,
            target: LinkTarget::Url("https://example.org"),
            description: Some("description\ncontinues with \\]"),
        })
    );
    assert_eq!(link_at(text, text.find("unterminated").unwrap()), None);
}

#[test]
fn calendar_steps_across_leap_days_centuries_and_year_bounds() {
    assert_eq!(
        Date::new(2024, 2, 28).unwrap().add_days(2).unwrap().parts(),
        (2024, 3, 1)
    );
    assert_eq!(
        Date::new(2000, 3, 1).unwrap().add_days(-1).unwrap().parts(),
        (2000, 2, 29)
    );
    assert_eq!(Date::new(1900, 2, 29), None);
    assert_eq!(
        Date::new(2026, 1, 1).unwrap().add_days(-1).unwrap().parts(),
        (2025, 12, 31)
    );
    assert_eq!(Date::new(1, 1, 1).unwrap().add_days(-1), None);
    assert_eq!(Date::new(9999, 12, 31).unwrap().add_days(1), None);
    assert_eq!(Date::new(2000, 1, 1).unwrap().add_days(i32::MIN), None);
}

#[test]
fn agenda_sorts_filters_and_excludes_done_or_drawer_entries() {
    let a = "#+TODO: OPEN | CLOSED CANCELLED\n* OPEN Late\nDEADLINE: <2026-12-04 Fri 13:15-14:00 .+1w> SCHEDULED: <2026-12-03 Thu>\n* CANCELLED Hidden\nDEADLINE: <2026-12-03 Thu>\n* OPEN Unscheduled\n:PROPERTIES:\nSCHEDULED: <2026-12-03 Thu>\n:END:\n* OPEN Invalid\nDEADLINE: <2026-02-30 Mon>";
    let b = "* Deadline without TODO\nDEADLINE: <2026-12-03 Thu 09:15>\n* DONE Hidden\nSCHEDULED: <2026-12-03 Thu>";
    let files = [(Path::new("a.org"), a), (Path::new("b.org"), b)];
    let entries = agenda(files, None);
    let compact: Vec<_> = entries
        .iter()
        .map(|e| (e.line, e.title, e.todo, e.kind))
        .collect();
    assert_eq!(
        compact,
        [
            (1, "Late", Some("OPEN"), AgendaKind::Scheduled),
            (0, "Deadline without TODO", None, AgendaKind::Deadline),
            (1, "Late", Some("OPEN"), AgendaKind::Deadline),
            (5, "Unscheduled", Some("OPEN"), AgendaKind::Todo),
            (9, "Invalid", Some("OPEN"), AgendaKind::Todo),
        ]
    );
    assert_eq!(
        entries[2].timestamp,
        Some(Timestamp {
            date: Date::new(2026, 12, 4).unwrap(),
            time: Some((13, 15)),
            repeater: Some(".+1w")
        })
    );
    let day = Date::new(2026, 12, 3).unwrap();
    assert_eq!(agenda(files, Some(day..=day)), entries[..2]);
}
