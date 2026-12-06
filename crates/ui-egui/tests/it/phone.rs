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
