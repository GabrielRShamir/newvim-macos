//! The terminal engine: WezTerm's `wezterm-term` models the screen, and shells
//! run through `portable-pty` with a reader thread feeding the model.
//!
//! `wezterm-term` has no viewport, selection, vi mode or search, so those live
//! here, on top of its screen. Points use the crate's coordinates: line 0 is the
//! top of the live screen and negative lines reach into scrollback.

use std::{
    borrow::Cow,
    cell::RefCell,
    io::{self, Read as _, Write as _},
    ops::RangeInclusive,
    path::PathBuf,
    process::ExitStatus,
    sync::{Arc, mpsc},
    time::Duration,
};

mod hyperlinks;

use anyhow::{Context as _, Result};
use futures::channel::mpsc::UnboundedSender;
use parking_lot::Mutex;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize};
use regex::{Regex, RegexBuilder};
use termwiz::{
    color::ColorAttribute,
    escape::{
        Action, CSI, Esc, EscCode,
        apc::{KittyImage, KittyImageData, KittyImageVerbosity},
        csi::{
            Cursor as CsiCursor, DecPrivateMode, DecPrivateModeCode, Mode, TerminalMode,
            TerminalModeCode,
        },
        parser::Parser,
    },
    image::{ImageData, ImageDataType},
    surface::{CursorShape as WezCursorShape, CursorVisibility},
};
use util::paths::PathStyle;
use wezterm_term::{
    Alert, AlertHandler, CellAttributes, Clipboard, ClipboardSelection, Hyperlink as WezHyperlink,
    Intensity, Line, MouseEncoding, TerminalConfiguration, TerminalSize, Underline,
    color::ColorPalette,
};

use crate::{
    Cell, Color, Content, Cursor, CursorShape, GridLinesChange, HoveredWord, Hyperlink,
    HyperlinkData, IndexedCell, Modes, NamedColor, Point, PtyEvent, Range, RenderableCells, Rgb,
    Scroll, Search, Selection, SelectionRange, SelectionSide, SelectionType, TerminalBackendEvent,
    TerminalBounds, ViMotion,
    pty_info::ProcessIdGetter,
    terminal_settings::{AlternateScroll, CursorShape as SettingsCursorShape},
};

pub(super) use hyperlinks::{HyperlinkMatch, RegexSearches};

pub(super) type EngineTermLock = Mutex<EngineTerm>;
pub(super) type EngineHyperlink = Arc<WezHyperlink>;
pub(super) type EngineSearch = Regex;

const SEMANTIC_ESCAPE_CHARS: &str = ",│`|:\"' ()[]{}<>\t─";
const BRACKET_PAIRS: [(char, char); 4] = [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>')];

const BOLD: u16 = 1;
const DIM: u16 = 1 << 1;
const ITALIC: u16 = 1 << 2;
const UNDERLINE: u16 = 1 << 3;
const UNDERCURL: u16 = 1 << 4;
const STRIKEOUT: u16 = 1 << 5;
const INVERSE: u16 = 1 << 6;
const WIDE_CHAR: u16 = 1 << 7;
const WIDE_CHAR_SPACER: u16 = 1 << 8;
const WRAPLINE: u16 = 1 << 9;

const ANSI_COLORS: [NamedColor; 16] = [
    NamedColor::Black,
    NamedColor::Red,
    NamedColor::Green,
    NamedColor::Yellow,
    NamedColor::Blue,
    NamedColor::Magenta,
    NamedColor::Cyan,
    NamedColor::White,
    NamedColor::BrightBlack,
    NamedColor::BrightRed,
    NamedColor::BrightGreen,
    NamedColor::BrightYellow,
    NamedColor::BrightBlue,
    NamedColor::BrightMagenta,
    NamedColor::BrightCyan,
    NamedColor::BrightWhite,
];

/// One grid cell, converted from WezTerm's line storage.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(super) struct EngineCell {
    c: char,
    fg: Color,
    bg: Color,
    flags: u16,
    /// Rare data shares one allocation between clones, like Alacritty's cells did.
    pub(super) extra: Option<Arc<CellExtra>>,
}

#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub(super) struct CellExtra {
    zerowidth: Vec<char>,
    hyperlink: Option<Hyperlink>,
}

impl Default for EngineCell {
    fn default() -> Self {
        Self {
            c: ' ',
            fg: Color::Named(NamedColor::Foreground),
            bg: Color::Named(NamedColor::Background),
            flags: 0,
            extra: None,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct EngineTermConfig {
    pub(super) scrolling_history: usize,
    cursor_shape: SettingsCursorShape,
    osc52: bool,
    /// The theme's colours, shared with every emulator built from this config.
    palette: Arc<Mutex<ColorPalette>>,
}

#[derive(Debug)]
struct WezConfig {
    scrollback: usize,
    palette: Arc<Mutex<ColorPalette>>,
}

impl TerminalConfiguration for WezConfig {
    fn scrollback_size(&self) -> usize {
        self.scrollback
    }

    /// Answers OSC 4/10/11/12 colour queries until a program overrides a colour.
    fn color_palette(&self) -> ColorPalette {
        self.palette.lock().clone()
    }

    /// Also makes the engine answer the Kitty graphics capability query.
    fn enable_kitty_graphics(&self) -> bool {
        true
    }
}

/// One rectangle of an inline image as the screen shows it. An image that text
/// has partly overwritten arrives as several of these.
#[derive(Clone, Debug)]
pub struct TerminalImage {
    /// Identifies the pixels, so painters can cache what they build from them.
    pub id: u64,
    /// The top-left cell, in the coordinates of [`IndexedCell::point`].
    pub point: Point,
    /// Extent in cells; fractional when the image ends inside a cell.
    pub columns: f32,
    pub lines: f32,
    /// The part of the image this rectangle shows, as fractions of the image's
    /// size: left, top, right, bottom.
    pub source: [f32; 4],
    /// Negative values draw under the text.
    pub z_index: i32,
    data: Arc<ImageData>,
}

impl TerminalImage {
    /// The image's width, height and RGBA pixels.
    // shortcut: animations show their first frame, and images the engine keeps
    // encoded (iTerm protocol) are skipped; upgrade when those are wanted.
    pub fn rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
        match &*self.data.data() {
            ImageDataType::Rgba8 {
                data,
                width,
                height,
                ..
            } => Some((*width, *height, data.clone())),
            ImageDataType::AnimRgba8 {
                frames,
                width,
                height,
                ..
            } => Some((*width, *height, frames.first()?.clone())),
            _ => None,
        }
    }

    pub fn pixel_size(&self) -> Option<(u32, u32)> {
        self.data.data().dimensions().ok()
    }
}

/// Sets the colours programs get when they query the palette. `color` takes
/// Alacritty's indices: 0..=255, then foreground, background and cursor.
pub(super) fn set_theme_colors(config: &EngineTermConfig, color: impl Fn(usize) -> Rgb) {
    let color = |index| {
        let Rgb { r, g, b } = color(index);
        (r, g, b).into()
    };
    let mut palette = config.palette.lock();
    for (index, entry) in palette.colors.0.iter_mut().enumerate() {
        *entry = color(index);
    }
    palette.foreground = color(256);
    palette.background = color(257);
    palette.cursor_bg = color(258);
    palette.cursor_border = color(258);
}

/// The emulator plus the state `wezterm-term` leaves to the embedder.
pub(super) struct EngineTerm {
    term: wezterm_term::Terminal,
    display_offset: usize,
    /// Lines are stable row indices, so output scrolling the screen does not move it.
    selection: Option<Selection>,
    /// Some while vi mode is on; the line is a stable row index.
    vi_cursor: Option<Point>,
    alternate_scroll: bool,
    /// Mirrors `wezterm-term`'s private LNM flag.
    newline_mode: bool,
    cursor_shape: SettingsCursorShape,
    pty_writer: PtyWriter,
    events: EventSender,
}

impl EngineTerm {
    fn rows(&self) -> usize {
        self.term.screen().physical_rows
    }

    fn columns(&self) -> usize {
        self.term.screen().physical_cols
    }

    fn history(&self) -> usize {
        self.term.screen().scrollback_rows() - self.rows()
    }

    fn topmost_line(&self) -> i32 {
        -(self.history() as i32)
    }

    fn bottommost_line(&self) -> i32 {
        self.rows() as i32 - 1
    }

    /// Stable row index of line 0.
    fn origin(&self) -> i32 {
        self.term.screen().visible_row_to_stable_row(0) as i32
    }

    fn to_stable(&self, point: Point) -> Point {
        Point::new(point.line + self.origin(), point.column)
    }

    fn from_stable(&self, point: Point) -> Point {
        Point::new(point.line - self.origin(), point.column)
    }

    fn clamp(&self, point: Point) -> Point {
        Point::new(
            point
                .line
                .clamp(self.topmost_line(), self.bottommost_line()),
            point.column.min(self.columns() - 1),
        )
    }

    fn with_lines<R>(&self, lines: RangeInclusive<i32>, f: impl FnOnce(&[&Line]) -> R) -> R {
        let history = self.history() as i32;
        let start = (history + lines.start()).max(0) as usize;
        let end = (history + lines.end() + 1).max(0) as usize;
        // Not `Screen::with_phys_lines`: at the pinned rev it indexes the second half of the
        // line ring without subtracting the first half's length, and panics once the ring wraps.
        let rows = self.term.screen().lines_in_phys_range(start..end);
        f(&rows.iter().collect::<Vec<_>>())
    }

    fn row_cells(&self, line: i32) -> Vec<EngineCell> {
        let columns = self.columns();
        self.with_lines(line..=line, |rows| match rows.first() {
            Some(row) => row_cells(row, columns),
            None => vec![EngineCell::default(); columns],
        })
    }

    fn is_wrapped(&self, line: i32) -> bool {
        self.with_lines(line..=line, |rows| {
            rows.first().is_some_and(|row| row.last_cell_was_wrapped())
        })
    }

    fn line_search_left(&self, mut line: i32) -> i32 {
        while line > self.topmost_line() && self.is_wrapped(line - 1) {
            line -= 1;
        }
        line
    }

    fn line_search_right(&self, mut line: i32) -> i32 {
        while line < self.bottommost_line() && self.is_wrapped(line) {
            line += 1;
        }
        line
    }

    /// Runs output through the emulator, keeping a scrolled viewport on the same
    /// text.
    fn perform(&mut self, mut actions: Vec<Action>) {
        const LEAVE_ALT_SCREEN: Mode = Mode::ResetDecPrivateMode(DecPrivateMode::Code(
            DecPrivateModeCode::ClearAndEnableAlternateScreen,
        ));
        actions.retain(|action| self.allow_image_source(action));
        let alt_screen = self.term.is_alt_screen_active();
        let origin = self.origin();
        let blinking = cursor_blinking(self);
        let mut pending = Vec::with_capacity(actions.len());
        for action in actions {
            if matches!(&action, Action::CSI(CSI::Mode(mode)) if *mode == LEAVE_ALT_SCREEN) {
                // `wezterm-term` restores the cursor, clearing LNM, only when the
                // alternate screen is active, so run what comes before it first.
                self.term.perform_actions(std::mem::take(&mut pending));
                if self.term.is_alt_screen_active() {
                    self.newline_mode = false;
                }
            } else {
                self.track_modes(&action);
            }
            pending.push(action);
        }
        self.term.perform_actions(pending);
        if self.display_offset > 0 && alt_screen == self.term.is_alt_screen_active() {
            let scrolled = (self.origin() - origin).max(0) as usize;
            self.display_offset = (self.display_offset + scrolled).min(self.history());
        }
        if blinking != cursor_blinking(self) {
            self.events.send(TerminalBackendEvent::CursorBlinkingChange);
        }
    }

    /// Kitty graphics can name a file or shared memory object for the terminal
    /// to read and then delete. Terminal output is untrusted (`cat`, remote
    /// hosts), so only pixels sent in the escape itself are accepted; tools such
    /// as `kitten icat` fall back to that when the other modes are refused.
    fn allow_image_source(&self, action: &Action) -> bool {
        let Action::KittyImage(image) = action else {
            return true;
        };
        let (KittyImage::TransmitData { transmit, .. }
        | KittyImage::TransmitDataAndDisplay { transmit, .. }
        | KittyImage::TransmitFrame { transmit, .. }
        | KittyImage::Query { transmit }) = &**image
        else {
            return true;
        };
        if matches!(
            transmit.data,
            KittyImageData::Direct(_) | KittyImageData::DirectBin(_)
        ) {
            return true;
        }
        if image.verbosity() != KittyImageVerbosity::Quiet
            && let Some(id) = transmit.image_id
            && let Some(writer) = self.pty_writer.lock().as_mut()
        {
            write!(
                writer,
                "\x1b_Gi={id};EPERM:only direct transmission is supported\x1b\\"
            )
            .and_then(|()| writer.flush())
            .ok();
        }
        false
    }

    /// Tracks the modes `wezterm-term` keeps private (LNM) or ignores (`?1007`).
    /// `perform` handles leaving the alternate screen.
    fn track_modes(&mut self, action: &Action) {
        const ALTERNATE_SCROLL: DecPrivateMode = DecPrivateMode::Unspecified(1007);
        const NEWLINE: TerminalMode = TerminalMode::Code(TerminalModeCode::AutomaticNewline);
        match action {
            Action::CSI(CSI::Mode(Mode::SetDecPrivateMode(ALTERNATE_SCROLL))) => {
                self.alternate_scroll = true;
            }
            Action::CSI(CSI::Mode(Mode::ResetDecPrivateMode(ALTERNATE_SCROLL))) => {
                self.alternate_scroll = false;
            }
            Action::CSI(CSI::Mode(Mode::SetMode(NEWLINE))) => self.newline_mode = true,
            // `wezterm-term` also leaves LNM on a full reset and whenever it
            // restores the cursor.
            Action::CSI(
                CSI::Mode(
                    Mode::ResetMode(NEWLINE)
                    | Mode::ResetDecPrivateMode(DecPrivateMode::Code(DecPrivateModeCode::SaveCursor)),
                )
                | CSI::Cursor(CsiCursor::RestoreCursor),
            )
            | Action::Esc(Esc::Code(EscCode::DecRestoreCursorPosition)) => {
                self.newline_mode = false;
            }
            // Like Alacritty, whose default modes include alternate scroll.
            Action::Esc(Esc::Code(EscCode::FullReset)) => {
                self.newline_mode = false;
                self.alternate_scroll = true;
            }
            _ => {}
        }
    }

    fn modes(&self) -> Modes {
        let term = &self.term;
        let mut modes = Modes::empty();
        for (enabled, mode) in [
            (term.application_cursor_keys_enabled(), Modes::APP_CURSOR),
            (term.application_keypad_enabled(), Modes::APP_KEYPAD),
            (
                term.cursor_pos().visibility == CursorVisibility::Visible,
                Modes::SHOW_CURSOR,
            ),
            (term.dec_auto_wrap_enabled(), Modes::LINE_WRAP),
            (term.dec_origin_mode_enabled(), Modes::ORIGIN),
            (term.insert_mode_enabled(), Modes::INSERT),
            (self.newline_mode, Modes::LINE_FEED_NEW_LINE),
            (term.focus_tracking_enabled(), Modes::FOCUS_IN_OUT),
            (self.alternate_scroll, Modes::ALTERNATE_SCROLL),
            (term.bracketed_paste_enabled(), Modes::BRACKETED_PASTE),
            (
                term.get_mouse_encoding() == MouseEncoding::SGR,
                Modes::SGR_MOUSE,
            ),
            (
                term.get_mouse_encoding() == MouseEncoding::Utf8,
                Modes::UTF8_MOUSE,
            ),
            (term.is_alt_screen_active(), Modes::ALT_SCREEN),
            (term.mouse_tracking_enabled(), Modes::MOUSE_REPORT_CLICK),
            (term.button_event_mouse_enabled(), Modes::MOUSE_DRAG),
            (term.any_event_mouse_enabled(), Modes::MOUSE_MOTION),
            (self.vi_cursor.is_some(), Modes::VI),
        ] {
            if enabled {
                modes.insert(mode);
            }
        }
        modes
    }
}

fn row_cells(row: &Line, columns: usize) -> Vec<EngineCell> {
    let mut cells = vec![EngineCell::default(); columns];
    for cell in row.visible_cells() {
        let column = cell.cell_index();
        if column >= columns {
            break;
        }
        let mut engine_cell = engine_cell(cell.str(), cell.attrs());
        if cell.width() > 1 && column + 1 < columns {
            engine_cell.flags |= WIDE_CHAR;
            cells[column + 1] = EngineCell {
                c: ' ',
                flags: WIDE_CHAR_SPACER,
                fg: engine_cell.fg,
                bg: engine_cell.bg,
                extra: None,
            };
        }
        cells[column] = engine_cell;
    }
    if row.last_cell_was_wrapped()
        && let Some(last) = cells.last_mut()
    {
        last.flags |= WRAPLINE;
    }
    cells
}

fn engine_cell(text: &str, attrs: &CellAttributes) -> EngineCell {
    let mut chars = text.chars();
    let c = chars.next().unwrap_or(' ');
    let zerowidth = chars.collect::<Vec<_>>();
    let hyperlink = attrs
        .hyperlink()
        .map(|link| Hyperlink::from_engine(link.clone()));

    let mut flags = 0;
    match attrs.intensity() {
        Intensity::Bold => flags |= BOLD,
        Intensity::Half => flags |= DIM,
        Intensity::Normal => {}
    }
    match attrs.underline() {
        Underline::None => {}
        Underline::Curly => flags |= UNDERCURL,
        _ => flags |= UNDERLINE,
    }
    if attrs.italic() {
        flags |= ITALIC;
    }
    if attrs.strikethrough() {
        flags |= STRIKEOUT;
    }
    if attrs.reverse() {
        flags |= INVERSE;
    }

    EngineCell {
        c,
        fg: engine_color(attrs.foreground(), NamedColor::Foreground),
        bg: engine_color(attrs.background(), NamedColor::Background),
        flags,
        extra: (!zerowidth.is_empty() || hyperlink.is_some()).then(|| {
            Arc::new(CellExtra {
                zerowidth,
                hyperlink,
            })
        }),
    }
}

pub(super) fn engine_color(color: ColorAttribute, default: NamedColor) -> Color {
    match color {
        ColorAttribute::Default => Color::Named(default),
        ColorAttribute::PaletteIndex(index) => match ANSI_COLORS.get(index as usize) {
            Some(named) => Color::Named(*named),
            None => Color::Indexed(index),
        },
        ColorAttribute::TrueColorWithPaletteFallback(color, _)
        | ColorAttribute::TrueColorWithDefaultFallback(color) => {
            let (r, g, b, _) = color.to_srgb_u8();
            Color::Spec(Rgb { r, g, b })
        }
    }
}

/// Sends engine events to the [`crate::Terminal`].
#[derive(Clone)]
struct EventSender {
    sender: UnboundedSender<PtyEvent>,
    generation: u64,
}

impl EventSender {
    fn send(&self, event: TerminalBackendEvent) {
        self.sender
            .unbounded_send(PtyEvent::Event(event, self.generation))
            .ok();
    }
}

/// The PTY writer, shared by keyboard input and the emulator's answerbacks.
/// Empty until a PTY is attached; display-only terminals drop answerbacks.
type PtyWriter = Arc<Mutex<Option<Box<dyn io::Write + Send>>>>;

/// The emulator's writer. `wezterm-term` calls it from its own writer thread.
struct AnswerbackWriter(PtyWriter);

impl io::Write for AnswerbackWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(writer) = self.0.lock().as_mut()
            && let Err(error) = writer.write_all(buf).and_then(|()| writer.flush())
        {
            log::error!("failed to write terminal answerback to pty: {error}");
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl AlertHandler for EventSender {
    fn alert(&mut self, alert: Alert) {
        match alert {
            Alert::Bell => self.send(TerminalBackendEvent::Bell),
            Alert::WindowTitleChanged(title) if title.is_empty() => {
                self.send(TerminalBackendEvent::ResetTitle)
            }
            Alert::WindowTitleChanged(title) => self.send(TerminalBackendEvent::Title(title)),
            _ => {}
        }
    }
}

impl Clipboard for EventSender {
    fn set_contents(&self, _: ClipboardSelection, data: Option<String>) -> anyhow::Result<()> {
        if let Some(data) = data {
            self.send(TerminalBackendEvent::ClipboardStore(data));
        }
        Ok(())
    }
}

/// A spawned shell: the PTY master and its child process.
pub(super) struct EnginePty {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
}

#[cfg(unix)]
impl From<&EnginePty> for ProcessIdGetter {
    fn from(pty: &EnginePty) -> Self {
        Self::new(
            pty.master.as_raw_fd().unwrap_or(-1),
            pty.child.process_id().unwrap_or(0),
        )
    }
}

#[cfg(windows)]
impl From<&EnginePty> for ProcessIdGetter {
    fn from(pty: &EnginePty) -> Self {
        let handle = pty
            .child
            .as_raw_handle()
            .map_or(0, |handle| handle as isize as i32);
        Self::new(handle, pty.child.process_id().unwrap_or(0))
    }
}

enum PtyMessage {
    Input(Cow<'static, [u8]>),
    Resize(PtySize),
    Shutdown,
}

/// Feeds the writer thread, which owns the PTY master and its writer.
pub(super) struct PtySender {
    sender: mpsc::Sender<PtyMessage>,
}

impl PtySender {
    pub(super) fn notify(&self, input: impl Into<Cow<'static, [u8]>>) {
        self.sender.send(PtyMessage::Input(input.into())).ok();
    }

    pub(super) fn resize(&self, bounds: TerminalBounds) {
        if self
            .sender
            .send(PtyMessage::Resize(pty_size(bounds)))
            .is_err()
        {
            log::error!("failed to resize pty: writer thread is gone");
        }
    }

    pub(super) fn shutdown(&self) {
        if self.sender.send(PtyMessage::Shutdown).is_err() {
            log::debug!("pty writer thread already stopped");
        }
    }
}

fn terminal_size(bounds: TerminalBounds) -> TerminalSize {
    let (rows, cols) = (bounds.num_lines(), bounds.num_columns());
    TerminalSize {
        rows,
        cols,
        pixel_width: (cols as f32 * f32::from(bounds.cell_width())) as usize,
        pixel_height: (rows as f32 * f32::from(bounds.line_height())) as usize,
        dpi: 0,
    }
}

fn pty_size(bounds: TerminalBounds) -> PtySize {
    let size = terminal_size(bounds);
    PtySize {
        rows: size.rows as u16,
        cols: size.cols as u16,
        pixel_width: size.pixel_width as u16,
        pixel_height: size.pixel_height as u16,
    }
}

pub(super) fn display_only_term_config(
    scrolling_history: usize,
    cursor_shape: SettingsCursorShape,
) -> EngineTermConfig {
    EngineTermConfig {
        scrolling_history,
        cursor_shape,
        osc52: false,
        palette: Default::default(),
    }
}

pub(super) fn pty_term_config(
    scrolling_history: usize,
    cursor_shape: SettingsCursorShape,
) -> EngineTermConfig {
    EngineTermConfig {
        scrolling_history,
        cursor_shape,
        osc52: true,
        palette: Default::default(),
    }
}

pub(super) fn set_default_cursor_style(
    config: &mut EngineTermConfig,
    cursor_shape: SettingsCursorShape,
) {
    config.cursor_shape = cursor_shape;
}

pub(super) fn apply_config(term: &EngineTermLock, config: &EngineTermConfig) {
    term.lock().cursor_shape = config.cursor_shape;
}

pub(super) fn pty_options(
    shell: Option<(String, Vec<String>)>,
    working_directory: Option<PathBuf>,
    env: impl IntoIterator<Item = (String, String)>,
    #[cfg(windows)] escape_args: bool,
) -> CommandBuilder {
    let mut command = match shell {
        Some((program, args)) => {
            // cmd.exe wants its arguments unquoted, and portable-pty quotes any
            // argument with a space in it, so pass the words one by one.
            // shortcut: an argument containing `"` is still backslash-escaped,
            // portable-pty has no raw command line; upgrade when it gains one.
            #[cfg(windows)]
            let args = if escape_args {
                args
            } else {
                args.iter()
                    .flat_map(|arg| arg.split(' '))
                    .filter(|word| !word.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            let mut command = CommandBuilder::new(program);
            command.args(args);
            command
        }
        None => CommandBuilder::new_default_prog(),
    };
    // portable-pty falls back to $HOME; Alacritty used the editor's own directory.
    if let Some(directory) = working_directory.or_else(|| std::env::current_dir().ok()) {
        command.cwd(directory);
    }
    for (key, value) in env {
        command.env(key, value);
    }
    command
}

pub(super) fn open_pty(
    mut command: CommandBuilder,
    bounds: TerminalBounds,
    window_id: u64,
) -> io::Result<EnginePty> {
    let pair = portable_pty::native_pty_system()
        .openpty(pty_size(bounds))
        .map_err(io::Error::other)?;
    command.env("WINDOWID", window_id.to_string());
    let child = pair
        .slave
        .spawn_command(command)
        .map_err(io::Error::other)?;
    // The reader only sees EOF once every slave handle is closed.
    drop(pair.slave);
    Ok(EnginePty {
        master: pair.master,
        child,
    })
}

pub(super) fn new_term(
    config: &EngineTermConfig,
    bounds: TerminalBounds,
    events_tx: UnboundedSender<PtyEvent>,
    alternate_scroll: AlternateScroll,
    generation: u64,
) -> Arc<EngineTermLock> {
    let events = EventSender {
        sender: events_tx,
        generation,
    };
    let pty_writer = PtyWriter::default();
    let mut term = wezterm_term::Terminal::new(
        terminal_size(bounds),
        Arc::new(WezConfig {
            scrollback: config.scrolling_history,
            palette: config.palette.clone(),
        }),
        "NewVim",
        env!("CARGO_PKG_VERSION"),
        Box::new(AnswerbackWriter(pty_writer.clone())),
    );
    term.set_notification_handler(Box::new(events.clone()));
    if config.osc52 {
        let clipboard: Arc<dyn Clipboard> = Arc::new(events.clone());
        term.set_clipboard(&clipboard);
    }

    Arc::new(Mutex::new(EngineTerm {
        term,
        display_offset: 0,
        selection: None,
        vi_cursor: None,
        alternate_scroll: matches!(alternate_scroll, AlternateScroll::On),
        newline_mode: false,
        cursor_shape: config.cursor_shape,
        pty_writer,
        events,
    }))
}

/// Starts the PTY reader, child waiter and writer threads.
pub(super) fn spawn_event_loop(
    term: Arc<EngineTermLock>,
    events_tx: UnboundedSender<PtyEvent>,
    pty: EnginePty,
) -> Result<PtySender> {
    let events = EventSender {
        sender: events_tx,
        generation: 0,
    };
    let EnginePty { master, mut child } = pty;
    let mut reader = master
        .try_clone_reader()
        .context("failed to clone pty reader")?;
    let pty_writer = term.lock().pty_writer.clone();
    *pty_writer.lock() = Some(master.take_writer().context("failed to take pty writer")?);

    let (reader_done_tx, reader_done_rx) = mpsc::channel::<()>();
    let reader_events = events.clone();
    std::thread::Builder::new()
        .name("terminal pty reader".into())
        .spawn(move || {
            // Dropped, and so seen by the child waiter, when this thread ends.
            let _reader_done_tx = reader_done_tx;
            let mut parser = OutputParser::new();
            let mut buffer = vec![0u8; 64 * 1024];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        parser.advance(&mut term.lock(), &buffer[..count]);
                        reader_events.send(TerminalBackendEvent::Wakeup);
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    // EIO is how a PTY reports that the child side closed.
                    Err(_) => break,
                }
            }
        })
        .context("failed to spawn pty reader thread")?;

    std::thread::Builder::new()
        .name("terminal child waiter".into())
        .spawn(move || {
            let status = wait_for_child(&mut child);
            // Let the reader show the child's last output first, but don't wait
            // on a background job that keeps the PTY open.
            reader_done_rx.recv_timeout(Duration::from_millis(100)).ok();
            let event = match status {
                Ok(status) => TerminalBackendEvent::ChildExit(status),
                Err(error) => {
                    log::error!("failed to wait for terminal child: {error}");
                    TerminalBackendEvent::Exit
                }
            };
            events.send(event);
        })
        .context("failed to spawn child waiter thread")?;

    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("terminal pty writer".into())
        .spawn(move || {
            for message in receiver {
                match message {
                    PtyMessage::Input(input) => {
                        if let Some(writer) = pty_writer.lock().as_mut()
                            && let Err(error) =
                                writer.write_all(&input).and_then(|()| writer.flush())
                        {
                            log::error!("failed to write to pty: {error}");
                        }
                    }
                    PtyMessage::Resize(size) => {
                        if let Err(error) = master.resize(size) {
                            log::error!("failed to resize pty: {error}");
                        }
                    }
                    PtyMessage::Shutdown => break,
                }
            }
            // Dropping the writer and master hangs up the child's terminal.
            pty_writer.lock().take();
        })
        .context("failed to spawn pty writer thread")?;

    Ok(PtySender { sender })
}

#[cfg(unix)]
fn wait_for_child(child: &mut Box<dyn Child + Send + Sync>) -> io::Result<ExitStatus> {
    use std::os::unix::process::ExitStatusExt as _;
    // waitpid keeps the signal number, which portable-pty's ExitStatus drops.
    let pid = child
        .process_id()
        .ok_or_else(|| io::Error::other("child has no pid"))? as libc::pid_t;
    let mut status = 0;
    loop {
        if unsafe { libc::waitpid(pid, &mut status, 0) } != -1 {
            return Ok(ExitStatus::from_raw(status));
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(windows)]
fn wait_for_child(child: &mut Box<dyn Child + Send + Sync>) -> io::Result<ExitStatus> {
    use std::os::windows::process::ExitStatusExt as _;
    Ok(ExitStatus::from_raw(child.wait()?.exit_code()))
}

pub(super) fn resize(term: &mut EngineTerm, bounds: TerminalBounds) {
    term.term.resize(terminal_size(bounds));
    term.display_offset = term.display_offset.min(term.history());
}

pub(super) fn display_offset(term: &EngineTerm) -> usize {
    term.display_offset.min(term.history())
}

pub(super) fn history_size(term: &EngineTerm) -> usize {
    term.history()
}

pub(super) fn cursor_line(term: &EngineTerm) -> i32 {
    term.term.cursor_pos().y as i32
}

pub(super) fn cursor_blinking(term: &EngineTerm) -> bool {
    matches!(
        term.term.cursor_pos().shape,
        WezCursorShape::BlinkingBlock
            | WezCursorShape::BlinkingUnderline
            | WezCursorShape::BlinkingBar
    )
}

pub(super) fn renderable_cells(term: &EngineTerm) -> RenderableCells {
    RenderableCells {
        cells: visible_cells(term).into_iter(),
    }
}

fn visible_cells(term: &EngineTerm) -> Vec<IndexedCell> {
    let columns = term.columns();
    let top = -(display_offset(term) as i32);
    let mut cells = Vec::with_capacity(term.rows() * columns);
    term.with_lines(top..=top + term.bottommost_line(), |rows| {
        for (line, row) in (top..).zip(rows) {
            cells.extend(
                row_cells(row, columns)
                    .into_iter()
                    .enumerate()
                    .map(|(column, cell)| IndexedCell {
                        point: Point::new(line, column),
                        cell: Cell { cell },
                    }),
            );
        }
    });
    cells
}

/// The images on the visible lines, merged from the engine's per-cell slices
/// into rectangles and ordered for painting.
fn visible_images(term: &EngineTerm) -> Vec<TerminalImage> {
    let size = term.term.get_size();
    let cell_width = (size.pixel_width / size.cols.max(1)).max(1) as f32;
    let cell_height = (size.pixel_height / size.rows.max(1)).max(1) as f32;
    let top = -(display_offset(term) as i32);

    // One run per image per row first, since the engine clears single cells.
    let mut runs: Vec<TerminalImage> = Vec::new();
    term.with_lines(top..=top + term.bottommost_line(), |rows| {
        for (line, row) in (top..).zip(rows) {
            let row_start = runs.len();
            for cell in row.visible_cells() {
                let column = cell.cell_index();
                for image in cell.attrs().images().into_iter().flatten() {
                    let (left, top) = (*image.top_left().x, *image.top_left().y);
                    let (right, bottom) = (*image.bottom_right().x, *image.bottom_right().y);
                    let (_, _, padding_right, padding_bottom) = image.padding();
                    let columns = (1. - padding_right as f32 / cell_width).max(0.);
                    let lines = (1. - padding_bottom as f32 / cell_height).max(0.);
                    let data = image.image_data();
                    let run = runs[row_start..].iter_mut().find(|run| {
                        Arc::ptr_eq(&run.data, data)
                            && run.z_index == image.z_index()
                            && run.point.column as f32 + run.columns == column as f32
                            && run.source[2] == left
                            && run.source[1] == top
                            && run.source[3] == bottom
                    });
                    match run {
                        Some(run) => {
                            run.columns += columns;
                            run.source[2] = right;
                        }
                        None => runs.push(TerminalImage {
                            id: image_id(data),
                            point: Point::new(line, column),
                            columns,
                            lines,
                            source: [left, top, right, bottom],
                            z_index: image.z_index(),
                            data: data.clone(),
                        }),
                    }
                }
            }
        }
    });

    let mut images: Vec<TerminalImage> = Vec::new();
    for run in runs {
        let above = images.iter_mut().find(|above| {
            Arc::ptr_eq(&above.data, &run.data)
                && above.z_index == run.z_index
                && above.point.column == run.point.column
                && above.columns == run.columns
                && above.point.line as f32 + above.lines == run.point.line as f32
                && above.source[0] == run.source[0]
                && above.source[2] == run.source[2]
                && above.source[3] == run.source[1]
        });
        match above {
            Some(above) => {
                above.lines += run.lines;
                above.source[3] = run.source[3];
            }
            None => images.push(run),
        }
    }
    images.sort_by_key(|image| image.z_index);
    images
}

fn image_id(data: &ImageData) -> u64 {
    // Programs can edit decoded pixels in place, which only this hash follows.
    let hash = match &*data.data() {
        ImageDataType::Rgba8 { hash, .. } => *hash,
        _ => data.hash(),
    };
    let mut id = [0; 8];
    id.copy_from_slice(&hash[..8]);
    u64::from_ne_bytes(id)
}

/// Feeds output that doesn't come through the PTY reader into a terminal,
/// with its own parser so it can't split another stream's escape sequences.
pub(super) struct OutputParser(Parser);

impl OutputParser {
    pub(super) fn new() -> Self {
        Self(Parser::new())
    }

    pub(super) fn advance(&mut self, term: &mut EngineTerm, bytes: &[u8]) {
        term.perform(self.0.parse_as_vec(bytes));
    }
}

pub(super) fn scroll_display(term: &mut EngineTerm, scroll: Scroll) {
    let offset = display_offset(term) as i64;
    let new_offset = match scroll {
        Scroll::Delta(delta) => offset + delta as i64,
        Scroll::PageUp => offset + term.rows() as i64,
        Scroll::PageDown => offset - term.rows() as i64,
        Scroll::Top => term.history() as i64,
        Scroll::Bottom => 0,
    };
    term.display_offset = new_offset.clamp(0, term.history() as i64) as usize;

    // Clamp the vi cursor to the viewport, like Alacritty.
    if let Some(vi_cursor) = term.vi_cursor {
        let top = -(term.display_offset as i32);
        let mut point = term.from_stable(vi_cursor);
        point.line = point.line.clamp(top, top + term.bottommost_line());
        term.vi_cursor = Some(term.to_stable(point));
        update_selection_to_vi_cursor(term);
    }
}

pub(super) fn set_selection(term: &mut EngineTerm, selection: Option<&Selection>) {
    term.selection = selection.map(|selection| Selection {
        ty: selection.ty,
        start: crate::SelectionAnchor {
            point: term.to_stable(selection.start.point),
            side: selection.start.side,
        },
        end: crate::SelectionAnchor {
            point: term.to_stable(selection.end.point),
            side: selection.end.side,
        },
        head: term.to_stable(selection.head),
    });
}

pub(super) fn update_selection(term: &mut EngineTerm, point: Point, side: SelectionSide) -> bool {
    let point = term.to_stable(point);
    match term.selection.as_mut() {
        Some(selection) => {
            selection.update(point, side);
            true
        }
        None => false,
    }
}

fn selection_range(term: &EngineTerm) -> Option<(SelectionType, SelectionRange)> {
    let selection = term.selection.as_ref()?;
    let mut start = selection.start;
    let mut end = selection.end;
    start.point = term.from_stable(start.point);
    end.point = term.from_stable(end.point);
    if start.point > end.point {
        std::mem::swap(&mut start, &mut end);
    }
    if end.point.line < term.topmost_line() {
        return None;
    }
    start.point = term.clamp(start.point);
    end.point = term.clamp(end.point);
    let columns = term.columns();

    let (start, end) = match selection.ty {
        SelectionType::Simple => {
            let empty = (start.point == end.point && start.side == end.side)
                || (start.side == SelectionSide::Right
                    && end.side == SelectionSide::Left
                    && start.point.line == end.point.line
                    && start.point.column + 1 == end.point.column);
            if empty {
                return None;
            }
            let start_side = start.side;
            let (mut start, end_side, mut end) = (start.point, end.side, end.point);
            if end_side == SelectionSide::Left && start != end {
                if end.column == 0 {
                    end = Point::new(end.line - 1, columns - 1);
                } else {
                    end.column -= 1;
                }
            }
            if start_side == SelectionSide::Right && start != end {
                start.column += 1;
                if start.column == columns {
                    start = Point::new(start.line + 1, 0);
                }
            }
            (start, end)
        }
        SelectionType::Semantic => semantic_range(term, start.point, end.point),
        SelectionType::Lines => (
            Point::new(term.line_search_left(start.point.line), 0),
            Point::new(term.line_search_right(end.point.line), columns - 1),
        ),
    };
    Some((
        selection.ty,
        SelectionRange {
            start,
            end,
            is_block: false,
        },
    ))
}

fn is_semantic_escape(c: char) -> bool {
    SEMANTIC_ESCAPE_CHARS.contains(c)
}

fn semantic_range(term: &EngineTerm, start: Point, end: Point) -> (Point, Point) {
    let start_line = hyperlinks::LogicalLine::at(term, start.line);
    let end_line = hyperlinks::LogicalLine::at(term, end.line);
    let start_index = start_line.cell_index_at(start);
    let end_index = end_line.cell_index_at(end);

    // A lone escape character selects just itself.
    if start == end && is_semantic_escape(start_line.cell_char(start_index)) {
        return (
            start_line.cells[start_index].point,
            end_line.cells[end_index].point,
        );
    }

    let mut left = start_index;
    while left > 0 && !is_semantic_escape(start_line.cell_char(left - 1)) {
        left -= 1;
    }
    let mut right = end_index;
    while right + 1 < end_line.cells.len() && !is_semantic_escape(end_line.cell_char(right + 1)) {
        right += 1;
    }
    (start_line.cells[left].point, end_line.cell_end(right))
}

pub(super) fn selection_text(term: &EngineTerm) -> Option<String> {
    let (ty, range) = selection_range(term)?;
    let text = bounds_to_string(term, range.start, range.end);
    Some(match ty {
        SelectionType::Lines => text + "\n",
        _ => text,
    })
}

/// Text between two points, joining wrapped rows and trimming trailing blanks,
/// like Alacritty's `bounds_to_string`.
fn bounds_to_string(term: &EngineTerm, start: Point, end: Point) -> String {
    let columns = term.columns();
    let mut text = String::new();
    term.with_lines(start.line..=end.line, |rows| {
        for (line, row) in (start.line..).zip(rows) {
            let cells = row_cells(row, columns);
            let mut first = if line == start.line { start.column } else { 0 };
            let last = if line == end.line {
                end.column
            } else {
                columns - 1
            };
            if cells
                .get(first)
                .is_some_and(|cell| cell.flags & WIDE_CHAR_SPACER != 0)
            {
                first -= 1;
            }
            // Blanks before a soft wrap are text; only a row's real end is trimmed.
            let line_length = if row.last_cell_was_wrapped() {
                columns
            } else {
                cells
                    .iter()
                    .rposition(|cell| cell.c != ' ' || cell.extra.is_some())
                    .map_or(0, |index| index + 1)
            }
            .min(last + 1);
            for cell in cells.get(first..line_length).into_iter().flatten() {
                if cell.flags & WIDE_CHAR_SPACER == 0 {
                    text.push(cell.c);
                    if let Some(extra) = &cell.extra {
                        text.extend(&extra.zerowidth);
                    }
                }
            }
            if last >= columns - 1 && !row.last_cell_was_wrapped() {
                text.push('\n');
            }
        }
    });
    text.strip_suffix('\n').map(str::to_owned).unwrap_or(text)
}

pub(super) fn scroll_to_point(term: &mut EngineTerm, point: Point) {
    let offset = display_offset(term) as i32;
    let rows = term.rows() as i32;
    if point.line < -offset {
        scroll_display(term, Scroll::Delta(-offset - point.line));
    } else if point.line >= rows - offset {
        scroll_display(term, Scroll::Delta(rows - offset - point.line - 1));
    }
}

pub(super) fn vi_goto_point(term: &mut EngineTerm, point: Point) {
    scroll_to_point(term, point);
    if term.vi_cursor.is_some() {
        term.vi_cursor = Some(term.to_stable(point));
        update_selection_to_vi_cursor(term);
    }
}

pub(super) fn toggle_vi_mode(term: &mut EngineTerm) {
    if term.vi_cursor.take().is_some() {
        return;
    }
    let offset = display_offset(term) as i32;
    let cursor = term.term.cursor_pos();
    let point = if cursor.y as i32 > term.bottommost_line() - offset {
        // The terminal cursor is scrolled out of view: start at the top-left.
        Point::new(-offset, 0)
    } else {
        Point::new(cursor.y as i32, cursor.x.min(term.columns() - 1))
    };
    term.vi_cursor = Some(term.to_stable(point));
}

pub(super) fn vi_motion(term: &mut EngineTerm, motion: ViMotion) {
    let Some(vi_cursor) = term.vi_cursor else {
        return;
    };
    let point = term.clamp(term.from_stable(vi_cursor));
    let new_point = term.clamp(vi_motion_target(term, point, motion));
    term.vi_cursor = Some(term.to_stable(new_point));
    scroll_to_point(term, new_point);
    update_selection_to_vi_cursor(term);
}

/// Where `motion` takes a vi cursor at `point`; a port of Alacritty's `ViModeCursor::motion`.
fn vi_motion_target(term: &EngineTerm, point: Point, motion: ViMotion) -> Point {
    let last_column = term.columns() - 1;
    let (top, bottom) = (term.topmost_line(), term.bottommost_line());
    let display_top = -(display_offset(term) as i32);

    // Motions walk cell by cell, so keep the last converted row.
    let row = RefCell::new((i32::MIN, Vec::new()));
    let cell = |point: Point| {
        let mut row = row.borrow_mut();
        if row.0 != point.line {
            *row = (point.line, term.row_cells(point.line));
        }
        row.1[point.column].clone()
    };
    let is_space = |point: Point| {
        let cell = cell(point);
        cell.flags & WIDE_CHAR_SPACER == 0 && (cell.c == ' ' || cell.c == '\t')
    };
    // Whether the row soft-wraps right after `point`.
    let is_wrap = |point: Point| point.column == last_column && term.is_wrapped(point.line);
    let expand_wide = |point: Point, right: bool| {
        let flags = cell(point).flags;
        if right && flags & WIDE_CHAR != 0 {
            Point::new(point.line, (point.column + 1).min(last_column))
        } else if !right && flags & WIDE_CHAR_SPACER != 0 {
            Point::new(point.line, point.column - 1)
        } else {
            point
        }
    };
    // One cell over, crossing rows, stopping at the ends of the grid.
    let advance = |point: Point, right: bool| match (right, point.column) {
        (true, column) if column < last_column => Point::new(point.line, column + 1),
        (true, _) if point.line < bottom => Point::new(point.line + 1, 0),
        (false, 0) if point.line > top => Point::new(point.line - 1, last_column),
        (false, column) => Point::new(point.line, column.saturating_sub(1)),
        _ => point,
    };
    let is_boundary = |point: Point, right: bool| {
        if right {
            point.line == bottom && point.column == last_column
        } else {
            point.line <= top && point.column == 0
        }
    };
    let first_occupied_in_line = |line: i32| {
        (0..=last_column)
            .map(|column| Point::new(line, column))
            .find(|&point| !is_space(point))
    };
    let last_occupied_in_line = |line: i32| {
        (0..=last_column)
            .map(|column| Point::new(line, column))
            .rfind(|&point| !is_space(point))
    };
    let first_occupied_column =
        |line: i32| first_occupied_in_line(line).map_or(0, |point| point.column);
    let is_clear = |line: i32| {
        term.row_cells(line).iter().all(|cell| {
            (cell.c == ' ' || cell.c == '\t')
                && cell.fg == Color::Named(NamedColor::Foreground)
                && cell.bg == Color::Named(NamedColor::Background)
                && cell.flags & (INVERSE | UNDERLINE | UNDERCURL | STRIKEOUT | WRAPLINE) == 0
                && cell.flags & WIDE_CHAR_SPACER == 0
                && cell
                    .extra
                    .as_ref()
                    .is_none_or(|extra| extra.zerowidth.is_empty())
        })
    };

    match motion {
        ViMotion::Up => Point::new((point.line - 1).max(top), point.column),
        ViMotion::Down => Point::new((point.line + 1).min(bottom), point.column),
        ViMotion::Left => {
            let point = expand_wide(point, false);
            let wrap_point = Point::new(point.line - 1, last_column);
            if point.column == 0 && point.line > top && is_wrap(wrap_point) {
                wrap_point
            } else {
                Point::new(point.line, point.column.saturating_sub(1))
            }
        }
        ViMotion::Right => {
            let point = expand_wide(point, true);
            if is_wrap(point) {
                Point::new(point.line + 1, 0)
            } else {
                Point::new(point.line, (point.column + 1).min(last_column))
            }
        }
        ViMotion::First => {
            let mut point = expand_wide(point, false);
            while point.column == 0
                && point.line > top
                && is_wrap(Point::new(point.line - 1, last_column))
            {
                point.line -= 1;
            }
            Point::new(point.line, 0)
        }
        ViMotion::Last => {
            let mut point = expand_wide(point, true);
            let occupied = last_occupied_in_line(point.line).unwrap_or(Point::new(point.line, 0));
            if point.column < occupied.column {
                occupied
            } else if is_wrap(point) {
                // Jump to the last occupied cell across soft wraps.
                while is_wrap(point) {
                    point.line += 1;
                }
                last_occupied_in_line(point.line).unwrap_or(point)
            } else {
                Point::new(point.line, last_column)
            }
        }
        ViMotion::FirstOccupied => {
            let point = expand_wide(point, false);
            let occupied =
                first_occupied_in_line(point.line).unwrap_or(Point::new(point.line, last_column));
            if point != occupied {
                return occupied;
            }
            // Already there: jump across soft wraps to the logical line's first occupied cell.
            let mut found = None;
            for line in (top..point.line).rev() {
                if !term.is_wrapped(line) {
                    break;
                }
                found = first_occupied_in_line(line).or(found);
            }
            let mut line = point.line;
            found.unwrap_or_else(|| {
                loop {
                    if let Some(occupied) = first_occupied_in_line(line) {
                        break occupied;
                    }
                    let last_cell = Point::new(line, last_column);
                    if !is_wrap(last_cell) {
                        break last_cell;
                    }
                    line += 1;
                }
            })
        }
        ViMotion::High => Point::new(display_top, first_occupied_column(display_top)),
        ViMotion::Middle => {
            let line = display_top + term.rows() as i32 / 2 - 1;
            Point::new(line, first_occupied_column(line))
        }
        ViMotion::Low => {
            let line = display_top + bottom;
            Point::new(line, first_occupied_column(line))
        }
        ViMotion::WordLeft | ViMotion::WordRightEnd => {
            let right = matches!(motion, ViMotion::WordRightEnd);
            let mut point = expand_wide(point, right);
            // Skip whitespace until right before a word, then to the word's far edge.
            for skip_space in [true, false] {
                let mut next_point = advance(point, right);
                while !is_boundary(point, right) && is_space(next_point) == skip_space {
                    point = next_point;
                    next_point = advance(point, right);
                }
            }
            point
        }
        ViMotion::WordRight => {
            let mut point = expand_wide(point, true);
            // Skip the rest of this word, then the whitespace after it.
            for skip_space in [false, true] {
                while !is_boundary(point, true) && is_space(point) == skip_space {
                    point = advance(point, true);
                }
            }
            point
        }
        ViMotion::Bracket => {
            let start_char = cell(point).c;
            let Some((forward, end_char)) = BRACKET_PAIRS.iter().find_map(|&(open, close)| {
                if open == start_char {
                    Some((true, close))
                } else if close == start_char {
                    Some((false, open))
                } else {
                    None
                }
            }) else {
                return point;
            };
            // Each further bracket like the starting one hides one closing bracket.
            let mut skip_pairs = 0;
            let mut current = point;
            while !is_boundary(current, forward) {
                current = advance(current, forward);
                let c = cell(current).c;
                if c == end_char && skip_pairs == 0 {
                    return current;
                } else if c == start_char {
                    skip_pairs += 1;
                } else if c == end_char {
                    skip_pairs -= 1;
                }
            }
            point
        }
        // Skip empty lines to the next paragraph, then the paragraph to its next empty line.
        ViMotion::ParagraphUp => {
            let line = (top..point.line)
                .rev()
                .skip_while(|&line| is_clear(line))
                .find(|&line| is_clear(line))
                .unwrap_or(top);
            Point::new(line, 0)
        }
        ViMotion::ParagraphDown => {
            let line = (point.line..bottom)
                .skip_while(|&line| is_clear(line))
                .find(|&line| is_clear(line))
                .unwrap_or(bottom);
            Point::new(line, 0)
        }
    }
}

pub(super) fn update_vi_cursor_for_scroll(term: &mut EngineTerm, scroll: Scroll) {
    let Some(vi_cursor) = term.vi_cursor else {
        return;
    };
    let point = term.from_stable(vi_cursor);
    let line = match scroll {
        Scroll::Delta(delta) => point.line - delta,
        Scroll::PageUp => point.line - term.rows() as i32,
        Scroll::PageDown => point.line + term.rows() as i32,
        Scroll::Top => term.topmost_line(),
        Scroll::Bottom => term.bottommost_line(),
    };
    let line = line.clamp(term.topmost_line(), term.bottommost_line());
    let column = match scroll {
        Scroll::Top | Scroll::Bottom => 0,
        _ => term
            .row_cells(line)
            .iter()
            .position(|cell| cell.c != ' ')
            .unwrap_or(0),
    };
    term.vi_cursor = Some(term.to_stable(Point::new(line, column)));
}

pub(super) fn update_selection_to_vi_cursor(term: &mut EngineTerm) -> Option<Point> {
    let vi_cursor = term.vi_cursor?;
    let selection = term.selection.as_mut()?;
    selection.update(vi_cursor, SelectionSide::Left);
    // Both ends are inclusive, like Alacritty's `Selection::include_all`.
    (selection.start.side, selection.end.side) = if selection.start.point <= selection.end.point {
        (SelectionSide::Left, SelectionSide::Right)
    } else {
        (SelectionSide::Right, SelectionSide::Left)
    };
    Some(term.from_stable(vi_cursor))
}

fn engine_cursor_shape(shape: SettingsCursorShape) -> CursorShape {
    CursorShape::from(shape)
}

fn cursor(term: &EngineTerm) -> Cursor {
    if let Some(vi_cursor) = term.vi_cursor {
        return Cursor {
            shape: engine_cursor_shape(term.cursor_shape),
            point: term.from_stable(vi_cursor),
        };
    }
    let position = term.term.cursor_pos();
    let shape = if position.visibility == CursorVisibility::Hidden {
        CursorShape::Hidden
    } else {
        match position.shape {
            WezCursorShape::Default => engine_cursor_shape(term.cursor_shape),
            WezCursorShape::BlinkingBlock | WezCursorShape::SteadyBlock => CursorShape::Block,
            WezCursorShape::BlinkingUnderline | WezCursorShape::SteadyUnderline => {
                CursorShape::Underline
            }
            WezCursorShape::BlinkingBar | WezCursorShape::SteadyBar => CursorShape::Bar,
        }
    };
    Cursor {
        shape,
        point: Point::new(position.y as i32, position.x.min(term.columns() - 1)),
    }
}

pub(super) fn clear_saved_screen(term: &mut EngineTerm) {
    // Scroll the cursor's line to the top, drop everything above and below it.
    let cursor_row = term.term.cursor_pos().y.max(0);
    let mut sequence = String::new();
    if cursor_row > 0 {
        sequence.push_str(&format!("\x1b[{cursor_row}S\x1b[{cursor_row}A"));
    }
    if term.rows() > 1 {
        sequence.push_str("\x1b7\x1b[2;1H\x1b[J\x1b8");
    }
    term.perform(Parser::new().parse_as_vec(sequence.as_bytes()));
    term.term.erase_scrollback();
    term.display_offset = 0;
}

pub(super) fn used_lines(term: &EngineTerm) -> usize {
    if term.term.is_alt_screen_active() {
        return total_lines(term);
    }
    let cursor_line = cursor_line(term).max(0);
    let last_occupied_line = (cursor_line + 1..term.rows() as i32)
        .rev()
        .find(|&line| {
            term.row_cells(line)
                .iter()
                .any(|cell| *cell != EngineCell::default())
        })
        .unwrap_or(cursor_line);
    term.history() + last_occupied_line as usize + 1
}

fn adjusted_last_hovered_word(
    term: &EngineTerm,
    last_content: &Content,
) -> (Option<HoveredWord>, GridLinesChange) {
    let grid_size_changed =
        term.columns() != last_content.columns || term.rows() != last_content.screen_lines;

    let Some(total_lines_delta) = total_lines(term).checked_signed_diff(last_content.total_lines)
    else {
        return (None, GridLinesChange::Unchanged);
    };

    let Some(display_offset_delta) =
        display_offset(term).checked_signed_diff(last_content.display_offset)
    else {
        return (None, GridLinesChange::Unchanged);
    };

    let grid_visible_lines_changed = total_lines_delta != display_offset_delta;

    let grid_lines_change = if grid_size_changed || grid_visible_lines_changed {
        GridLinesChange::Changed
    } else {
        GridLinesChange::Unchanged
    };

    let hovered_word = if let Some(last_hovered_word) = last_content.last_hovered_word.as_ref()
        && grid_lines_change == GridLinesChange::Unchanged
    {
        if total_lines_delta == 0 {
            // Viewport and content are the same, we can reuse existing match
            Some(last_hovered_word.clone())
        } else {
            // Content is changed, but viewport is shifted the same, reuse
            // the match, but need to shift the match lines by the same amount.
            let mut adjusted_hovered_word = last_hovered_word.clone();
            adjusted_hovered_word.word_match = Range::new(
                Point::new(
                    last_hovered_word.word_match.start().line - display_offset_delta as i32,
                    last_hovered_word.word_match.start().column,
                ),
                Point::new(
                    last_hovered_word.word_match.end().line - display_offset_delta as i32,
                    last_hovered_word.word_match.end().column,
                ),
            );

            Some(adjusted_hovered_word)
        }
    } else {
        None
    };

    (hovered_word, grid_lines_change)
}

pub(super) fn make_content(term: &EngineTerm, last_content: &Content) -> Content {
    let cells = visible_cells(term);
    let display_offset = display_offset(term);
    let selection = selection_range(term).map(|(_, range)| range);
    let selection_text = selection.and_then(|_| selection_text(term));
    let (last_hovered_word, grid_lines_change) = adjusted_last_hovered_word(term, last_content);
    let cursor = cursor(term);
    let cursor_char = term
        .row_cells(cursor.point.line)
        .get(cursor.point.column)
        .map_or(' ', |cell| cell.c);

    let bottom_line = term.bottommost_line() - display_offset as i32;
    let bottom_row_occupied = cursor.point.line >= bottom_line
        || cells
            .iter()
            .rev()
            .take_while(|cell| cell.point.line >= bottom_line)
            .any(|cell| cell.cell.character() != ' ');

    Content {
        cells,
        images: visible_images(term),
        mode: term.modes(),
        total_lines: total_lines(term),
        display_offset,
        columns: term.columns(),
        screen_lines: term.rows(),
        selection_text,
        selection,
        cursor,
        cursor_char,
        terminal_bounds: last_content.terminal_bounds,
        last_hovered_word,
        grid_lines_change,
        scrolled_to_top: display_offset == term.history(),
        scrolled_to_bottom: display_offset == 0,
        bottom_row_occupied,
    }
}

pub(super) fn content_text(term: &EngineTerm) -> String {
    let range = full_content_range(term);
    bounds_to_string(term, range.start(), range.end())
}

pub(super) fn total_lines(term: &EngineTerm) -> usize {
    term.term.screen().scrollback_rows()
}

pub(super) fn screen_lines(term: &EngineTerm) -> usize {
    term.rows()
}

pub(super) fn full_content_range(term: &EngineTerm) -> Range {
    Range::new(
        Point::new(term.topmost_line(), 0),
        Point::new(term.bottommost_line(), term.columns() - 1),
    )
}

pub(super) fn last_non_empty_lines(term: &EngineTerm, line_count: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current_line = term.bottommost_line();
    while current_line >= term.topmost_line() && lines.len() < line_count {
        let start = term.line_search_left(current_line);
        let text = bounds_to_string(
            term,
            Point::new(start, 0),
            Point::new(current_line, term.columns() - 1),
        );
        let trimmed = text.trim_end();
        if !trimmed.is_empty() {
            lines.push(trimmed.to_string());
        }
        current_line = start - 1;
    }
    lines.reverse();
    lines
}

pub(super) fn find_from_terminal_point(
    term: &EngineTerm,
    point: Point,
    regex_searches: &mut RegexSearches,
    path_style: PathStyle,
) -> Option<HyperlinkMatch> {
    hyperlinks::find_from_grid_point(term, term.clamp(point), regex_searches, path_style)
}

/// Appends a task summary after the terminal's output, once the PTY is gone.
pub(super) fn append_text_to_term(term: &mut EngineTerm, text_lines: &[&str]) {
    let mut text = String::from("\r\n");
    for line in text_lines {
        text.extend(line.chars().filter(|c| !c.is_control()));
        text.push_str("\r\n");
    }
    term.perform(Parser::new().parse_as_vec(text.as_bytes()));
}

pub(super) fn search_matches(term: &EngineTerm, searcher: Search) -> Vec<Range> {
    let mut matches = Vec::new();
    hyperlinks::LogicalLine::for_each(term, term.topmost_line()..=term.bottommost_line(), |line| {
        for found in searcher.search.find_iter(&line.text) {
            if !found.is_empty() {
                matches.push(line.range(found.range()));
            }
        }
    });
    matches
}

impl Search {
    /// Smart case, like Alacritty: an uppercase letter makes the search case sensitive.
    pub fn new(search: &str) -> Option<Self> {
        let search = RegexBuilder::new(search)
            .case_insensitive(!search.chars().any(char::is_uppercase))
            .build()
            .ok()?;
        Some(Self { search })
    }
}

impl Hyperlink {
    pub fn new<T: ToString>(id: Option<T>, uri: String) -> Self {
        Self {
            data: HyperlinkData::Owned {
                id: id.map(|id| Arc::from(id.to_string())),
                uri: Arc::from(uri),
            },
        }
    }

    pub fn id(&self) -> Option<&str> {
        match &self.data {
            HyperlinkData::Engine(hyperlink) => hyperlink.params().get("id").map(String::as_str),
            HyperlinkData::Owned { id, .. } => id.as_deref(),
        }
    }

    pub fn uri(&self) -> &str {
        match &self.data {
            HyperlinkData::Engine(hyperlink) => hyperlink.uri(),
            HyperlinkData::Owned { uri, .. } => uri,
        }
    }

    fn from_engine(hyperlink: EngineHyperlink) -> Self {
        Self {
            data: HyperlinkData::Engine(hyperlink),
        }
    }
}

impl Cell {
    #[inline]
    pub fn character(&self) -> char {
        self.cell.c
    }

    #[cfg(test)]
    pub(crate) fn set_character(&mut self, character: char) {
        self.cell.c = character;
    }

    #[inline]
    pub fn foreground(&self) -> Color {
        self.cell.fg
    }

    #[inline]
    pub fn background(&self) -> Color {
        self.cell.bg
    }

    #[inline]
    pub fn zerowidth(&self) -> Option<&[char]> {
        self.cell
            .extra
            .as_ref()
            .map(|extra| extra.zerowidth.as_slice())
            .filter(|zerowidth| !zerowidth.is_empty())
    }

    #[cfg(test)]
    pub(crate) fn push_zerowidth(&mut self, character: char) {
        Arc::make_mut(self.cell.extra.get_or_insert_with(Default::default))
            .zerowidth
            .push(character);
    }

    #[inline]
    pub fn hyperlink(&self) -> Option<Hyperlink> {
        self.cell.extra.as_ref()?.hyperlink.clone()
    }

    #[inline]
    pub fn is_inverse(&self) -> bool {
        self.cell.flags & INVERSE != 0
    }

    #[inline]
    pub fn is_wide_char_spacer(&self) -> bool {
        self.cell.flags & WIDE_CHAR_SPACER != 0
    }

    #[inline]
    pub fn is_dim(&self) -> bool {
        self.cell.flags & DIM != 0
    }

    #[inline]
    pub fn has_underline(&self) -> bool {
        self.cell.flags & (UNDERLINE | UNDERCURL) != 0
    }

    #[inline]
    pub fn has_undercurl(&self) -> bool {
        self.cell.flags & UNDERCURL != 0
    }

    #[inline]
    pub fn has_strikeout(&self) -> bool {
        self.cell.flags & STRIKEOUT != 0
    }

    #[inline]
    pub fn is_bold(&self) -> bool {
        self.cell.flags & BOLD != 0
    }

    #[inline]
    pub fn is_italic(&self) -> bool {
        self.cell.flags & ITALIC != 0
    }

    #[inline]
    pub fn has_visible_style_modifier(&self) -> bool {
        self.cell.flags & (UNDERLINE | UNDERCURL | INVERSE | STRIKEOUT) != 0
    }
}

impl Iterator for RenderableCells {
    type Item = IndexedCell;

    fn next(&mut self) -> Option<Self::Item> {
        self.cells.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.cells.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn test_term(columns: usize, lines: usize) -> Arc<EngineTermLock> {
        let (events_tx, _events_rx) = futures::channel::mpsc::unbounded();
        let bounds = TerminalBounds::new(
            gpui::px(10.),
            gpui::px(10.),
            gpui::bounds(
                gpui::point(gpui::px(0.), gpui::px(0.)),
                gpui::size(gpui::px(columns as f32 * 10.), gpui::px(lines as f32 * 10.)),
            ),
        );
        new_term(
            &pty_term_config(1000, SettingsCursorShape::default()),
            bounds,
            events_tx,
            AlternateScroll::On,
            0,
        )
    }

    fn feed(term: &Arc<EngineTermLock>, bytes: &str) {
        feed_locked(&mut term.lock(), bytes);
    }

    fn feed_locked(term: &mut EngineTerm, bytes: &str) {
        OutputParser::new().advance(term, bytes.as_bytes());
    }

    #[test]
    fn engine_hyperlink_keeps_engine_storage() {
        let hyperlink = Hyperlink::from_engine(Arc::new(WezHyperlink::new_with_id(
            "https://example.com",
            "id",
        )));

        assert!(matches!(&hyperlink.data, HyperlinkData::Engine(_)));
        assert_eq!(hyperlink.id(), Some("id"));
        assert_eq!(hyperlink.uri(), "https://example.com");
    }

    #[test]
    fn cell_clone_shares_extra_storage() {
        let mut cell = Cell::default();
        cell.push_zerowidth('a');
        let converted = cell.clone();

        match (&cell.cell.extra, &converted.cell.extra) {
            (Some(extra), Some(converted_extra)) => assert!(Arc::ptr_eq(extra, converted_extra)),
            _ => panic!("expected extra storage on both cells"),
        }
    }

    #[test]
    fn programs_toggle_alternate_scroll_and_newline_mode() {
        let term = test_term(20, 5);
        assert!(term.lock().modes().contains(Modes::ALTERNATE_SCROLL));
        feed(&term, "\x1b[?1007l\x1b[20h");
        let modes = term.lock().modes();
        assert!(!modes.contains(Modes::ALTERNATE_SCROLL));
        assert!(modes.contains(Modes::LINE_FEED_NEW_LINE));

        // In newline mode a line feed also returns the carriage.
        feed(&term, "ab\ncd");
        assert_eq!(content_text(&term.lock()).trim_end(), "ab\ncd");

        feed(&term, "\x1b[?1007h\x1b[20l");
        let modes = term.lock().modes();
        assert!(modes.contains(Modes::ALTERNATE_SCROLL));
        assert!(!modes.contains(Modes::LINE_FEED_NEW_LINE));
    }

    #[test]
    fn full_reset_restores_alternate_scroll() {
        let term = test_term(20, 5);
        feed(&term, "\x1b[?1007l\x1b[20h\x1bc");
        let modes = term.lock().modes();
        assert!(modes.contains(Modes::ALTERNATE_SCROLL));
        assert!(!modes.contains(Modes::LINE_FEED_NEW_LINE));
    }

    #[test]
    fn newline_mode_survives_leaving_an_inactive_alternate_screen() {
        let term = test_term(20, 5);
        feed(&term, "\x1b[20h\x1b[?1049l");
        assert!(term.lock().modes().contains(Modes::LINE_FEED_NEW_LINE));
        // In one batch: enter, set LNM, leave (which restores the cursor and clears LNM).
        feed(&term, "\x1b[?1049h\x1b[20h\x1b[?1049l");
        assert!(!term.lock().modes().contains(Modes::LINE_FEED_NEW_LINE));
    }

    #[test]
    fn vi_selection_includes_both_ends() {
        let term = test_term(20, 5);
        feed(&term, "abcdef");
        let mut term = term.lock();
        toggle_vi_mode(&mut term);
        vi_goto_point(&mut term, Point::new(0, 2));
        let selection = Selection::new(
            SelectionType::Simple,
            Point::new(0, 2),
            SelectionSide::Right,
        );
        set_selection(&mut term, Some(&selection));
        vi_motion(&mut term, ViMotion::Right);
        assert_eq!(selection_text(&term).as_deref(), Some("cd"));
        vi_motion(&mut term, ViMotion::Left);
        vi_motion(&mut term, ViMotion::Left);
        assert_eq!(selection_text(&term).as_deref(), Some("bc"));
    }

    /// Feeds `bytes` plus a device attributes query, and returns every reply up
    /// to the answer to that query.
    fn replies(term: &Arc<EngineTermLock>, bytes: &str) -> String {
        #[derive(Clone, Default)]
        struct Replies(Arc<Mutex<Vec<u8>>>);
        impl io::Write for Replies {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                self.0.lock().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let replies = Replies::default();
        *term.lock().pty_writer.lock() = Some(Box::new(replies.clone()));
        feed(term, &format!("{bytes}\x1b[c"));
        // `wezterm-term` answers from its own writer thread.
        for _ in 0..500 {
            let text = String::from_utf8(replies.0.lock().clone()).unwrap();
            if text.ends_with('c') {
                return text;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no reply to the device attributes query");
    }

    /// A 20x10 pixel PNG; the test terminal's cells are 10x10 pixels.
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAABQAAAAKCAYAAAC0VX7mAAAAF0lEQVR42mP4z8Dwn5qYYdTAUQOHo4EAf0SOgC3jbuQAAAAASUVORK5CYII=";

    #[test]
    fn kitty_image_reaches_content() {
        let term = test_term(20, 5);
        feed(&term, &format!("ab\x1b_Ga=T,f=100;{PNG}\x1b\\"));
        let content = make_content(&term.lock(), &Content::default());

        let [image] = content.images.as_slice() else {
            panic!("expected one image, got {:?}", content.images);
        };
        assert_eq!(image.point, Point::new(0, 2));
        assert_eq!((image.columns, image.lines), (2., 1.));
        assert_eq!(image.source, [0., 0., 1., 1.]);
        assert_eq!(image.z_index, 0);
        assert_eq!(image.pixel_size(), Some((20, 10)));
        let (width, height, pixels) = image.rgba().unwrap();
        assert_eq!((width, height, pixels.len()), (20, 10, 20 * 10 * 4));
        assert_eq!(pixels[..4], [255, 0, 0, 255]);

        // The same pixels keep their id, so painters can cache by it.
        let again = make_content(&term.lock(), &Content::default());
        assert_eq!(again.images[0].id, image.id);
    }

    #[test]
    fn kitty_images_scroll_split_and_clear_with_the_screen() {
        let term = test_term(20, 5);
        // Scaled to 4x3 cells, then text overwrites one cell of the middle row.
        feed(&term, &format!("\x1b_Ga=T,f=100,c=4,r=3,C=1;{PNG}\x1b\\"));
        feed(&term, "\x1b[2;2Hx");
        let images = make_content(&term.lock(), &Content::default()).images;
        let rects = images
            .iter()
            .map(|image| (image.point, image.columns, image.lines))
            .collect::<Vec<_>>();
        assert_eq!(
            rects,
            [
                (Point::new(0, 0), 4., 1.),
                (Point::new(1, 0), 1., 1.),
                (Point::new(1, 2), 2., 1.),
                (Point::new(2, 0), 4., 1.),
            ]
        );
        assert_eq!(images[2].source, [0.5, 1. / 3., 1., 2. / 3.]);

        // Scrolling moves the image with its lines, and out of the viewport.
        feed(&term, "\x1b[5;1H\n\n");
        let images = make_content(&term.lock(), &Content::default()).images;
        assert_eq!(images.len(), 1);
        assert_eq!(images[0].point, Point::new(0, 0));
        scroll_display(&mut term.lock(), Scroll::Delta(2));
        let images = make_content(&term.lock(), &Content::default()).images;
        assert_eq!(images.len(), 4);
        assert_eq!(images[0].point, Point::new(-2, 0));

        scroll_display(&mut term.lock(), Scroll::Delta(-2));
        feed(&term, "\x1b[2J\x1b[3J");
        assert!(
            make_content(&term.lock(), &Content::default())
                .images
                .is_empty()
        );
    }

    #[test]
    fn kitty_graphics_query_is_answered_and_files_are_refused() {
        let term = test_term(20, 5);
        let reply = replies(&term, "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\");
        assert!(reply.starts_with("\x1b_Gi=31;OK\x1b\\"), "{reply:?}");

        // Reading (and deleting) a file named by terminal output is refused.
        use base64::Engine as _;
        let path = std::env::temp_dir().join("newvim-kitty-graphics-test.png");
        std::fs::write(
            &path,
            base64::engine::general_purpose::STANDARD
                .decode(PNG)
                .unwrap(),
        )
        .unwrap();
        let name = base64::engine::general_purpose::STANDARD.encode(path.to_str().unwrap());
        for medium in ["t", "f", "s"] {
            let reply = replies(
                &term,
                &format!("\x1b_Gi=7,a=T,f=100,t={medium};{name}\x1b\\"),
            );
            assert!(reply.starts_with("\x1b_Gi=7;EPERM"), "{reply:?}");
        }
        assert!(path.exists());
        std::fs::remove_file(&path).unwrap();
        assert!(
            make_content(&term.lock(), &Content::default())
                .images
                .is_empty()
        );
    }

    #[test]
    fn colour_queries_are_answered_from_theme_colours() {
        let (events_tx, _events_rx) = futures::channel::mpsc::unbounded();
        let config = pty_term_config(1000, SettingsCursorShape::default());
        let term = new_term(
            &config,
            TerminalBounds::default(),
            events_tx,
            AlternateScroll::On,
            0,
        );
        set_theme_colors(&config, |index| Rgb {
            r: index as u8,
            g: (index >> 8) as u8,
            b: 0x80,
        });

        let text = replies(&term, "\x1b]4;7;?\x07\x1b]10;?\x07\x1b]11;?\x07");
        assert!(text.contains("\x1b]4;7;rgb:0707/0000/8080"), "{text:?}");
        assert!(text.contains("\x1b]10;rgb:0000/0101/8080"), "{text:?}");
        assert!(text.contains("\x1b]11;rgb:0101/0101/8080"), "{text:?}");

        // A colour the program set wins over the theme's.
        let text = replies(&term, "\x1b]11;rgb:12/34/56\x07\x1b]11;?\x07");
        assert!(text.contains("\x1b]11;rgb:1212/3434/5656"), "{text:?}");
    }

    /// Reading the clipboard over OSC 52 was off before the engine swap (shells
    /// had Alacritty's default `Osc52::OnlyCopy`, display-only terminals
    /// `Osc52::Disabled`), and stays off.
    #[test]
    fn clipboard_read_requests_are_ignored() {
        let term = test_term(20, 5);
        let text = replies(&term, "\x1b]52;c;?\x07");
        assert!(!text.contains("]52"), "{text:?}");
    }

    #[test]
    fn engine_reports_modes_set_by_escapes() {
        let term = test_term(20, 5);
        feed(
            &term,
            "\x1b[?1h\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[?1049h",
        );
        let modes = term.lock().modes();
        assert!(modes.contains(Modes::APP_CURSOR));
        assert!(modes.contains(Modes::BRACKETED_PASTE));
        assert!(modes.contains(Modes::ALT_SCREEN));
        assert!(modes.contains(Modes::MOUSE_DRAG));
        assert!(modes.intersects(Modes::MOUSE_MODE));
        assert!(modes.contains(Modes::SGR_MOUSE));
        assert!(!modes.contains(Modes::MOUSE_REPORT_CLICK));
        assert!(!modes.contains(Modes::VI));
    }

    #[test]
    fn colours_and_attributes_reach_cells() {
        let term = test_term(20, 5);
        feed(&term, "\x1b[1;31mR\x1b[0;38;2;1;2;3;4mT\x1b[0;38;5;200mI");
        let term = term.lock();
        let cells = term.row_cells(0);
        assert_eq!(cells[0].fg, Color::Named(NamedColor::Red));
        assert!(cells[0].flags & BOLD != 0);
        assert_eq!(cells[1].fg, Color::Spec(Rgb { r: 1, g: 2, b: 3 }));
        assert!(cells[1].flags & UNDERLINE != 0);
        assert_eq!(cells[2].fg, Color::Indexed(200));
        assert_eq!(cells[3].bg, Color::Named(NamedColor::Background));
    }

    #[test]
    fn rows_are_readable_after_the_line_ring_wraps() {
        let term = test_term(8, 4);
        // Fill scrollback, then resize and keep printing so the engine's ring buffer wraps.
        for round in 0..4 {
            for line in 0..1500 {
                feed(&term, &format!("r{round}l{line}\r\n"));
            }
            let mut term = term.lock();
            term.term.resize(wezterm_term::TerminalSize {
                rows: 4 + round,
                cols: 8 + round,
                ..Default::default()
            });
            for line in term.topmost_line()..=term.bottommost_line() {
                term.row_cells(line);
            }
        }
    }

    #[test]
    fn scrollback_and_display_offset() {
        let term = test_term(10, 3);
        feed(&term, "1\r\n2\r\n3\r\n4\r\n5");
        let mut term = term.lock();
        assert_eq!(history_size(&term), 2);
        assert_eq!(content_text(&term), "1\n2\n3\n4\n5");
        scroll_display(&mut term, Scroll::Top);
        assert_eq!(display_offset(&term), 2);
        let content = make_content(&term, &Content::default());
        assert_eq!(content.cells[0].point, Point::new(-2, 0));
        assert_eq!(content.cells[0].character(), '1');

        // New output keeps a scrolled viewport on the same text.
        term.perform(Parser::new().parse_as_vec(b"\r\n6"));
        assert_eq!(display_offset(&term), 3);
    }

    #[test]
    fn wide_chars_get_spacers_and_wrapped_rows_join() {
        let term = test_term(4, 3);
        feed(&term, "例ab cd");
        let mut term = term.lock();
        let cells = term.row_cells(0);
        assert_eq!(cells[0].c, '例');
        assert!(cells[1].flags & WIDE_CHAR_SPACER != 0);
        assert!(term.is_wrapped(0));
        assert_eq!(content_text(&term).trim_end(), "例ab cd");

        // A blank just before the soft wrap is kept.
        feed_locked(&mut term, "\r\nabc de");
        assert!(content_text(&term).ends_with("\nabc de"));
    }

    #[test]
    fn semantic_selection_stops_at_tree_branch() {
        let term = test_term(30, 3);
        feed(&term, "└─zms-demo.target");
        let mut term = term.lock();
        let selection = Selection::new(
            SelectionType::Semantic,
            Point::new(0, 2),
            SelectionSide::Left,
        );
        set_selection(&mut term, Some(&selection));

        assert_eq!(selection_text(&term).as_deref(), Some("zms-demo.target"));
    }

    #[test]
    fn simple_and_line_selection_text() {
        let term = test_term(10, 3);
        feed(&term, "hello\r\nworld");
        let mut term = term.lock();
        let selection = Selection::simple_range(Range::new(Point::new(0, 1), Point::new(1, 2)));
        set_selection(&mut term, Some(&selection));
        assert_eq!(selection_text(&term).as_deref(), Some("ello\nwor"));

        let selection = Selection::new(SelectionType::Lines, Point::new(1, 3), SelectionSide::Left);
        set_selection(&mut term, Some(&selection));
        assert_eq!(selection_text(&term).as_deref(), Some("world\n"));

        // Selections follow their text as output scrolls it.
        term.perform(Parser::new().parse_as_vec(b"\r\n\r\n"));
        assert_eq!(selection_text(&term).as_deref(), Some("world\n"));
    }

    #[test]
    fn search_finds_matches_across_wrapped_rows() {
        let term = test_term(4, 3);
        feed(&term, "xxfoobar");
        let term = term.lock();
        let matches = search_matches(&term, Search::new("foobar").unwrap());
        assert_eq!(
            matches,
            vec![Range::new(Point::new(0, 2), Point::new(1, 3))]
        );
    }

    #[test]
    fn search_orders_matches_through_scrollback_with_smart_case() {
        let term = test_term(10, 3);
        feed(&term, "foo1\r\nbar\r\nFoo2\r\nbaz\r\nfoo3");
        let mut term = term.lock();
        let found = |line| Range::new(Point::new(line, 0), Point::new(line, 3));
        let matches = search_matches(&term, Search::new(r"foo\d").unwrap());
        assert_eq!(matches, vec![found(-2), found(0), found(2)]);
        assert_eq!(
            search_matches(&term, Search::new(r"Foo\d").unwrap()),
            vec![found(0)]
        );

        // Going to a match in scrollback brings it into view; the next one scrolls back.
        scroll_to_point(&mut term, matches[0].start());
        assert_eq!(display_offset(&term), 2);
        scroll_to_point(&mut term, matches[2].start());
        assert_eq!(display_offset(&term), 0);
    }

    /// Runs `motions` from `start` and returns where the vi cursor lands after each.
    fn vi_points(term: &mut EngineTerm, start: Point, motions: &[ViMotion]) -> Vec<Point> {
        if term.vi_cursor.is_none() {
            toggle_vi_mode(term);
        }
        vi_goto_point(term, start);
        motions
            .iter()
            .map(|&motion| {
                vi_motion(term, motion);
                cursor(term).point
            })
            .collect()
    }

    // Alacritty's `motion_word`.
    #[test]
    fn vi_word_motions() {
        let term = test_term(20, 20);
        feed(&term, "a;  a;");
        assert_eq!(
            vi_points(
                &mut term.lock(),
                Point::new(0, 0),
                &[
                    ViMotion::WordRightEnd,
                    ViMotion::WordRightEnd,
                    ViMotion::WordLeft,
                    ViMotion::WordLeft,
                    ViMotion::WordRight,
                ],
            ),
            [(0, 1), (0, 5), (0, 4), (0, 0), (0, 4)].map(|(line, column)| Point::new(line, column))
        );
    }

    #[test]
    fn vi_word_motions_cross_rows() {
        let term = test_term(6, 4);
        // Rows: "ab cde" (wrapped), "fgh", "ij  kl".
        feed(&term, "ab cdefgh\r\nij  kl");
        let mut term = term.lock();
        assert_eq!(
            vi_points(
                &mut term,
                Point::new(0, 0),
                &[ViMotion::WordRight, ViMotion::WordRight, ViMotion::WordLeft],
            ),
            [Point::new(0, 3), Point::new(2, 0), Point::new(0, 3)]
        );
        assert_eq!(
            vi_points(&mut term, Point::new(0, 3), &[ViMotion::WordRightEnd; 2]),
            [Point::new(1, 2), Point::new(2, 1)]
        );
    }

    // Alacritty's `scroll_word`.
    #[test]
    fn vi_word_motions_scroll_through_history() {
        let term = test_term(20, 20);
        feed(&term, &"\r\n".repeat(24));
        let mut term = term.lock();
        assert_eq!(history_size(&term), 5);

        let left = vi_points(&mut term, Point::new(0, 0), &[ViMotion::WordLeft]);
        assert_eq!(left, [Point::new(-5, 0)]);
        assert_eq!(display_offset(&term), 5);

        let right = vi_points(&mut term, Point::new(-5, 0), &[ViMotion::WordRight]);
        assert_eq!(right, [Point::new(19, 19)]);
        assert_eq!(display_offset(&term), 0);
    }

    #[test]
    fn vi_bracket_motion_finds_the_matching_bracket() {
        let term = test_term(20, 5);
        feed(&term, "(x[y]\r\n z)");
        let mut term = term.lock();
        assert_eq!(
            vi_points(&mut term, Point::new(0, 0), &[ViMotion::Bracket; 2]),
            [Point::new(1, 2), Point::new(0, 0)]
        );
        assert_eq!(
            vi_points(&mut term, Point::new(0, 2), &[ViMotion::Bracket; 2]),
            [Point::new(0, 4), Point::new(0, 2)]
        );
        // Not on a bracket, and a bracket without a partner: stay put.
        assert_eq!(
            vi_points(&mut term, Point::new(0, 1), &[ViMotion::Bracket]),
            [Point::new(0, 1)]
        );
        feed_locked(&mut term, "\r\n]");
        assert_eq!(
            vi_points(&mut term, Point::new(2, 0), &[ViMotion::Bracket]),
            [Point::new(2, 0)]
        );
    }

    #[test]
    fn vi_line_motions_follow_soft_wraps() {
        let term = test_term(4, 3);
        // Rows: "abcd" (wrapped), "ef".
        feed(&term, "abcdef");
        let mut term = term.lock();
        assert_eq!(
            vi_points(
                &mut term,
                Point::new(0, 3),
                &[ViMotion::Right, ViMotion::Left]
            ),
            [Point::new(1, 0), Point::new(0, 3)]
        );
        assert_eq!(
            vi_points(&mut term, Point::new(0, 0), &[ViMotion::Last; 2]),
            [Point::new(0, 3), Point::new(1, 1)]
        );
        assert_eq!(
            vi_points(&mut term, Point::new(1, 1), &[ViMotion::First; 2]),
            [Point::new(1, 0), Point::new(0, 0)]
        );
    }
}
