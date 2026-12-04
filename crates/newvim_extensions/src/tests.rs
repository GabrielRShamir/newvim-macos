use super::*;
use std::path::Path;
use tempfile::TempDir;

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn relative(extension: &Extension, paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|path| {
            path.strip_prefix(&extension.dir)
                .unwrap()
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/")
        })
        .collect()
}

fn ids(extensions: &[&Extension]) -> Vec<String> {
    extensions.iter().map(|e| e.id.clone()).collect()
}

const MINIMAL: &str = "id = \"a\"\nname = \"A\"\nversion = \"1.0.0\"\n";

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn install_publishes_a_scan_ready_copy_and_preserves_existing_folders() {
    let root = TempDir::new().unwrap();
    let source = scaffold(root.path(), "local-theme", &[Kind::Theme]).unwrap();
    let dest = root.path().join("extensions");
    fs::create_dir_all(dest.join("local-theme")).unwrap();

    assert_eq!(
        install(&source, &dest).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read_dir(dest.join("local-theme")).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 1);
    fs::remove_dir(dest.join("local-theme")).unwrap();

    assert_eq!(install(&source, &dest).unwrap(), "local-theme");
    let found = scan(&dest).unwrap();
    assert!(found.errors.is_empty());
    let installed = &found.extensions[0];
    let relative = Path::new("themes/local-theme.json");
    assert_eq!(
        installed.files.themes,
        [dest.join("local-theme").join(relative)]
    );
    assert_eq!(
        fs::read(&installed.files.themes[0]).unwrap(),
        fs::read(source.join(relative)).unwrap()
    );
    fs::rename(&installed.dir, dest.join("renamed")).unwrap();
    assert_eq!(
        install(&source, &dest).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 1);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn install_cleans_up_rejected_extensions() {
    let root = TempDir::new().unwrap();
    let source = root.path().join("source");
    let dest = root.path().join("extensions");
    fs::create_dir(&source).unwrap();
    assert!(
        install(&source, &dest)
            .unwrap_err()
            .to_string()
            .contains(MANIFEST)
    );
    assert!(!dest.exists());
    for (manifest, reason) in [
        ("broken".to_owned(), "invalid extension.toml"),
        (
            format!("{MINIMAL}snippets = \"../outside.json\""),
            "leaves the extension folder",
        ),
        (
            format!("{MINIMAL}[language_servers.foo]"),
            "requires code extension support",
        ),
        (
            MINIMAL.replace("\"a\"", "\"../escape\""),
            "Invalid extension ID",
        ),
    ] {
        write(&source.join(MANIFEST), &manifest);
        assert!(
            install(&source, &dest)
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
    }

    write(&source.join(MANIFEST), MINIMAL);
    let nested_dest = source.join("extensions");
    assert_eq!(
        install(&source, &nested_dest).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(fs::read_dir(&nested_dest).unwrap().count(), 0);

    std::os::unix::fs::symlink(root.path(), source.join("link")).unwrap();
    assert_eq!(
        install(&source, &dest).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
}

#[test]
fn scaffolded_theme_extension_round_trips_through_scan() {
    let root = TempDir::new().unwrap();
    let dir = scaffold(root.path(), "my-theme", &[Kind::Theme]).unwrap();
    assert_eq!(dir, root.path().join("my-theme"));

    let found = scan(root.path()).unwrap();
    assert_eq!(found.errors, vec![]);
    assert_eq!(found.extensions.len(), 1);
    let extension = &found.extensions[0];
    assert_eq!(extension.id, "my-theme");
    assert_eq!(extension.name, "My Theme");
    assert_eq!(extension.version, "0.1.0");
    assert_eq!(
        extension.description.as_deref(),
        Some("My Theme, a NewVim extension.")
    );
    assert_eq!(extension.authors, Vec::<String>::new());
    assert_eq!(extension.dir, dir);
    assert_eq!(extension.level, Level::Data);
    assert_eq!(
        extension.files,
        Files {
            themes: vec![dir.join("themes/my-theme.json")],
            ..Files::default()
        }
    );

    let theme: serde_json_lenient::Value =
        serde_json_lenient::from_slice(&fs::read(dir.join("themes/my-theme.json")).unwrap())
            .unwrap();
    assert_eq!(theme["name"], "My Theme");
    assert_eq!(theme["themes"][0]["name"], "My Theme");
    assert_eq!(theme["themes"][0]["appearance"], "dark");
}

#[test]
fn scaffold_writes_one_parsable_file_per_kind() {
    let root = TempDir::new().unwrap();
    let all = [
        Kind::Theme,
        Kind::Language,
        Kind::Snippets,
        Kind::Keymap,
        Kind::Tasks,
    ];
    let dir = scaffold(root.path(), "demo2", &all).unwrap();

    let found = scan(root.path()).unwrap();
    assert_eq!(found.errors, vec![]);
    let extension = &found.extensions[0];
    assert_eq!(extension.level, Level::Data);
    assert_eq!(
        relative(extension, &extension.files.themes),
        ["themes/demo2.json"]
    );
    assert_eq!(
        relative(extension, &extension.files.languages),
        ["languages/demo2"]
    );
    assert_eq!(
        relative(extension, &extension.files.snippets),
        ["snippets/snippets.json"]
    );
    assert_eq!(
        relative(extension, &extension.files.keymaps),
        ["keymaps/demo2.json"]
    );
    assert_eq!(extension.files.tasks, Some(dir.join("tasks.json")));

    let json = |path: &str| -> serde_json_lenient::Value {
        serde_json_lenient::from_slice(&fs::read(dir.join(path)).unwrap()).unwrap()
    };
    assert_eq!(
        json("snippets/snippets.json")["TODO note"]["prefix"],
        "todo"
    );
    assert_eq!(
        json("keymaps/demo2.json")[0]["bindings"]["ctrl-alt-s"],
        "editor::SortLinesCaseSensitive"
    );
    assert_eq!(json("tasks.json")[0]["label"], "Demo2: say hello");

    let config: toml::Table =
        toml::from_str(&fs::read_to_string(dir.join("languages/demo2/config.toml")).unwrap())
            .unwrap();
    assert_eq!(config["name"].as_str(), Some("Demo2"));
    assert_eq!(config["grammar"].as_str(), Some("json"));
    assert!(dir.join("languages/demo2/highlights.scm").is_file());
    assert!(
        !fs::read_to_string(dir.join(MANIFEST))
            .unwrap()
            .contains("{{")
    );
}

#[test]
fn scaffold_refuses_existing_folder_and_bad_names() {
    let root = TempDir::new().unwrap();
    scaffold(root.path(), "taken", &[]).unwrap();
    fs::write(root.path().join("taken/keep.txt"), "mine").unwrap();

    let error = scaffold(root.path(), "taken", &[Kind::Theme]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(
        fs::read_to_string(root.path().join("taken/keep.txt")).unwrap(),
        "mine"
    );
    assert!(!root.path().join("taken/themes").exists());

    for name in ["", "Caps", "my_theme", "9lives", "-x", "a/b", "..", "a b"] {
        let error = scaffold(root.path(), name, &[]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{name:?}");
    }
}

#[test]
fn zed_style_extension_is_found_as_written() {
    let root = TempDir::new().unwrap();
    let dir = root.path().join("zed-ext");
    write(
        &dir.join(MANIFEST),
        r#"
id = "zed-ext"
name = "Zed Ext"
version = "0.2.1"
schema_version = 1
authors = ["Ann <ann@example.com>"]
description = "Themes and snippets"
repository = "https://example.com/zed-ext"
snippets = ["./more/rust.json"]
"#,
    );
    write(&dir.join("themes/b.json"), "{}");
    write(&dir.join("themes/a.json"), "{}");
    write(&dir.join("themes/README.md"), "not a theme");
    write(&dir.join("icon_themes/icons.json"), "{}");
    write(&dir.join("languages/foo/config.toml"), "name = \"Foo\"");
    write(&dir.join("languages/foo/highlights.scm"), "");
    write(&dir.join("languages/no-config/highlights.scm"), "");
    write(&dir.join("snippets.json"), "{}");
    write(&dir.join("more/rust.json"), "{}");

    let found = scan(root.path()).unwrap();
    assert_eq!(found.errors, vec![]);
    let extension = &found.extensions[0];
    assert_eq!(extension.name, "Zed Ext");
    assert_eq!(extension.authors, ["Ann <ann@example.com>"]);
    assert_eq!(extension.level, Level::Data);
    assert_eq!(
        relative(extension, &extension.files.themes),
        ["themes/a.json", "themes/b.json"]
    );
    assert_eq!(
        relative(extension, &extension.files.icon_themes),
        ["icon_themes/icons.json"]
    );
    assert_eq!(
        relative(extension, &extension.files.languages),
        ["languages/foo"]
    );
    assert_eq!(
        relative(extension, &extension.files.snippets),
        ["more/rust.json", "snippets.json"]
    );
    assert_eq!(extension.files.keymaps, Vec::<PathBuf>::new());
    assert_eq!(extension.files.tasks, None);
}

#[test]
fn broken_extensions_are_reported_and_the_scan_goes_on() {
    let root = TempDir::new().unwrap();
    write(&root.path().join("a-good/extension.toml"), MINIMAL);
    write(
        &root.path().join("b-bad-toml/extension.toml"),
        "id = \"b\"\nname = ",
    );
    write(
        &root.path().join("c-no-version/extension.toml"),
        "id = \"c\"\nname = \"C\"",
    );
    fs::create_dir_all(root.path().join("d-no-manifest")).unwrap();
    write(&root.path().join("e-duplicate/extension.toml"), MINIMAL);
    write(
        &root.path().join("f-escape/extension.toml"),
        &format!("{MINIMAL}snippets = \"../a-good/extension.toml\"\n").replace("\"a\"", "\"f\""),
    );
    write(
        &root.path().join("g-missing-snippets/extension.toml"),
        &format!("{MINIMAL}snippets = \"gone.json\"\n").replace("\"a\"", "\"g\""),
    );
    fs::create_dir_all(root.path().join(".hidden")).unwrap();
    write(&root.path().join("loose-file.txt"), "");

    let found = scan(root.path()).unwrap();
    assert_eq!(ids(&found.extensions.iter().collect::<Vec<_>>()), ["a"]);
    let errors: Vec<String> = found
        .errors
        .iter()
        .map(|error| {
            let folder = error.dir.file_name().unwrap().to_string_lossy();
            let reason = error.reason.lines().next().unwrap();
            format!("{folder}: {reason}")
        })
        .collect();
    assert_eq!(
        errors,
        [
            "b-bad-toml: invalid extension.toml: string values must be quoted, expected literal string",
            "c-no-version: invalid extension.toml: missing field `version`",
            "d-no-manifest: no extension.toml",
            &format!(
                "e-duplicate: id \"a\" is already used by {}",
                root.path().join("a-good").display()
            ),
            "f-escape: snippets path \"../a-good/extension.toml\" leaves the extension folder",
            "g-missing-snippets: snippets file \"gone.json\" not found",
        ]
    );
}

#[cfg(unix)]
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test may block briefly on mkfifo"
)]
fn a_pipe_in_place_of_the_manifest_is_reported_not_read() {
    let root = TempDir::new().unwrap();
    let dir = root.path().join("pipe");
    std::fs::create_dir_all(&dir).unwrap();
    #[allow(
        clippy::disallowed_methods,
        reason = "a synchronous test may block on a short mkfifo"
    )]
    let made = std::process::Command::new("mkfifo")
        .arg(dir.join(MANIFEST))
        .status()
        .unwrap();
    assert!(made.success());
    // Reading a pipe with no writer never returns.
    let scan = scan(root.path()).unwrap();
    assert_eq!(scan.errors.len(), 1);
    assert!(scan.extensions.is_empty());
}

#[test]
fn missing_extensions_folder_is_an_empty_scan() {
    let root = TempDir::new().unwrap();
    assert_eq!(scan(&root.path().join("nope")).unwrap(), Scan::default());
}

#[test]
fn code_extensions_are_classified_as_code() {
    let root = TempDir::new().unwrap();
    let cases = [
        (
            "lsp",
            "[language_servers.foo-ls]\nlanguages = [\"Foo\"]\n",
            None,
        ),
        (
            "grammar",
            "[grammars.foo]\nrepository = \"https://x\"\nrev = \"1\"\n",
            None,
        ),
        ("dap", "[debug_adapters.foo]\n", None),
        ("lib", "[lib]\nkind = \"Rust\"\n", None),
        ("wasm", "", Some("extension.wasm")),
        ("rust", "", Some("Cargo.toml")),
        ("prebuilt", "", Some("grammars/foo.wasm")),
        ("empty-tables", "[grammars]\n[language_servers]\n", None),
    ];
    for (id, extra, file) in cases {
        let dir = root.path().join(id);
        write(
            &dir.join(MANIFEST),
            &format!("id = \"{id}\"\nname = \"{id}\"\nversion = \"1\"\n{extra}"),
        );
        if let Some(file) = file {
            write(&dir.join(file), "");
        }
    }
    let found = scan(root.path()).unwrap();
    assert_eq!(found.errors, vec![]);
    let levels: Vec<(String, Level)> = found
        .extensions
        .iter()
        .map(|e| (e.id.clone(), e.level))
        .collect();
    assert_eq!(
        levels,
        [
            ("dap".to_string(), Level::Code("debug_adapters")),
            ("empty-tables".to_string(), Level::Data),
            ("grammar".to_string(), Level::Code("grammars")),
            ("lib".to_string(), Level::Code("lib")),
            ("lsp".to_string(), Level::Code("language_servers")),
            ("prebuilt".to_string(), Level::Code("grammars")),
            ("rust".to_string(), Level::Code("Cargo.toml")),
            ("wasm".to_string(), Level::Code("extension.wasm")),
        ]
    );
}

#[test]
fn changes_since_reports_added_removed_and_changed() {
    let root = TempDir::new().unwrap();
    let theme = scaffold(root.path(), "theme", &[Kind::Theme]).unwrap();
    let lang = scaffold(root.path(), "lang", &[Kind::Language]).unwrap();
    scaffold(root.path(), "gone", &[Kind::Snippets]).unwrap();
    scaffold(root.path(), "same", &[Kind::Keymap]).unwrap();
    let before = scan(root.path()).unwrap();

    assert!(scan(root.path()).unwrap().changes_since(&before).is_empty());

    write(&theme.join("themes/theme.json"), "{ \"edited\": true }");
    write(&lang.join("languages/lang/outline.scm"), "(pair) @item");
    fs::remove_dir_all(root.path().join("gone")).unwrap();
    scaffold(root.path(), "new", &[Kind::Tasks]).unwrap();
    // A folder that stops loading is reported as removed, not changed.
    write(&root.path().join("same/extension.toml"), "broken");
    let after = scan(root.path()).unwrap();

    let changes = after.changes_since(&before);
    assert_eq!(ids(&changes.added), ["new"]);
    assert_eq!(ids(&changes.removed), ["gone", "same"]);
    let changed: Vec<(&str, &str)> = changes
        .changed
        .iter()
        .map(|(old, new)| (old.id.as_str(), new.id.as_str()))
        .collect();
    assert_eq!(changed, [("lang", "lang"), ("theme", "theme")]);
}

fn cli(args: &[&str], dir: &Path) -> (i32, String) {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut out = Vec::new();
    let code = run_cli(&args, dir, &mut out);
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn cli_new_list_and_path() {
    let root = TempDir::new().unwrap();
    let dir = root.path().join("extensions");

    assert_eq!(cli(&["path"], &dir), (0, format!("{}\n", dir.display())));
    assert_eq!(
        cli(&["list"], &dir),
        (0, format!("No extensions in {}\n", dir.display()))
    );

    let (code, out) = cli(&["new", "--theme", "nice", "--snippets"], &dir);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        format!(
            "Created {}\nNewVim loads it on start and reloads it when its files change.\n",
            dir.join("nice").display()
        )
    );
    let found = scan(&dir).unwrap();
    assert_eq!(found.extensions[0].files.themes.len(), 1);
    assert_eq!(found.extensions[0].files.snippets.len(), 1);
    assert_eq!(found.extensions[0].files.tasks, None);

    let elsewhere = root.path().join("elsewhere");
    let (code, out) = cli(
        &[
            "new",
            "other",
            "--tasks",
            "--dir",
            &elsewhere.display().to_string(),
        ],
        &dir,
    );
    assert_eq!(code, 0);
    assert_eq!(
        out,
        format!("Created {}\n", elsewhere.join("other").display())
    );

    write(&dir.join("broken/extension.toml"), "nope");
    write(
        &dir.join("lsp/extension.toml"),
        "id = \"lsp\"\nname = \"L\"\nversion = \"2.0.0\"\n[language_servers.x]\n",
    );
    let (code, out) = cli(&["list"], &dir);
    assert_eq!(code, 0);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[0],
        format!(
            "lsp 2.0.0  code (language_servers)  {}",
            dir.join("lsp").display()
        )
    );
    assert_eq!(
        lines[1],
        format!("nice 0.1.0  data  {}", dir.join("nice").display())
    );
    assert!(
        lines[2].starts_with(&format!(
            "broken  {}: invalid extension.toml",
            dir.join("broken").display()
        )),
        "{}",
        lines[2]
    );
}

#[test]
fn cli_errors_and_usage() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let usage = cli::USAGE;

    assert_eq!(cli(&[], dir), (2, usage.to_string()));
    assert_eq!(cli(&["help"], dir), (0, usage.to_string()));
    assert_eq!(cli(&["frobnicate"], dir), (2, usage.to_string()));
    assert_eq!(cli(&["new"], dir), (2, usage.to_string()));
    assert_eq!(cli(&["new", "a", "b"], dir), (2, usage.to_string()));
    assert_eq!(cli(&["new", "a", "--color"], dir), (2, usage.to_string()));
    assert_eq!(cli(&["new", "a", "--dir"], dir), (2, usage.to_string()));
    assert_eq!(cli(&["list", "extra"], dir), (2, usage.to_string()));

    let (code, out) = cli(&["new", "Bad_Name"], dir);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "error: \"Bad_Name\" is not a valid extension name: use lowercase letters, digits and dashes, starting with a letter\n"
    );

    cli(&["new", "twice"], dir);
    assert_eq!(
        cli(&["new", "twice"], dir),
        (
            1,
            format!("error: {} already exists\n", dir.join("twice").display())
        )
    );
}
