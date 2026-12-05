//! The menu bar. Everything a newcomer needs is reachable here without knowing a key
//! binding; the menus show the current binding next to each item.

use gpui::{App, Menu, MenuItem, OsAction, PromptLevel, Window, actions};
use util::ResultExt as _;

actions!(
    newvim,
    [
        /// Hides the application.
        #[action(deprecated_aliases = ["zed::Hide"])]
        Hide,
        /// Hides every other application.
        #[action(deprecated_aliases = ["zed::HideOthers"])]
        HideOthers,
        /// Shows all hidden applications.
        #[action(deprecated_aliases = ["zed::ShowAll"])]
        ShowAll,
        /// Minimizes the active window.
        #[action(deprecated_aliases = ["zed::Minimize"])]
        Minimize,
        /// Zooms the active window.
        #[action(deprecated_aliases = ["zed::Zoom"])]
        Zoom,
    ]
);

const REPOSITORY_URL: &str = "https://github.com/GabrielRShamir/newvim-macos";

pub fn init(version: &'static str, cx: &mut App) {
    cx.on_action(|_: &zed_actions::OpenDocs, cx| cx.open_url(&format!("{REPOSITORY_URL}#readme")));
    cx.on_action(|_: &zed_actions::feedback::FileBugReport, cx| {
        cx.open_url(&format!("{REPOSITORY_URL}/issues/new"))
    });
    // Ask about unsaved files first; a cancelled prompt keeps the app open.
    cx.on_action(|_: &zed_actions::Quit, cx| {
        cx.spawn(async move |cx| {
            let windows: Vec<_> = cx.update(|cx| {
                cx.windows()
                    .into_iter()
                    .filter_map(|window| window.downcast::<workspace::MultiWorkspace>())
                    .collect()
            });
            if workspace::prepare_windows_to_quit(&windows, cx).await {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Minimize, cx| on_active_window(cx, |window, _| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| on_active_window(cx, |window, _| window.zoom_window()));
    cx.on_action(|_: &zed_actions::ToggleFullScreen, cx| {
        on_active_window(cx, |window, cx| {
            let simple = cfg!(target_os = "macos")
                && (window.is_simple_fullscreen()
                    || (!window.is_fullscreen()
                        && <workspace::WorkspaceSettings as settings::Settings>::get_global(cx)
                            .fullscreen_mode
                            == settings::FullscreenMode::Simple));
            if simple {
                window.toggle_simple_fullscreen();
            } else {
                window.toggle_fullscreen();
            }
        })
    });
    cx.on_action(move |_: &zed_actions::About, cx| {
        on_active_window(cx, move |window, cx| {
            let detail =
                "A plain text editor made of switchable modules.\nNo AI, no telemetry, no sign-in.";
            drop(window.prompt(
                PromptLevel::Info,
                &format!("NewVim {version}"),
                Some(detail),
                &["OK"],
                cx,
            ));
        })
    });
    cx.set_menus(menus());
}

/// Runs `f` on the active window after the current update ends. A global action handler runs
/// while the key press or menu click is still updating that window, and updating it again from
/// inside fails ("window not found"), so the action did nothing.
fn on_active_window(cx: &mut App, f: impl FnOnce(&mut Window, &mut App) + 'static) {
    if let Some(window) = cx.active_window() {
        cx.defer(move |cx| {
            window.update(cx, |_, window, cx| f(window, cx)).log_err();
        });
    }
}

fn menus() -> Vec<Menu> {
    vec![
        Menu::new("NewVim").items([
            MenuItem::action("About NewVim", zed_actions::About),
            MenuItem::separator(),
            #[cfg(feature = "welcome")]
            MenuItem::action("Editing Style…", newvim_welcome::EditingStyle),
            MenuItem::action("Settings…", zed_actions::OpenSettings),
            MenuItem::action("Key Bindings…", zed_actions::OpenKeymap),
            #[cfg(feature = "extensions")]
            MenuItem::action("Extensions…", crate::extensions::OpenExtensions),
            MenuItem::action("Theme…", zed_actions::theme_selector::Toggle::default()),
            MenuItem::separator(),
            MenuItem::action("Open Settings File", zed_actions::OpenSettingsFile),
            MenuItem::action("Open Key Bindings File", zed_actions::OpenKeymapFile),
            MenuItem::action("Show Default Settings", crate::OpenDefaultSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", gpui::SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide NewVim", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit NewVim", zed_actions::Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New", workspace::NewFile),
            MenuItem::action("New Window", workspace::NewWindow),
            MenuItem::separator(),
            MenuItem::action("Open…", workspace::Open::default()),
            MenuItem::action("Go to File…", workspace::ToggleFileFinder::default()),
            #[cfg(feature = "tailscale")]
            MenuItem::action("Open on Another Device…", newvim_tailnet::TailscalePeers),
            MenuItem::separator(),
            MenuItem::action("Save", workspace::Save { save_intent: None }),
            MenuItem::action("Save As…", workspace::SaveAs),
            MenuItem::action("Save All", workspace::SaveAll { save_intent: None }),
            MenuItem::separator(),
            MenuItem::action(
                "Close Tab",
                workspace::CloseActiveItem {
                    save_intent: None,
                    close_pinned: false,
                },
            ),
            MenuItem::action("Close Window", workspace::CloseWindow),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", editor::actions::Undo, OsAction::Undo),
            MenuItem::os_action("Redo", editor::actions::Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", editor::actions::Cut, OsAction::Cut),
            MenuItem::os_action("Copy", editor::actions::Copy, OsAction::Copy),
            MenuItem::os_action("Paste", editor::actions::Paste, OsAction::Paste),
            MenuItem::os_action(
                "Select All",
                editor::actions::SelectAll,
                OsAction::SelectAll,
            ),
            MenuItem::separator(),
            MenuItem::action("Find", zed_actions::buffer_search::Deploy::find()),
            MenuItem::action(
                "Find and Replace",
                zed_actions::buffer_search::Deploy::replace(),
            ),
            MenuItem::action("Find in Folder", workspace::DeploySearch::default()),
            MenuItem::separator(),
            MenuItem::action("Toggle Comment", editor::actions::ToggleComments::default()),
        ]),
        Menu::new("View").items([
            MenuItem::action("Command Palette…", zed_actions::command_palette::Toggle),
            MenuItem::action("Files", zed_actions::project_panel::Toggle),
            #[cfg(feature = "workspace-tools")]
            MenuItem::action(
                "Project Diagnostics",
                newvim_workspace_tools::ShowDiagnostics,
            ),
            #[cfg(feature = "terminal")]
            MenuItem::action("Terminal", terminal_view::terminal_panel::Toggle),
            #[cfg(feature = "previews")]
            MenuItem::action("Markdown Preview", markdown_preview::OpenPreview),
            #[cfg(feature = "previews")]
            MenuItem::action(
                "Markdown Preview to the Side",
                markdown_preview::OpenPreviewToTheSide,
            ),
            MenuItem::separator(),
            MenuItem::action(
                "Zoom In",
                zed_actions::IncreaseBufferFontSize { persist: false },
            ),
            MenuItem::action(
                "Zoom Out",
                zed_actions::DecreaseBufferFontSize { persist: false },
            ),
            MenuItem::action(
                "Reset Zoom",
                zed_actions::ResetBufferFontSize { persist: false },
            ),
            MenuItem::separator(),
            MenuItem::action("Split Right", workspace::SplitRight::default()),
            MenuItem::action("Split Down", workspace::SplitDown::default()),
            MenuItem::action("Next Pane", workspace::ActivateNextPane),
        ]),
        Menu::new("Go").items([
            MenuItem::action("Back", workspace::GoBack),
            MenuItem::action("Forward", workspace::GoForward),
            MenuItem::separator(),
            MenuItem::action("Go to Line…", editor::actions::ToggleGoToLine),
            #[cfg(feature = "workspace-tools")]
            MenuItem::action("File Outline…", zed_actions::outline::ToggleOutline),
            #[cfg(feature = "workspace-tools")]
            MenuItem::action("Go to Project Symbol…", workspace::ToggleProjectSymbols),
            #[cfg(feature = "workspace-tools")]
            MenuItem::action("Switch Tab…", newvim_workspace_tools::SwitchTab::default()),
            #[cfg(feature = "org")]
            MenuItem::action("Agenda", newvim_org_ui::Agenda),
            MenuItem::action("Next Tab", workspace::ActivateNextItem::default()),
            MenuItem::action("Previous Tab", workspace::ActivatePreviousItem::default()),
        ]),
        #[cfg(feature = "workspace-tools")]
        Menu::new("Git").items([
            MenuItem::action("Git Status", newvim_workspace_tools::Status),
            MenuItem::action("Git Diff", newvim_workspace_tools::Diff),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
        ]),
        Menu::new("Help").items([
            #[cfg(feature = "playground")]
            MenuItem::action("Key Binding Playground", newvim_playground::KeyPlayground),
            MenuItem::action("Show Default Key Bindings", zed_actions::OpenDefaultKeymap),
            MenuItem::separator(),
            MenuItem::action("Documentation", zed_actions::OpenDocs),
            MenuItem::action("Report a Bug", zed_actions::feedback::FileBugReport),
        ]),
    ]
}

#[cfg(test)]
mod tests {
    // Job 0072: Ctrl-Cmd-F did nothing while the green button worked.
    #[gpui::test]
    fn ctrl_cmd_f_toggles_full_screen(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let store = settings::SettingsStore::test(cx);
            cx.set_global(store);
            super::init("test", cx);
            cx.bind_keys([gpui::KeyBinding::new(
                "ctrl-cmd-f",
                zed_actions::ToggleFullScreen,
                None,
            )]);
        });
        let window = cx.add_empty_window();
        window.update(|window, _| window.activate_window());
        window.simulate_keystrokes("ctrl-cmd-f");
        assert!(window.update(|window, _| window.is_fullscreen()));
        window.simulate_keystrokes("ctrl-cmd-f");
        assert!(!window.update(|window, _| window.is_fullscreen()));
    }

    #[gpui::test]
    fn full_screen_action_resolves_under_both_names(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            for name in ["newvim::ToggleFullScreen", "zed::ToggleFullScreen"] {
                assert!(
                    cx.build_action(name, None).is_ok(),
                    "{name} is not an action"
                );
            }
        });
    }
}
