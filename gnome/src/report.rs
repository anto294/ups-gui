//! The page of the report for an issue: what it says, to be read first, and the button that saves
//! it and opens the page where a problem is told.

use adw::prelude::*;
use gtk::{gio, glib};
use ups_gui_core::i18n::{t, tf};
use ups_gui_core::report;

use crate::window::{Voice, MARGIN};

/// How far the text of the report is from its border.
const INSET: i32 = 12;

// ---------------------------
//   page
// ---------------------------
/// The page, which writes the report as soon as it is made.
pub fn page() -> adw::NavigationPage {
    let note = gtk::Label::builder().label(t("report.note")).wrap(true).xalign(0.0).build();
    let text = gtk::TextView::builder()
        .editable(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        // The key goes on to the button: there is nothing to write here.
        .accepts_tab(false)
        .top_margin(INSET)
        .bottom_margin(INSET)
        .left_margin(INSET)
        .right_margin(INSET)
        .build();
    text.update_property(&[gtk::accessible::Property::Label(t("report.text"))]);
    text.buffer().set_text(t("report.writing"));
    let framed = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .has_frame(true)
        .child(&text)
        .build();
    let told = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .selectable(true)
        .visible(false)
        .css_classes(["heading"])
        .accessible_role(gtk::AccessibleRole::Status)
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(MARGIN)
        .margin_top(MARGIN)
        .margin_bottom(MARGIN)
        .margin_start(MARGIN)
        .margin_end(MARGIN)
        .build();
    content.append(&note);
    content.append(&framed);
    content.append(&told);

    let save = gtk::Button::builder()
        .label(t("report.save"))
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build();
    let buttons = gtk::ActionBar::new();
    buttons.pack_end(&save);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&content));
    view.add_bottom_bar(&buttons);

    let (buffer, voice) = (text.buffer(), Voice::default());
    save.connect_clicked(move |button| {
        let (start, end) = buffer.bounds();
        let line = match report::save(&buffer.text(&start, &end, false)) {
            Ok(path) => {
                let window = button.root().and_downcast::<gtk::Window>();
                gtk::UriLauncher::new(&report::issue_page()).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
                tf("report.saved", &[&path.display()])
            }
            Err(e) => tf("report.not_saved", &[&e]),
        };
        told.set_label(&line);
        told.set_visible(true);
        voice.say(&told, &[&line]);
    });

    // The UPS and the system are asked on another thread: they may take seconds.
    let buffer = text.buffer();
    glib::spawn_future_local(async move {
        if let Ok(report) = gio::spawn_blocking(report::text).await {
            buffer.set_text(&report);
            save.set_sensitive(true);
        }
    });

    adw::NavigationPage::builder()
        .title(t("report.title"))
        .tag("report")
        .child(&view)
        .build()
}
