use db::{AppDatabase, AppMigrator, DomainMigration, RELEASE_CHANNEL, db_path, open_db};
use release_channel::ReleaseChannel;
use sqlez::domain::Domain;
use sqlez_macros::sql;

enum SavedWorkspaceFixture {}

impl Domain for SavedWorkspaceFixture {
    const NAME: &str = "saved_workspace_fixture";
    const MIGRATIONS: &[&str] =
        &[sql!(CREATE TABLE saved_workspaces(id INTEGER PRIMARY KEY, root TEXT NOT NULL);)];
}

db::inventory::submit! {
    DomainMigration {
        name: SavedWorkspaceFixture::NAME,
        migrations: SavedWorkspaceFixture::MIGRATIONS,
        dependencies: &[],
        should_allow_migration_change: SavedWorkspaceFixture::should_allow_migration_change,
    }
}

#[test]
fn pre_alpha_app_database_preserves_dev_workspaces_in_isolated_user_data_dir() {
    let tempdir = tempfile::Builder::new()
        .prefix("newvim-user-data-dir-")
        .tempdir()
        .unwrap();
    let user_data_dir = tempdir.path();

    let custom_data_dir =
        paths::set_custom_data_dir(user_data_dir.to_str().expect("valid UTF-8 temp path"));
    let db_dir = paths::database_dir();
    assert_eq!(
        db_dir.as_path(),
        custom_data_dir.join("db").as_path(),
        "isolated user-data-dir must own database_dir: {} vs {}",
        db_dir.display(),
        custom_data_dir.display(),
    );

    if option_env!("ZED_RELEASE_CHANNEL").is_none() && std::env::var("ZED_RELEASE_CHANNEL").is_err()
    {
        assert_eq!(*RELEASE_CHANNEL, ReleaseChannel::PreAlpha);
    }

    // Seed an existing `dev`-channel database inside the isolated user-data directory.
    {
        let dev_db = gpui::block_on(open_db::<AppMigrator>(db_dir, ReleaseChannel::Dev));
        assert!(dev_db.persistent());
        gpui::block_on(dev_db.write(|conn| {
            conn.exec("INSERT INTO saved_workspaces(root) VALUES ('/isolated/workspace')")?()?;
            db::anyhow::Ok(())
        }))
        .unwrap();
    }

    let expected_db = db_path(db_dir, ReleaseChannel::Dev);
    assert!(expected_db.exists());
    assert_eq!(db_path(db_dir, ReleaseChannel::PreAlpha), expected_db);

    // Open through the production AppDatabase::new() entrypoint under the default release channel.
    if matches!(
        *RELEASE_CHANNEL,
        ReleaseChannel::Dev | ReleaseChannel::PreAlpha
    ) {
        let app_db = AppDatabase::new();
        assert!(app_db.0.persistent());
        let loaded: Option<String> = app_db
            .0
            .select_row("SELECT root FROM saved_workspaces WHERE id = 1")
            .unwrap()()
        .unwrap();
        assert_eq!(loaded.as_deref(), Some("/isolated/workspace"));
        assert!(
            !db_dir.join("0-pre-alpha").exists(),
            "pre-alpha must stay on 0-dev instead of creating a separate 0-pre-alpha directory"
        );
    }
}
