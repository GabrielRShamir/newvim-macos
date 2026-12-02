//! The one interface every NewVim feature sits behind (docs/adr/0001).
//!
//! A module is a crate that exposes a [`Module`] value. `crates/newvim` lists the modules
//! of a build in one place, each behind a Cargo feature, and does nothing else with them
//! than what this file describes: call `init` once, and bind `keymap` while `is_active`.

use gpui::App;

/// Default key bindings of a module, as keymap-file JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keymap {
    /// The module has no key bindings of its own.
    None,
    /// Path of a keymap file among the app's embedded assets, e.g. `keymaps/vim.json`.
    Asset(&'static str),
    /// Keymap JSON compiled into the module's own crate.
    Inline(&'static str),
}

/// A feature of the editor: its actions, settings and default key bindings.
#[derive(Clone, Copy)]
pub struct Module {
    /// Short stable name. Also the name of the Cargo feature that includes the module.
    pub name: &'static str,
    /// One line for the module list.
    pub summary: &'static str,
    /// Registers the module's actions and settings. Called once at startup.
    pub init: fn(&mut App),
    /// Bound after the base keymap and before the user's keymap, while `is_active`.
    pub keymap: Keymap,
    /// Whether the module's key bindings apply right now (for example: Vim mode is on).
    /// Checked whenever settings change.
    pub is_active: fn(&App) -> bool,
}

impl Module {
    /// A module whose key bindings (if any) always apply.
    pub const fn new(name: &'static str, summary: &'static str, init: fn(&mut App)) -> Self {
        Module {
            name,
            summary,
            init,
            keymap: Keymap::None,
            is_active: |_| true,
        }
    }

    /// Give the module default key bindings.
    pub const fn keymap(mut self, keymap: Keymap) -> Self {
        self.keymap = keymap;
        self
    }

    /// Bind the module's keys only while `is_active` returns true.
    pub const fn active_when(mut self, is_active: fn(&App) -> bool) -> Self {
        self.is_active = is_active;
        self
    }
}

/// The key bindings to load for `modules`, in order, skipping inactive modules.
pub fn active_keymaps<'a>(modules: &'a [Module], cx: &App) -> Vec<(&'a str, Keymap)> {
    modules
        .iter()
        .filter(|module| module.keymap != Keymap::None && (module.is_active)(cx))
        .map(|module| (module.name, module.keymap))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn only_active_modules_contribute_keymaps(cx: &mut gpui::TestAppContext) {
        let modules = [
            Module::new("plain", "no keys", |_| {}),
            Module::new("always", "has keys", |_| {}).keymap(Keymap::Inline("[]")),
            Module::new("off", "inactive", |_| {})
                .keymap(Keymap::Asset("keymaps/off.json"))
                .active_when(|_| false),
        ];
        cx.update(|cx| {
            assert_eq!(
                active_keymaps(&modules, cx),
                [("always", Keymap::Inline("[]"))]
            );
        });
    }
}
