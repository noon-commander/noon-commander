use super::*;

fn rename_listing() -> Vec<DirEntry> {
    vec![
        entry("report.final.pdf", FileKind::File, 10),
        entry("docs", FileKind::Dir, 4096),
        entry(".profile", FileKind::File, 1),
        entry("notes", FileKind::File, 1),
    ]
}

fn cursor_to(panel: &mut Panel, name: &str) {
    panel.cursor = names(panel).iter().position(|shown| shown == name).unwrap();
}

/// The text of the field of the entry being renamed before its cursor, and all of it.
fn rename_field(panel: &mut Panel) -> (String, String) {
    let field = panel.rename_field().unwrap();
    let before = field.editor().around_cursor().0;
    (before.to_owned(), field.text().to_owned())
}

#[test]
fn renaming_puts_the_cursor_before_the_last_extension_of_a_file() {
    assert_eq!(stem_chars("report.final.pdf", false), 12);
    assert_eq!(stem_chars("archive.tar.gz", false), 11);
    assert_eq!(stem_chars("notes", false), 5);
    assert_eq!(stem_chars(".profile", false), 8, "a dotfile is all name");
    assert_eq!(stem_chars(".config.toml", false), 7);
    assert_eq!(stem_chars("odd.", false), 4, "no extension after the dot");
    assert_eq!(stem_chars("photos.d", true), 8, "a directory is all name");
    assert_eq!(stem_chars("файл.txt", false), 4, "characters, not bytes");
    assert_eq!(stem_chars("e\u{301}👩‍💻.txt", false), 2);

    let mut panel = loaded("/srv", rename_listing());
    assert!(
        !panel.start_rename(),
        "not on `..` whose directory is not known"
    );
    cursor_to(&mut panel, "report.final.pdf");
    assert!(panel.start_rename());
    assert!(panel.renaming());
    assert_eq!(
        rename_field(&mut panel),
        ("report.final".to_owned(), "report.final.pdf".to_owned())
    );
    let field = panel.rename_field().unwrap();
    assert_eq!(field.mode(), Mode::Insert);
    field.edit(Action::DeleteToStart);
    for c in "summary".chars() {
        field.insert(c);
    }
    assert_eq!(
        panel.end_rename(),
        Some((local("/srv/report.final.pdf"), "summary.pdf".to_owned()))
    );
    assert!(!panel.renaming());

    let odd = DirEntry {
        name: b"a\xffb".to_vec(),
        ..entry("x", FileKind::File, 1)
    };
    let mut odd = loaded("/srv", vec![odd]);
    odd.cursor = 1;
    assert!(
        !odd.start_rename(),
        "the field could not give the name back"
    );
}

#[test]
fn a_rename_edits_the_stem_without_normalizing_its_name() {
    let name = "cafe\u{301}❤️.txt";
    let mut panel = loaded("/srv", vec![entry(name, FileKind::File, 1)]);
    cursor_to(&mut panel, name);
    assert!(panel.start_rename());
    assert_eq!(rename_field(&mut panel).0, "cafe\u{301}❤️");
    let field = panel.rename_field().unwrap();
    field.edit(Action::Backspace);
    field.insert('2');
    assert_eq!(panel.end_rename().unwrap().1, "cafe\u{301}2.txt");
}

#[test]
fn renaming_follows_its_entry_and_ends_when_it_goes() {
    let mut panel = loaded("/srv", rename_listing());
    cursor_to(&mut panel, "notes");
    assert!(panel.start_rename());
    panel.rename_field().unwrap().insert('x');

    let request = panel.handle(Action::Reload).unwrap();
    let mut more = rename_listing();
    more.push(entry("a-new-one", FileKind::File, 1));
    answer(&mut panel, &request, Listing::Dir(more));
    assert_eq!(under_cursor(&panel), "notes", "the cursor stays on it");
    assert_eq!(rename_field(&mut panel).1, "notesx", "and so does the text");

    let request = panel.handle(Action::Reload).unwrap();
    answer(&mut panel, &request, Listing::Dir(listing()));
    assert!(!panel.renaming(), "the entry is gone");

    let mut panel = loaded("/srv", rename_listing());
    cursor_to(&mut panel, ".profile");
    assert!(panel.start_rename());
    panel.set_show_hidden(false);
    assert!(!panel.renaming(), "the entry is hidden");

    let mut panel = loaded("/srv", rename_listing());
    cursor_to(&mut panel, "docs");
    assert!(panel.start_rename());
    assert_eq!(rename_field(&mut panel).0, "docs");
    panel.go(Destination::to(local("/")));
    assert!(!panel.renaming(), "the panel goes elsewhere");
}

#[test]
fn renaming_on_the_parent_row_renames_the_directory_shown() {
    let this = entry("app.d", FileKind::Dir, 4096);
    let mut panel = loaded_in("/srv/app.d", this, rename_listing());
    assert!(panel.start_rename());
    assert_eq!(
        rename_field(&mut panel),
        ("app.d".to_owned(), "app.d".to_owned())
    );
    panel.rename_field().unwrap().insert('x');
    panel.set_show_hidden(false);
    assert_eq!(panel.cursor, 0, "it stays on `..`");
    assert_eq!(
        panel.end_rename(),
        Some((local("/srv/app.d"), "app.dx".to_owned()))
    );

    // Again after an error: on `..` for the directory shown, on its row for an entry.
    assert!(panel.rename_again(&local("/srv/app.d"), "new"));
    assert_eq!(
        (panel.cursor, rename_field(&mut panel).1.as_str()),
        (0, "new")
    );
    assert!(panel.rename_again(&local("/srv/app.d/notes"), "n2"));
    assert_eq!(under_cursor(&panel), "notes");
    assert!(
        !panel.rename_again(&local("/srv/notes"), "n2"),
        "not in this directory"
    );

    // A reading that does not find the directory ends it.
    cursor_to(&mut panel, "..");
    assert!(panel.start_rename());
    let request = panel.handle(Action::Reload).unwrap();
    answer(&mut panel, &request, Listing::Dir(rename_listing()));
    assert!(!panel.renaming());
}

#[test]
fn draws_the_name_being_renamed_over_its_row() {
    let mut panel = loaded("/srv", rename_listing());
    cursor_to(&mut panel, "report.final.pdf");
    assert!(panel.start_rename());
    let terminal = render_with(
        &mut panel,
        (40, 9),
        true,
        &|_| HostState::default(),
        Decor::new(false),
    );
    insta::assert_snapshot!(terminal.backend());
    let buffer = terminal.backend().buffer();
    let y = 1 + 1 + u16::try_from(panel.cursor - panel.window.top()).unwrap();
    // After the marker, the name, in Insert mode with nothing selected, and the rest of the
    // row, which the size and time columns no longer cut.
    let reversed = |x: u16| buffer[(x, y)].modifier.contains(Modifier::REVERSED);
    assert!(reversed(2) && reversed(14), "nothing is selected");
    assert!(reversed(38), "the field runs to the end of the row");
    assert_eq!(buffer[(30, y)].symbol(), " ", "no line between columns");
    assert_eq!(terminal.backend().cursor_position(), (14, y).into());
}

#[test]
fn draws_the_directory_renamed_over_the_parent_row() {
    let this = entry("app", FileKind::Dir, 4096);
    let mut panel = loaded_in("/srv/app", this, rename_listing());
    assert!(panel.start_rename());
    let terminal = render_with(
        &mut panel,
        (40, 9),
        true,
        &|_| HostState::default(),
        Decor::new(false),
    );
    let buffer = terminal.backend().buffer();
    let row: String = (1..39).map(|x| buffer[(x, 2)].symbol()).collect();
    assert!(row.starts_with("/app "), "after the marker of `..`: {row}");
    assert_eq!(terminal.backend().cursor_position(), (5, 2).into());
}
