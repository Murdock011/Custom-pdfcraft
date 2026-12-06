//! Custom PdfCraft Android: the phone layout. It takes the place of the desktop chrome
//! (`chrome::shell`) when the Android host turns it on with [`PdfCraftApp::set_phone_layout`].
//!
//! - A top bar: Home, the document's name, Find tools and commands, Undo, and the menu button.
//! - The document area: the desktop dock (`chrome::window_body`), so every panel and tool the
//!   desktop has is still there.
//! - A bottom bar while a document is open: Read, Scroll or Select, the touch comment tools
//!   (Highlight, Note, Draw, Text), the modes (All tools, Edit, E-Sign), Pages and Save.
//! - The menu sheet: every desktop menu (File, Edit, View, …) as one list with large rows. A row
//!   fires the same command the menu item does.
//!
//! Sizes: controls get at least [`TOUCH`] points of height and more padding, so a finger hits them.

use craft::behavior::IconId;
use craft::keymap::CommandRef;
use craft::menu::Node;
use craft::ui::buttons::IconButton;
use craft::ui::contract::{Bind, Props as _, Show as _};
use craft::ui::runtime::commands::{FireSource, fire};
use craft::ui::runtime::env::WindowKey;
use craft::ui::shell::{AppShell, Slot, SlotSize};

use crate::tools::comments::CommentTool;
use crate::{Mode, PdfCraftApp, QuickTool};

/// The smallest height of a control a finger can hit reliably, in points (Android's 48 dp target,
/// less the spacing around it).
pub(crate) const TOUCH: f32 = 40.0;

/// The phone layout's own state.
#[derive(Default)]
pub(crate) struct PhoneState {
    /// The phone layout is on (the Android host turns it on).
    pub on: bool,
    /// The menu sheet is open.
    pub menu_open: bool,
    /// The panels sheet is open.
    pub panels_open: bool,
    /// A side panel the user opened from the Panels list shows beside the page.
    pub side_shown: bool,
    /// The document shown last pass, to close the sheets when another one shows.
    pub last_active: Option<usize>,
}

impl PdfCraftApp {
    /// Turns the phone layout on or off (Custom PdfCraft Android). On a phone one finger scrolls the
    /// page, so the Hand tool is the starting tool.
    pub fn set_phone_layout(&mut self, on: bool) {
        self.phone.on = on;
        if on && self.quick_tool == QuickTool::Select {
            self.quick_tool = QuickTool::Hand;
        }
        // A side panel beside the page leaves no room on a phone: the panels open from the bottom
        // bar instead. Pages open at the phone's width.
        if on {
            self.set_left_open(false);
            let _ = self.set_option(&egui::Context::default(), "default-zoom", "fit-width");
        }
    }

    /// Whether the phone layout's menu sheet is open.
    pub fn phone_menu_open(&self) -> bool {
        self.phone.menu_open
    }

    /// Whether the phone layout is on.
    pub fn phone_layout(&self) -> bool {
        self.phone.on
    }
}

/// Larger controls and spacing for touch.
fn touch_style(ctx: &egui::Context) {
    // Set again only when a theme change put the desktop sizes back.
    if ctx.global_style().spacing.interact_size.y >= TOUCH {
        return;
    }
    ctx.all_styles_mut(|style| {
        let spacing = &mut style.spacing;
        spacing.interact_size.y = spacing.interact_size.y.max(TOUCH);
        spacing.button_padding = spacing.button_padding.max(egui::vec2(10.0, 8.0));
        spacing.item_spacing = spacing.item_spacing.max(egui::vec2(8.0, 6.0));
        spacing.icon_width = spacing.icon_width.max(20.0);
        spacing.icon_width_inner = spacing.icon_width_inner.max(12.0);
        spacing.combo_width = spacing.combo_width.max(120.0);
        spacing.scroll.bar_width = spacing.scroll.bar_width.max(8.0);
        spacing.scroll.floating = true;
        style.interaction.tooltip_delay = f32::INFINITY;
    });
}

/// The phone layout for this pass.
pub(crate) fn shell(app: &mut PdfCraftApp, ui: &mut egui::Ui) {
    touch_style(ui.ctx());
    craft::ui::dialog::set_close_button(ui.ctx(), true);
    let bars = !app.full_screen_document();
    let out = AppShell::new(WindowKey::main())
        .toast_alignment(egui::Align2::CENTER_BOTTOM)
        .screen_mode(Bind::given(app.screen_mode))
        .allow_reveal(false)
        .top(Slot::new("phone-top").size(SlotSize::Content).visible(bars), |ui, _, app: &mut PdfCraftApp| top_bar(app, ui))
        .bottom(Slot::new("phone-tools").size(SlotSize::Content).visible(bars), |ui, _, app: &mut PdfCraftApp| bottom_bar(app, ui))
        .body(|ui, _, app: &mut PdfCraftApp| crate::chrome::window_body(app, ui))
        .show(ui, app);
    app.set_screen_mode(out.screen_mode);
    // A panel closed by its own Close button is shown again only from the Panels list.
    if app.phone.side_shown && !crate::panels::side_panels::state(app)["side_open"].as_bool().unwrap_or(false) {
        app.phone.side_shown = false;
    }
    // A document that opened or closed shows itself: the sheets give it the screen.
    if app.active != app.phone.last_active {
        app.phone.last_active = app.active;
        app.phone.menu_open = false;
        app.phone.panels_open = false;
    }
    if app.phone.menu_open {
        menu_sheet(app, ui.ctx());
    } else if app.phone.panels_open {
        panels_sheet(app, ui.ctx());
    }
}

/// Home, the document's name, Find, Undo and the menu button.
fn top_bar(app: &mut PdfCraftApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.set_min_height(TOUCH + 8.0);
        let home = app.active.is_none() && !app.combine_showing();
        if IconButton::new(IconId::new(crate::chrome::HOME_ICON)).label(tl!("Home")).selected(home).show(ui).clicked() {
            app.active = None;
            app.combine_tab.focused = false;
        }
        let right = 3.0 * (TOUCH + ui.spacing().item_spacing.x);
        let title = if app.active.is_some() {
            app.window_title.rsplit_once(" — ").map_or(app.window_title.as_str(), |(name, _)| name).to_owned()
        } else {
            "PdfCraft".to_owned()
        };
        let width = (ui.available_width() - right).max(40.0);
        ui.add_sized([width, TOUCH], egui::Label::new(egui::RichText::new(title).strong()).truncate());
        IconButton::command(IconId::new("search"), "view.palette").label(tl!("Find tools and commands")).show(ui);
        IconButton::command(IconId::new("undo"), "edit.undo").show(ui);
        let more = IconButton::new(IconId::new("more")).label(tl!("Menu")).selected(app.phone.menu_open).show(ui);
        if more.clicked() {
            app.phone.menu_open = !app.phone.menu_open;
        }
    });
}

/// One tool or mode on the bottom bar.
struct Tile {
    icon: &'static str,
    label: &'static str,
    selected: bool,
    action: Action,
}

enum Action {
    Mode(Mode),
    Command(&'static str),
    /// The All tools view over the whole screen; a second tap closes it.
    AllTools,
    /// The panels sheet.
    Panels,
}

/// The bottom bar: reading, the touch tools and the modes, as labelled tiles that scroll sideways.
fn bottom_bar(app: &mut PdfCraftApp, ui: &mut egui::Ui) {
    let tool = app.quick_tool;
    let comment = |t: CommentTool| tool == QuickTool::Comment(t);
    let all_tools = Tile { icon: "layout_grid", label: "All tools", selected: app.all_tools_full, action: Action::AllTools };
    if app.active.is_none() {
        // Home: open a document, or start from a tool.
        let tiles = [Tile { icon: "folder_open", label: "Open", selected: false, action: Action::Command("file.open") }, all_tools];
        tile_rows(app, ui, tiles);
        return;
    }
    let tiles = [
        Tile { icon: "eye", label: "Read", selected: app.mode == Mode::Read, action: Action::Mode(Mode::Read) },
        Tile { icon: "hand", label: "Scroll", selected: tool == QuickTool::Hand, action: Action::Command("view.hand_tool") },
        Tile { icon: "pointer", label: "Select", selected: tool == QuickTool::Select, action: Action::Command("view.select_tool") },
        Tile { icon: "a-large-small", label: "Highlight", selected: comment(CommentTool::Highlight), action: Action::Command("comment.highlight") },
        Tile { icon: "note", label: "Note", selected: comment(CommentTool::Note), action: Action::Command("comment.note") },
        Tile { icon: "pencil", label: "Draw", selected: comment(CommentTool::Ink), action: Action::Command("comment.ink") },
        Tile { icon: "text-cursor-input", label: "Text", selected: comment(CommentTool::TextBox), action: Action::Command("comment.freetext") },
        all_tools,
        Tile { icon: "pen-line", label: "Edit", selected: app.mode == Mode::Edit && app.left_open(), action: Action::Mode(Mode::Edit) },
        Tile { icon: "signature", label: "E-Sign", selected: app.mode == Mode::Sign && app.left_open(), action: Action::Mode(Mode::Sign) },
        Tile { icon: "panel-right", label: "Panels", selected: app.phone.panels_open, action: Action::Panels },
        Tile { icon: "files", label: "Pages", selected: false, action: Action::Command("page.organize") },
        Tile { icon: "save", label: "Save", selected: false, action: Action::Command("file.save") },
    ];
    tile_rows(app, ui, tiles);
}

/// The narrowest tile, in points: an icon with a short label under it.
const TILE_WIDTH: f32 = 54.0;

/// `tiles` in rows that fit the screen's width (a sideways scroll would take the finger's swipe
/// from the tiles' buttons, so every tile stays in view).
fn tile_rows<const N: usize>(app: &mut PdfCraftApp, ui: &mut egui::Ui, tiles: [Tile; N]) {
    let ctx = ui.ctx().clone();
    let per_row = ((ui.available_width() / TILE_WIDTH).floor() as usize).clamp(1, N.max(1));
    let rows = N.div_ceil(per_row);
    // Rows hold the same count, so the tiles line up in columns.
    let per_row = N.div_ceil(rows.max(1));
    let width = ui.available_width() / per_row as f32;
    let spacing = ui.spacing().item_spacing.x;
    for row in tiles.chunks(per_row) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for tile in row {
                if tile_button(ui, tile, width) {
                    run(app, &ctx, &tile.action);
                }
            }
        });
    }
    ui.spacing_mut().item_spacing.x = spacing;
}

fn tile_button(ui: &mut egui::Ui, tile: &Tile, width: f32) -> bool {
    let label = tl!(tile.label);
    let mut clicked = false;
    ui.allocate_ui_with_layout(egui::vec2(width, TOUCH + 18.0), egui::Layout::top_down(egui::Align::Center), |ui| {
        ui.set_min_width(width);
        clicked |= IconButton::new(IconId::new(tile.icon)).label(label).selected(tile.selected).show(ui).clicked();
        clicked |= ui.add(egui::Label::new(egui::RichText::new(label).size(11.0)).truncate().sense(egui::Sense::click()).selectable(false)).clicked();
    });
    clicked
}

fn run(app: &mut PdfCraftApp, ctx: &egui::Context, action: &Action) {
    match action {
        Action::Mode(mode) => {
            // A second tap on the open mode closes its tools panel, to give the page the screen.
            if app.mode == *mode && app.left_open() && *mode != Mode::Read {
                app.switch_mode(ctx, Mode::Read, false);
            } else {
                app.switch_mode(ctx, *mode, true);
            }
        }
        Action::Command(id) => {
            fire(ctx, CommandRef::from(*id), FireSource::Menu);
        }
        Action::Panels => app.phone.panels_open = !app.phone.panels_open,
        Action::AllTools => {
            let id = if app.all_tools_full { "tools.collapse" } else { "tools.expand" };
            fire(ctx, CommandRef::from(id), FireSource::Menu);
        }
    }
}

/// A full-screen sheet over the page with `title`, a Close button and `rows` in a scroll view.
/// Returns true when Close was tapped or `rows` returned true.
fn sheet(ctx: &egui::Context, id: &str, title: &str, rows: impl FnOnce(&mut egui::Ui) -> bool) -> bool {
    let screen = ctx.content_rect();
    let mut close = false;
    egui::Area::new(egui::Id::unique(("phone-sheet", id))).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        let frame = egui::Frame::window(ui.style()).corner_radius(0.0).inner_margin(egui::Margin::symmetric(12, 8));
        frame.show(ui, |ui| {
            ui.set_min_size(screen.size() - egui::vec2(24.0, 16.0));
            ui.set_max_size(screen.size() - egui::vec2(24.0, 16.0));
            ui.horizontal(|ui| {
                ui.set_min_height(TOUCH + 8.0);
                ui.heading(title);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if IconButton::new(IconId::new("close")).label(tl!("Close")).show(ui).clicked() {
                        close = true;
                    }
                });
            });
            ui.separator();
            egui::ScrollArea::vertical().id_salt(("phone-sheet-list", id)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if rows(ui) {
                    close = true;
                }
            });
        });
    });
    close
}

/// Every desktop menu as one list over the page. A row fires its command and closes the sheet.
fn menu_sheet(app: &mut PdfCraftApp, ctx: &egui::Context) {
    let bar = app.menu_bar(ctx);
    let close = sheet(ctx, "menu", tl!("Menu"), |ui| {
        let mut chosen = false;
        if row(ui, tl!("Find tools and commands"), true, None).clicked() {
            fire(ctx, CommandRef::from("view.palette"), FireSource::Menu);
            chosen = true;
        }
        for menu in &bar.menus {
            egui::CollapsingHeader::new(egui::RichText::new(&menu.title).size(17.0).strong()).id_salt(("phone-menu", &menu.title)).show(ui, |ui| {
                if nodes(ui, ctx, &menu.children, 0) {
                    chosen = true;
                }
            });
        }
        chosen
    });
    if close {
        app.phone.menu_open = false;
    }
}

/// The side panels a phone opens over the page: control-channel name and label.
const SIDE_PANELS: [(&str, &str); 8] = [
    ("comments", "Comments"),
    ("bookmarks", "Bookmarks"),
    ("pages", "Page thumbnails"),
    ("search", "Search"),
    ("fields", "Fields"),
    ("layers", "Layers"),
    ("attachments", "Attachments"),
    ("signatures", "Signatures"),
];

/// The side panels as a list. A row opens its panel beside the page, or closes it when it is open.
fn panels_sheet(app: &mut PdfCraftApp, ctx: &egui::Context) {
    let open = crate::panels::side_panels::state(app)["side_panel"].as_str().map(str::to_lowercase);
    let open = open.filter(|_| app.phone.side_shown);
    let mut chosen = None;
    let close = sheet(ctx, "panels", tl!("Panels"), |ui| {
        for (key, label) in SIDE_PANELS {
            let checked = open.as_deref() == Some(key);
            if row(ui, tl!(label), true, Some(checked)).clicked() {
                chosen = Some(if checked { "none" } else { key });
                return true;
            }
        }
        false
    });
    if let Some(panel) = chosen {
        app.phone.side_shown = panel != "none";
        if let Err(error) = app.set_option(ctx, "panel", panel) {
            app.notify(error);
        }
    }
    if close {
        app.phone.panels_open = false;
    }
}

/// The rows of a menu; true when one was chosen.
fn nodes(ui: &mut egui::Ui, ctx: &egui::Context, children: &[Node], depth: usize) -> bool {
    let mut chosen = false;
    for node in children {
        match node {
            Node::Item(item) => {
                let checked = item.kind.checked();
                if row(ui, &item.label, item.enabled, checked).clicked() {
                    fire(ctx, item.command.clone(), FireSource::Menu);
                    chosen = true;
                }
            }
            Node::Submenu { label, children, enabled, .. } if depth < 4 => {
                ui.add_enabled_ui(*enabled, |ui| {
                    egui::CollapsingHeader::new(egui::RichText::new(label).size(15.0)).id_salt(("phone-submenu", label, depth)).show(ui, |ui| {
                        if nodes(ui, ctx, children, depth + 1) {
                            chosen = true;
                        }
                    });
                });
            }
            Node::Separator => {
                ui.separator();
            }
            _ => {}
        }
    }
    chosen
}

/// A full-width menu row with its check mark.
fn row(ui: &mut egui::Ui, label: &str, enabled: bool, checked: Option<bool>) -> egui::Response {
    let text = match checked {
        Some(true) => format!("✓  {label}"),
        Some(false) => format!("    {label}"),
        None => label.to_owned(),
    };
    let button = egui::Button::new(egui::RichText::new(text).size(15.0)).frame(false).min_size(egui::vec2(ui.available_width(), TOUCH));
    ui.add_enabled(enabled, button)
}
