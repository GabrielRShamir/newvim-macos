//! The modules of this build. The project tree is part of the core editor.
//! Optional modules are enabled by their Cargo features.

use newvim_module::Module;

#[path = "project_tree.rs"]
mod project_tree;

/// Every module compiled into this binary, in keymap load order.
pub static MODULES: &[Module] = &[
    project_tree::MODULE,
    #[cfg(feature = "vim")]
    Module::new("vim", "Vim and Helix modal editing", init_vim)
        .keymap(newvim_module::Keymap::Asset(settings::VIM_KEYMAP_PATH))
        .active_when(|cx| {
            use settings::Settings as _;
            vim_mode_setting::VimModeSetting::get_global(cx).0
                || vim_mode_setting::HelixModeSetting::get_global(cx).0
        }),
    #[cfg(feature = "org")]
    newvim_org_ui::MODULE,
    #[cfg(feature = "which-key")]
    Module::new(
        "which-key",
        "Shows what the next key can do after a prefix key",
        which_key::init,
    ),
    #[cfg(feature = "welcome")]
    newvim_welcome::MODULE,
    #[cfg(feature = "playground")]
    newvim_playground::MODULE,
    #[cfg(feature = "arcade")]
    newvim_arcade::MODULE,
    #[cfg(feature = "tailscale")]
    newvim_tailnet::MODULE,
    #[cfg(feature = "tabs")]
    newvim_tabs_ui::MODULE,
    #[cfg(feature = "terminal")]
    terminal_view::MODULE,
    #[cfg(feature = "workspace-tools")]
    newvim_workspace_tools::MODULE,
    #[cfg(feature = "previews")]
    Module::new("previews", "Images and rendered Markdown", |cx| {
        image_viewer::init(cx);
        markdown_preview::init(cx);
    }),
    #[cfg(feature = "settings-ui")]
    Module::new(
        "settings-ui",
        "Every setting in a window, with search",
        settings_ui::init,
    ),
    #[cfg(feature = "keymap-editor")]
    Module::new(
        "keymap-editor",
        "Search key bindings and rebind by pressing keys",
        |cx| {
            keymap_editor::init(cx);
            cx.observe_global::<crate::config::KeymapsReloaded>(|cx| {
                keymap_editor::KeymapEventChannel::trigger_keymap_changed(cx)
            })
            .detach();
        },
    ),
    #[cfg(feature = "theme-selector")]
    Module::new(
        "theme-selector",
        "Theme and icon theme pickers with live preview",
        theme_selector::init,
    ),
];

#[cfg(feature = "vim")]
fn init_vim(cx: &mut gpui::App) {
    use gpui::AppContext as _;
    vim::init(cx);
    cx.observe_new(|workspace: &mut workspace::Workspace, window, cx| {
        let Some(window) = window else { return };
        let mode_indicator = cx.new(|cx| vim::ModeIndicator::new(window, cx));
        workspace.status_bar().update(cx, |status_bar, cx| {
            status_bar.add_right_item(mode_indicator, window, cx);
        });
    })
    .detach();
}
