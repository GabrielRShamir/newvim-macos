#!/usr/bin/env python3
"""Generate assets/themes/newvim/newvim.json: "NewVim Arcade" (dark) and "NewVim Arcade Light".

Uses One Dark's key set as the schema so every key the theme loader knows is covered,
then asserts every key was re-coloured and that text meets WCAG contrast in both themes.
Run: python3 scripts/gen_newvim_theme.py
"""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Tokens, sampled from the logo (amber #FCB43C, crimson #A81830, vim green #009024, silver #CCCCCC)
# and lifted where needed so text stays legible on the dark editor.
DARK = dict(
    ink="#0f0d11", editor="#141217", surface="#1b181e", elevated="#241f27",
    hover="#2c2630", active="#372f3a", border="#2f2832", border_variant="#231e26",
    text="#e2e2e8", text_muted="#a3a1ad", text_dim="#6f6c7a", editor_fg="#cfcfd8",
    line_number="#777381", active_line="#1c1920", punct="#8a8794",
    amber="#fcb43c", amber_deep="#f0a818", gold="#fcd848", gold_fill="#fcd848", amber_fill="#fcb43c", pill_ink="#0f0d11",
    crimson="#e0485e", crimson_deep="#a81830",
    green="#5fd16a", vim_green="#007818", cyan="#6cc4d8", silver="#cccccc", white="#f5f5f7",
    violet="#b48cf0",
    # NewVim screens (start page, Settings, Console), from the approved mockups.
    well="#09080b", cartridge="#2e2a35", bezel="#efe6d2", bezel_ink="#5a4f3f", crt="#0f0d11",
)
ANSI_DARK = {  # name: (normal, bright, dim)
    "black": ("#1b181e", "#4c4853", "#0f0d11"), "red": ("#e0485e", "#f0707f", "#a81830"),
    "green": ("#5fd16a", "#86e28e", "#009024"), "yellow": ("#fcb43c", "#fcd848", "#c08420"),
    "blue": ("#6c9ee8", "#92b8f0", "#4a72b0"), "magenta": ("#b48cf0", "#cbaef5", "#7d5fb0"),
    "cyan": ("#6cc4d8", "#94d8e6", "#4a8e9e"), "white": ("#cfcfd8", "#f5f5f7", "#8a8794"),
}

# A true light theme (decision D037), not a paper tint: cool white surfaces, the logo's
# colours darkened until they read as text, and the bright amber kept for fills.
LIGHT = dict(
    ink="#eceaf0", editor="#fbfafc", surface="#f3f2f6", elevated="#ffffff",
    hover="#e7e5ec", active="#dcd9e3", border="#d3d0da", border_variant="#e4e2e9",
    text="#1d1a22", text_muted="#55525e", text_dim="#7a7682", editor_fg="#2a2730",
    line_number="#8b8794", active_line="#f1eff5", punct="#6c6875",
    amber="#8f5300", amber_deep="#7d4800", gold="#7a6000", gold_fill="#fcd848", amber_fill="#fcb43c", pill_ink="#1a1206",
    crimson="#b3122e", crimson_deep="#a81830",
    green="#1b7628", vim_green="#007818", cyan="#0b6a80", silver="#5a5866", white="#ffffff",
    violet="#6b3dbb",
    well="#e6e4eb", cartridge="#ffffff", bezel="#e4dac3", bezel_ink="#4f4537", crt="#fbfafc",
)
ANSI_LIGHT = {
    "black": ("#1d1a22", "#55525e", "#3a3641"), "red": ("#b3122e", "#d0304a", "#8a0e24"),
    "green": ("#1b7628", "#2a8f38", "#145a1e"), "yellow": ("#8f5300", "#a86a00", "#6e4000"),
    "blue": ("#2a5cb0", "#3f72c8", "#1f4888"), "magenta": ("#6b3dbb", "#8357cf", "#522e90"),
    "cyan": ("#0b6a80", "#1a8199", "#085263"), "white": ("#8a8794", "#a9a5b1", "#6c6875"),
}

# Vim mode pills: crates/vim's ModeIndicator draws a pill when the background is set,
# so every mode needs both keys or it silently falls back to plain "-- MODE --" text.
PILLS = {  # mode: (background, text)
    "normal": ("amber_fill", "pill_ink"), "insert": ("vim_green", "white"), "replace": ("gold_fill", "pill_ink"),
    "visual": ("crimson_deep", "white"), "visual_line": ("crimson_deep", "white"),
    "visual_block": ("crimson_deep", "white"),
    "helix_normal": ("amber_fill", "pill_ink"), "helix_select": ("crimson_deep", "white"),
}


def luminance(hex_):
    r, g, b = (int(hex_[i:i + 2], 16) / 255 for i in (1, 3, 5))
    lin = lambda v: v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)


def contrast(a, b):
    la, lb = sorted((luminance(a), luminance(b)), reverse=True)
    return (la + 0.05) / (lb + 0.05)


def blend(fg, alpha_hex, bg):
    a = int(alpha_hex, 16) / 255
    mix = (round(int(fg[i:i + 2], 16) * a + int(bg[i:i + 2], 16) * (1 - a)) for i in (1, 3, 5))
    return "#" + "".join(f"{v:02x}" for v in mix)


FOCUS_ALPHA = "b3"


def build(T, ansi):
    def c(name, alpha="ff"):
        return T[name] + alpha

    def status(fg, bg_alpha="1a", border=None):
        return {"": c(fg), ".background": c(fg, bg_alpha), ".border": c(border or fg, "66")}

    style = {
        # Focus ring is the text colour so it never reads as the amber selection beside it.
        "border": c("border"), "border.variant": c("border_variant"), "border.focused": c("text", FOCUS_ALPHA),
        "border.selected": c("amber_fill", "66"), "border.transparent": "#00000000", "border.disabled": c("border_variant"),
        "elevated_surface.background": c("elevated"), "surface.background": c("surface"), "background": c("ink"),
        "element.background": c("surface"), "element.hover": c("hover"), "element.active": c("active"),
        "element.selected": c("active"), "element.disabled": c("surface"),
        "drop_target.background": c("amber_fill", "26"),
        "ghost_element.background": "#00000000", "ghost_element.hover": c("hover"), "ghost_element.active": c("active"),
        "ghost_element.selected": c("active"), "ghost_element.disabled": c("surface"),
        "text": c("text"), "text.muted": c("text_muted"), "text.placeholder": c("text_dim"),
        "text.disabled": c("text_dim"), "text.accent": c("amber"),
        "icon": c("text"), "icon.muted": c("text_muted"), "icon.disabled": c("text_dim"),
        "icon.placeholder": c("text_muted"), "icon.accent": c("amber"),
        "status_bar.background": c("surface"), "title_bar.background": c("ink"),
        "title_bar.inactive_background": c("ink"), "toolbar.background": c("editor"),
        "tab_bar.background": c("surface"), "tab.inactive_background": c("surface"), "tab.active_background": c("editor"),
        "search.match_background": c("gold_fill", "40"), "search.active_match_background": c("amber_fill", "80"),
        "panel.background": c("surface"), "panel.focused_border": c("text", FOCUS_ALPHA),
        "pane.focused_border": c("text", FOCUS_ALPHA),
        "scrollbar.thumb.background": c("silver", "33"), "scrollbar.thumb.hover_background": c("silver", "55"),
        "scrollbar.thumb.border": "#00000000", "scrollbar.track.background": "#00000000",
        "scrollbar.track.border": c("border_variant"),
        "editor.foreground": c("editor_fg"), "editor.background": c("editor"), "editor.gutter.background": c("editor"),
        "editor.subheader.background": c("surface"), "editor.active_line.background": c("active_line"),
        "editor.highlighted_line.background": c("surface"), "editor.line_number": c("line_number"),
        "editor.active_line_number": c("amber"), "editor.hover_line_number": c("text_muted"),
        "editor.invisible": c("line_number"), "editor.wrap_guide": c("silver", "0d"),
        "editor.active_wrap_guide": c("silver", "1a"),
        "editor.document_highlight.read_background": c("cyan", "1a"),
        "editor.document_highlight.write_background": c("amber_fill", "26"),
        "terminal.background": c("editor"), "terminal.foreground": c("editor_fg"),
        "terminal.bright_foreground": c("text"), "terminal.dim_foreground": c("text_dim"),
        "link_text.hover": c("amber"),
        "version_control.added": c("green"), "version_control.modified": c("amber"),
        "version_control.deleted": c("crimson"), "version_control.word_added": c("green", "40"),
        "version_control.word_deleted": c("crimson", "40"),
        "version_control.conflict_marker.ours": c("green", "1a"),
        "version_control.conflict_marker.theirs": c("cyan", "1a"),
    }
    for name, (n, b, d) in ansi.items():
        style[f"terminal.ansi.{name}"] = n + "ff"
        style[f"terminal.ansi.bright_{name}"] = b + "ff"
        style[f"terminal.ansi.dim_{name}"] = d + "ff"

    for key, fg in {
        "conflict": "amber", "created": "green", "deleted": "crimson", "error": "crimson", "hidden": "text_dim",
        "hint": "cyan", "ignored": "text_dim", "info": "cyan", "modified": "amber", "predictive": "text_dim",
        "renamed": "cyan", "success": "green", "unreachable": "text_muted", "warning": "gold",
    }.items():
        for suffix, value in status(fg).items():
            style[key + suffix] = value

    for mode, (bg_, fg_) in PILLS.items():
        style[f"vim.{mode}.background"] = c(bg_)
        style[f"vim.{mode}.foreground"] = c(fg_)
    style["vim.yank.background"] = c("amber_fill", "40")
    style["vim.helix_jump_label.foreground"] = c("gold")

    # NewVim screens: start page, Settings and Console (crates/newvim_arcade and its users).
    style.update({
        "newvim.desk.background": c("ink"), "newvim.well.background": c("well"),
        "newvim.cartridge.background": c("cartridge"), "newvim.cartridge.border": c("border"),
        "newvim.title.foreground": c("amber"),
        "newvim.key_chip.background": c("elevated"), "newvim.key_chip.foreground": c("text_muted"),
        "newvim.key_chip.border": c("border"),
        "newvim.scanline": c("green", "8c"),
        "newvim.bezel.background": c("bezel"), "newvim.bezel.foreground": c("bezel_ink"),
        "newvim.crt.background": c("crt"), "newvim.changed_line.background": c("amber_fill", "26"),
    })

    # Player 0 is you: amber cursor and selection, matching the logo. Others are collaborator/multi-cursor colours.
    style["players"] = [{"cursor": c("amber"), "background": c("amber"), "selection": c("amber_fill", "3d")}] + [
        {"cursor": c(k), "background": c(k), "selection": c(k, "3d")}
        for k in ("cyan", "green", "violet", "crimson", "gold", "silver", "amber_deep")
    ]

    def s(color, italic=False, bold=False):
        return {"color": c(color), "font_style": "italic" if italic else None, "font_weight": 700 if bold else None}

    style["syntax"] = {
        "attribute": s("amber_deep"), "boolean": s("gold"), "comment": s("text_dim", italic=True),
        "comment.doc": s("text_muted", italic=True), "constant": s("gold"), "constructor": s("cyan"),
        "embedded": s("editor_fg"), "emphasis": s("amber", italic=True), "emphasis.strong": s("amber", bold=True),
        "enum": s("cyan"), "function": s("amber"), "hint": s("text_dim"), "keyword": s("crimson"),
        "label": s("amber_deep"), "link_text": s("cyan", italic=True), "link_uri": s("cyan"),
        "namespace": s("text_muted"), "number": s("gold"), "operator": s("editor_fg"), "predictive": s("text_dim", italic=True),
        "preproc": s("crimson"), "primary": s("editor_fg"), "property": s("text"), "punctuation": s("punct"),
        "punctuation.bracket": s("text_muted"), "punctuation.delimiter": s("punct"),
        "punctuation.list_marker": s("amber"), "punctuation.markup": s("amber"), "punctuation.special": s("crimson"),
        "selector": s("amber"), "selector.pseudo": s("cyan"), "string": s("green"), "string.escape": s("gold"),
        "string.regex": s("gold"), "string.special": s("gold"), "string.special.symbol": s("gold"),
        "tag": s("crimson"), "text.literal": s("green"), "title": s("amber", bold=True), "type": s("cyan"),
        "variable": s("editor_fg"), "variable.parameter": s("text"), "variable.special": s("violet"),
        "variant": s("cyan"), "diff.plus": s("green"), "diff.minus": s("crimson"),
    }
    return style


def check(name, T, style):
    """Self-checks; any failure stops the script before it writes."""
    def need(ratio, fg, bg, why):
        got = contrast(T[fg] if fg in T else fg, T[bg] if bg in T else bg)
        assert got >= ratio, (name, why, fg, bg, round(got, 2))

    # Same key set as the reference theme, so the loader sees a complete theme.
    # One Dark predates the vim.* and newvim.* keys; the Rust loader test checks their spelling.
    ref = json.loads((ROOT / "assets/themes/one/one.json").read_text())["themes"][0]["style"]
    ours = {k for k in style if not k.startswith(("vim.", "newvim."))}
    assert ours == set(ref), (name, ours ^ set(ref))
    assert set(style["syntax"]) == set(ref["syntax"]), set(ref["syntax"]) ^ set(style["syntax"])

    # WCAG: body text 4.5:1, comments and dim UI 3:1, on the editor background.
    for key in ("text", "text_muted", "editor_fg", "amber", "amber_deep", "crimson", "green", "cyan", "gold", "violet"):
        need(4.5, key, "editor", "text on editor")
    for key in ("text_dim", "punct", "line_number"):
        need(3.0, key, "editor", "dim text on editor")
    # Mode pills are small bold text, so hold them to 4.5:1 as well.
    for mode, (bg_, fg_) in PILLS.items():
        need(4.5, fg_, bg_, f"{mode} pill")
    # NewVim screens.
    for bg in ("ink", "well", "cartridge", "crt"):
        need(4.5, "text", bg, "text on newvim surface")
        need(4.5, "text_muted", bg, "muted text on newvim surface")
    need(4.5, "amber", "ink", "pixel title on desk")
    need(4.5, "amber", "cartridge", "pixel title on cartridge")
    need(4.5, "text_muted", "elevated", "key chip label")
    need(4.5, "bezel_ink", "bezel", "console bezel label")
    # Focus ring: visible (3:1 non-text) and clearly not the amber selection.
    for bg in ("editor", "surface", "ink"):
        need(3.0, blend(T["text"], FOCUS_ALPHA, T[bg]), bg, "focus ring")
    # Luminance cannot tell light grey from amber, so compare colourfulness: the ring is neutral.
    chroma = lambda h: max(int(h[i:i + 2], 16) for i in (1, 3, 5)) - min(int(h[i:i + 2], 16) for i in (1, 3, 5))
    assert chroma(T["text"]) < 24 < 96 < chroma(T["amber_fill"]), (name, "focus ring must be neutral")


themes = []
for name, appearance, T, ansi in (
    ("NewVim Arcade", "dark", DARK, ANSI_DARK),
    ("NewVim Arcade Light", "light", LIGHT, ANSI_LIGHT),
):
    assert set(T) == set(DARK), set(T) ^ set(DARK)
    style = build(T, ansi)
    check(name, T, style)
    themes.append({"name": name, "appearance": appearance, "style": style})

theme = {"name": "NewVim", "author": "NewVim", "themes": themes}
out = ROOT / "assets/themes/newvim/newvim.json"
out.parent.mkdir(parents=True, exist_ok=True)
out.write_text(json.dumps(theme, indent=2) + "\n")
print(f"wrote {out.relative_to(ROOT)}: " + ", ".join(t["name"] for t in themes) + " (contrast checks passed)")
