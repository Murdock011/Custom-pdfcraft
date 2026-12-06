//! Custom PdfCraft Android: the phone layout takes finger taps. A tap on the top bar's menu button
//! opens the menu sheet, and a tap on the bottom bar's All tools opens the All tools view.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use pdfcraft_ui_egui::PdfCraftApp;

use crate::support::input::touch_tap;

/// The app on a phone-sized window with the phone layout on.
fn phone() -> Harness<'static, PdfCraftApp> {
    let mut h = Harness::builder().with_size(egui::vec2(411.0, 886.0)).build_eframe(|cc| {
        crate::support::install_runtime(&cc.egui_ctx);
        let mut app = crate::control::new_app();
        app.set_option(&egui::Context::default(), "language", "en").unwrap();
        app.set_phone_layout(true);
        app
    });
    for _ in 0..10 {
        h.run_steps(2);
    }
    h
}

#[test]
fn a_tap_on_the_menu_button_opens_the_menu_sheet() {
    let mut h = phone();
    assert!(!h.state().phone_menu_open());
    let at = h.get_by_label("Menu").rect().center();
    touch_tap(&mut h, at);
    assert!(h.state().phone_menu_open(), "a tap on the menu button opens the menu sheet");
}

#[test]
fn a_tap_on_all_tools_opens_the_all_tools_view() {
    let mut h = phone();
    // The tile's icon button; its caption under it takes the same tap.
    let at = h.query_all_by_label("All tools").next().expect("the bottom bar has All tools").rect().center();
    touch_tap(&mut h, at);
    assert!(h.state().all_tools_full, "a tap on All tools opens the All tools view");
}

/// One page, 300×200, with a line of 14 pt text at x 20, y 150.
const TEXT_PDF: &[u8] = b"%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >> endobj
4 0 obj << /Length 55 >> stream
BT /F1 14 Tf 20 150 Td (The quick brown fox) Tj ET
endstream endobj
5 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> endobj
trailer << /Root 1 0 R >>
%%EOF";

/// The phone layout with `TEXT_PDF` open.
fn phone_with_document() -> Harness<'static, PdfCraftApp> {
    let mut h = Harness::builder().with_size(egui::vec2(411.0, 886.0)).build_eframe(|cc| {
        crate::support::install_runtime(&cc.egui_ctx);
        let mut app = crate::control::new_app();
        app.set_option(&egui::Context::default(), "language", "en").unwrap();
        app.set_phone_layout(true);
        app.open_bytes(&egui::Context::default(), "text.pdf", None, TEXT_PDF.to_vec()).expect("opens");
        app
    });
    h.run_steps(4);
    crate::support::settle(&mut h);
    h
}

/// A one-finger drag from `from` to `to`: the touch starts, moves in four steps and ends.
fn touch_drag(h: &mut Harness<'static, PdfCraftApp>, from: egui::Pos2, to: egui::Pos2) {
    use egui::{Event, PointerButton, TouchDeviceId, TouchId, TouchPhase};
    let touch = |phase, pos| Event::Touch { device_id: TouchDeviceId(1), id: TouchId(0), phase, pos, force: None };
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    crate::support::input::one_frame(h, [touch(TouchPhase::Start, from), Event::PointerMoved(from), button(from, true)]);
    h.run_steps(1);
    for k in 1..=4 {
        let p = from + (to - from) * (k as f32 / 4.0);
        crate::support::input::one_frame(h, [touch(TouchPhase::Move, p), Event::PointerMoved(p)]);
    }
    crate::support::input::one_frame(h, [touch(TouchPhase::End, to), button(to, false), Event::PointerGone]);
    h.run_steps(3);
}

fn annotations(h: &Harness<'static, PdfCraftApp>) -> Vec<String> {
    let s = h.state();
    s.session.get(s.views[0].id).unwrap().info.annotations.iter().map(|a| a.subtype.clone()).collect()
}

fn tap_tile(h: &mut Harness<'static, PdfCraftApp>, label: &str) {
    let at = h.query_all_by_label(label).next().unwrap_or_else(|| panic!("the bottom bar has {label}")).rect().center();
    touch_tap(h, at);
}

#[test]
fn a_finger_drag_with_highlight_highlights_the_text() {
    let mut h = phone_with_document();
    tap_tile(&mut h, "Highlight");
    let (a, b) = {
        let v = &h.state().views[0];
        (v.glyph_screen_pos(0, 4).expect("text layer"), v.glyph_screen_pos(0, 14).expect("glyph"))
    };
    touch_drag(&mut h, a, b);
    assert_eq!(annotations(&h), ["Highlight"], "a drag over text with Highlight on highlights it");
}

#[test]
fn a_finger_drag_with_draw_draws_ink() {
    let mut h = phone_with_document();
    tap_tile(&mut h, "Draw");
    let a = h.state().views[0].glyph_screen_pos(0, 2).expect("text layer");
    touch_drag(&mut h, a + egui::vec2(0.0, 20.0), a + egui::vec2(60.0, 40.0));
    assert_eq!(annotations(&h), ["Ink"], "a drag with Draw on draws an ink line");
}

#[test]
fn a_tap_with_note_opens_the_note_composer() {
    let mut h = phone_with_document();
    tap_tile(&mut h, "Note");
    let a = h.state().views[0].glyph_screen_pos(0, 2).expect("text layer");
    touch_tap(&mut h, a + egui::vec2(40.0, 40.0));
    assert!(h.state().views[0].session.comments.composer.is_some(), "a tap with Note on opens the note's composer");
}

#[test]
fn every_bottom_bar_tile_is_on_the_screen() {
    let h = phone_with_document();
    let screen = h.ctx.content_rect();
    for label in ["Read", "Highlight", "Draw", "Text", "Panels", "Pages", "Save"] {
        let tile = h.query_all_by_label(label).next().unwrap_or_else(|| panic!("the bottom bar has {label}")).rect();
        assert!(screen.contains_rect(tile), "{label} is on the screen ({tile:?} in {screen:?})");
    }
}

#[test]
fn a_tap_with_text_opens_the_text_box_composer() {
    let mut h = phone_with_document();
    tap_tile(&mut h, "Text");
    let a = h.state().views[0].glyph_screen_pos(0, 2).expect("text layer");
    touch_tap(&mut h, a + egui::vec2(20.0, 40.0));
    assert!(h.state().views[0].session.comments.composer.is_some(), "a tap with Text on opens the text box's composer");
}
