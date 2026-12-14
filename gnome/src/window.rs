//! The window: a libadwaita interface, in the style, colours, fonts and icons of GNOME.
//!
//! It draws what the core of ups-gui gives (`View`): an overview of the UPS, every NUT variable
//! with a search, the preferences, which take effect as they are changed, as GNOME's do, and a
//! dialog about the application. The UPS is read on a thread of its own.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Instant;

use adw::prelude::*;
use futures_util::StreamExt;
use gtk::{gio, glib};
use ups_gui_core::config::{self, Config, IconStyle, APP_ID, LOCAL_HOST};
use ups_gui_core::i18n::{t, tf};
use ups_gui_core::launch::Requests;
use ups_gui_core::nut::Level;
use ups_gui_core::view::{self, View};
use ups_gui_core::{db, AUTHOR, COPYRIGHT, HOMEPAGE, VERSION};

/// The size the window opens at.
const DEFAULT_SIZE: (i32, i32) = (480, 600);

/// How wide the content grows in a wide window.
const CONTENT_WIDTH: i32 = 560;

/// The space around the content.
const MARGIN: i32 = 18;

/// How wide the bars of the charge and of the load are.
const BAR_WIDTH: i32 = 140;

/// The style classes of the state, one per level.
const LEVEL_CLASSES: [&str; 4] = ["success", "warning", "error", "dim-label"];

/// The styles of the tray icon, in the order the preferences list them.
const ICON_STYLES: [(IconStyle, &str); 4] = [
    (IconStyle::Auto, "settings.icon_auto"),
    (IconStyle::Light, "settings.icon_light"),
    (IconStyle::Dark, "settings.icon_dark"),
    (IconStyle::Contrast, "settings.icon_contrast"),
];

/// The variable that names a file for the window to save a picture of itself to.
const SCREENSHOT: &str = "UPS_GUI_SCREENSHOT";

/// The variable that gives the height of the window in that picture, in pixels, to show a long page whole.
const SCREENSHOT_HEIGHT: &str = "UPS_GUI_SCREENSHOT_HEIGHT";

/// How long the window waits, in seconds, before it saves that picture: the first reading is shown by then.
const SCREENSHOT_DELAY: u32 = 3;

/// How many seconds more it tries for, when the desktop has not drawn the window yet.
const SCREENSHOT_TRIES: u32 = 5;

// ---------------------------
//   Ui
// ---------------------------
/// The window and the parts of it that a reading changes.
struct Ui {
    /// The window itself.
    window: adw::ApplicationWindow,
    /// The pages: the overview, and over it the details.
    pages: adw::NavigationView,
    /// What the overview shows: "connecting", "error" or "ok".
    phases: gtk::Stack,
    /// The page of a reading that failed: what is missing.
    failure: adw::StatusPage,
    /// The steps that put it right.
    steps: gtk::ListBox,
    /// The steps that list shows.
    steps_shown: RefCell<Vec<String>>,
    /// Another way out, when there is one.
    aside: gtk::Label,
    /// The failure as upsd, or the network, told it.
    error: gtk::Label,
    /// A warning over the overview: nothing will shut this computer down.
    warning: adw::Banner,
    /// The battery, as an icon of the desktop theme.
    icon: gtk::Image,
    /// The state in words.
    status: gtk::Label,
    /// What stands under the state.
    note: gtk::Label,
    /// The charge of the battery.
    charge: Meter,
    /// The load.
    load: Meter,
    /// The group of the two bars and of the other values.
    values: adw::PreferencesGroup,
    /// The rows of the other values, and the label of each.
    value_rows: RefCell<Vec<(adw::ActionRow, gtk::Label)>>,
    /// The group of the row that opens the details: the advanced interface has it.
    more: adw::PreferencesGroup,
    /// The UPS and its server, and how long ago they were read.
    footer: gtk::Label,
    /// The list of every variable.
    variables: gtk::ListBox,
    /// The rows of that list.
    variable_rows: RefCell<Vec<adw::ActionRow>>,
    /// The model the models table knows the UPS as.
    database: gtk::Label,
    /// What ≈ means, shown when a value has it.
    estimated: gtk::Label,
    /// The page of the blackouts: "none", or the "list" of them.
    history: gtk::Stack,
    /// The list of the blackouts.
    blackouts: gtk::ListBox,
    /// The blackouts that list shows.
    blackouts_shown: RefCell<Vec<(u64, String)>>,
    /// The last good reading.
    last: RefCell<Option<View>>,
    /// Every UPS of the server, as last listed.
    available: RefCell<Vec<String>>,
    /// When the last good reading came.
    updated: Cell<Option<Instant>>,
    /// The settings on disk.
    saved: RefCell<Config>,
    /// Sends changed settings to the reading thread.
    apply: Sender<Config>,
}

// ---------------------------
//   Meter
// ---------------------------
/// A row with a bar and a percentage beside it.
struct Meter {
    /// The row.
    row: adw::ActionRow,
    /// The bar.
    bar: gtk::ProgressBar,
    /// The percentage, and what else there is to say.
    text: gtk::Label,
}

// ---------------------------
//   Meter impl
// ---------------------------
impl Meter {
    /// A meter with no value yet.
    fn new() -> Self {
        let bar = gtk::ProgressBar::builder()
            .valign(gtk::Align::Center)
            .width_request(BAR_WIDTH)
            .build();
        let text = gtk::Label::builder().css_classes(["numeric"]).build();
        let row = adw::ActionRow::builder().use_markup(false).build();
        row.add_suffix(&bar);
        row.add_suffix(&text);
        Self { row, bar, text }
    }

    /// Shows a percentage as a bar, and in words beside it; hides the row for none.
    fn show(&self, title: &str, percent: Option<u8>, text: &str) {
        self.row.set_visible(percent.is_some());
        let Some(percent) = percent else { return };
        self.row.set_title(title);
        self.bar.set_fraction(f64::from(percent) / 100.0);
        self.text.set_label(text);
    }
}

// ---------------------------
//   Small widgets
// ---------------------------
/// The content of a page: scrolled, and no wider than is good to read.
fn scrolled(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder()
        .maximum_size(CONTENT_WIDTH)
        .margin_top(MARGIN)
        .margin_bottom(MARGIN)
        .margin_start(MARGIN)
        .margin_end(MARGIN)
        .child(content)
        .build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&clamp)
        .build()
}

/// A line of small print: it wraps, and starts where the text does.
fn small_print() -> gtk::Label {
    gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .css_classes(["dim-label", "caption"])
        .build()
}

/// A row that is one of the choices of a group: a title, a note, and a radio button before them.
fn choice(title: &str, note: &str, chosen: bool, group: Option<&gtk::CheckButton>) -> (adw::ActionRow, gtk::CheckButton) {
    let button = gtk::CheckButton::builder().valign(gtk::Align::Center).active(chosen).build();
    button.set_group(group);
    let row = adw::ActionRow::builder().title(title).subtitle(note).build();
    row.add_prefix(&button);
    row.set_activatable_widget(Some(&button));
    (row, button)
}

/// A row that picks one of a list of texts.
fn combo(title: &str, texts: &[&str], selected: usize) -> adw::ComboRow {
    adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(texts))
        .selected(u32::try_from(selected).unwrap_or(0))
        .build()
}

/// The battery icons of the desktop theme for a charge and a state, the best first: the one of
/// GNOME for that very charge, then the older names that every icon theme has.
fn battery_icons(view: &View) -> Vec<String> {
    if view.level == Level::Unknown {
        return vec!["battery-missing-symbolic".into(), "battery-missing".into()];
    }
    if view.level == Level::Unprotected {
        return vec!["dialog-warning-symbolic".into(), "dialog-warning".into()];
    }
    let charging = view.charging || (view.charge.is_none() && view.level == Level::Online);
    let charge = view.charge.unwrap_or(if view.level == Level::Online { 100 } else { 10 });
    let tens = (u32::from(charge) + 5) / 10 * 10;
    let exact = match (charging, tens) {
        (true, 100) => "battery-level-100-charged".to_string(),
        (true, _) => format!("battery-level-{tens}-charging"),
        (false, _) => format!("battery-level-{tens}"),
    };
    let rough = match charge {
        90.. => "battery-full",
        50.. => "battery-good",
        20.. => "battery-low",
        5.. => "battery-caution",
        _ => "battery-empty",
    };
    let rough = match (charging, tens) {
        (true, 100) => format!("{rough}-charged"),
        (true, _) => format!("{rough}-charging"),
        (false, _) => rough.to_string(),
    };
    vec![
        format!("{exact}-symbolic"),
        format!("{rough}-symbolic"),
        rough,
        "battery-symbolic".into(),
        "battery".into(),
    ]
}

// ---------------------------
//   Ui: building
// ---------------------------
impl Ui {
    /// Builds the window, with nothing read yet.
    fn new(app: &adw::Application, saved: Config, apply: Sender<Config>) -> Rc<Self> {
        let pages = adw::NavigationView::new();
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(t("app.name"))
            .icon_name(APP_ID)
            .default_width(DEFAULT_SIZE.0)
            .default_height(DEFAULT_SIZE.1)
            .content(&pages)
            .build();

        let ui = Rc::new(Self {
            window,
            pages,
            phases: gtk::Stack::new(),
            failure: adw::StatusPage::builder()
                .icon_name("network-offline-symbolic")
                .title(t("tray.unreachable"))
                // The smaller page: the steps under it are what matters.
                .css_classes(["compact"])
                .build(),
            steps: gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .css_classes(["boxed-list"])
                .build(),
            steps_shown: RefCell::default(),
            aside: gtk::Label::builder().xalign(0.0).wrap(true).build(),
            error: small_print(),
            warning: adw::Banner::new(""),
            icon: gtk::Image::builder().pixel_size(64).build(),
            status: gtk::Label::builder().xalign(0.0).wrap(true).css_classes(["title-1"]).build(),
            note: gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .css_classes(["dim-label"])
                .build(),
            charge: Meter::new(),
            load: Meter::new(),
            values: adw::PreferencesGroup::new(),
            value_rows: RefCell::default(),
            more: adw::PreferencesGroup::new(),
            footer: small_print(),
            variables: gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .css_classes(["boxed-list"])
                .build(),
            variable_rows: RefCell::default(),
            database: small_print(),
            estimated: small_print(),
            history: gtk::Stack::new(),
            blackouts: gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .css_classes(["boxed-list"])
                .build(),
            blackouts_shown: RefCell::default(),
            last: RefCell::default(),
            available: RefCell::default(),
            updated: Cell::default(),
            saved: RefCell::new(saved),
            apply,
        });
        ui.pages.add(&ui.overview_page());
        ui.pages.add(&ui.details_page());
        ui.pages.add(&ui.history_page());
        ui.add_actions(app);
        ui
    }

    /// The overview: the state, the two bars and the other values, or why there are none.
    fn overview_page(self: &Rc<Self>) -> adw::NavigationPage {
        let menu = gio::Menu::new();
        menu.append(Some(t("window.history")), Some("win.history"));
        menu.append(Some(t("window.settings")), Some("win.settings"));
        menu.append(Some(&tf("window.about", &[&t("app.name")])), Some("win.about"));
        let header = adw::HeaderBar::new();
        header.pack_end(
            &gtk::MenuButton::builder()
                .icon_name("open-menu-symbolic")
                .menu_model(&menu)
                .primary(true)
                .build(),
        );

        let connecting = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(MARGIN)
            .valign(gtk::Align::Center)
            .build();
        connecting.append(
            &gtk::Spinner::builder()
                .spinning(true)
                .width_request(32)
                .height_request(32)
                .build(),
        );
        connecting.append(
            &gtk::Label::builder()
                .label(t("tray.connecting"))
                .css_classes(["title-2"])
                .build(),
        );

        let words = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .build();
        words.append(&self.status);
        words.append(&self.note);
        let head = gtk::Box::builder().spacing(MARGIN).build();
        head.append(&self.icon);
        head.append(&words);

        self.values.add(&self.charge.row);
        self.values.add(&self.load.row);

        let details = adw::ActionRow::builder()
            .title(t("window.details"))
            .activatable(true)
            .action_name("win.details")
            .build();
        details.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        self.more.add(&details);

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(MARGIN)
            .build();
        content.append(&head);
        content.append(&self.values);
        content.append(&self.more);
        content.append(&self.footer);

        // A failed reading: under what is missing, the steps that put it right, another way
        // out, the failure as it was told, and the way to the settings.
        let to_settings = gtk::Button::builder()
            .label(t("guide.settings"))
            .action_name("win.settings")
            .halign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        let way_out = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(MARGIN)
            .build();
        way_out.append(&self.steps);
        way_out.append(&self.aside);
        way_out.append(&self.error);
        way_out.append(&to_settings);
        self.failure.set_child(Some(&way_out));

        self.phases.add_named(&connecting, Some("connecting"));
        self.phases.add_named(&self.failure, Some("error"));
        self.phases.add_named(&scrolled(&content), Some("ok"));

        let page = adw::ToolbarView::new();
        page.add_top_bar(&header);
        page.add_top_bar(&self.warning);
        page.set_content(Some(&self.phases));
        adw::NavigationPage::builder()
            .title(t("app.name"))
            .tag("overview")
            .child(&page)
            .build()
    }

    /// The details: every variable of the UPS, with a search by name.
    fn details_page(self: &Rc<Self>) -> adw::NavigationPage {
        let search = gtk::SearchEntry::builder()
            .placeholder_text(t("window.search"))
            .hexpand(true)
            .build();
        let search_bar = adw::Clamp::builder()
            .maximum_size(CONTENT_WIDTH)
            .margin_bottom(6)
            .margin_start(MARGIN)
            .margin_end(MARGIN)
            .child(&search)
            .build();

        // A row is shown when the name of its variable has the words searched for.
        let words = search.clone();
        self.variables.set_filter_func(move |row| {
            let wanted = words.text().to_lowercase();
            // Every row of the list is the row of a variable.
            row.downcast_ref::<adw::ActionRow>()
                .is_some_and(|row| row.title().to_lowercase().contains(wanted.trim()))
        });
        let ui = Rc::clone(self);
        search.connect_search_changed(move |_| ui.variables.invalidate_filter());

        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
        content.append(&self.database);
        content.append(&self.estimated);
        content.append(&self.variables);
        self.estimated.set_label(t("details.estimated"));
        self.variables.set_margin_top(6);

        let page = adw::ToolbarView::new();
        page.add_top_bar(&adw::HeaderBar::new());
        page.add_top_bar(&search_bar);
        page.set_content(Some(&scrolled(&content)));
        adw::NavigationPage::builder()
            .title(t("window.details"))
            .tag("details")
            .child(&page)
            .build()
    }

    /// The history: the blackouts seen, the newest first.
    fn history_page(self: &Rc<Self>) -> adw::NavigationPage {
        let none = adw::StatusPage::builder()
            .icon_name("document-open-recent-symbolic")
            .title(t("history.none"))
            .description(t("history.none_note"))
            .build();
        self.history.add_named(&none, Some("none"));
        self.history.add_named(&scrolled(&self.blackouts), Some("list"));
        self.blackouts.set_valign(gtk::Align::Start);

        let page = adw::ToolbarView::new();
        page.add_top_bar(&adw::HeaderBar::new());
        page.set_content(Some(&self.history));
        adw::NavigationPage::builder()
            .title(t("window.history"))
            .tag("history")
            .child(&page)
            .build()
    }

    /// The actions of the window, which its menu and its keys start.
    fn add_actions(self: &Rc<Self>, app: &adw::Application) {
        let action = |name: &str, run: fn(&Rc<Self>)| {
            let ui = Rc::clone(self);
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(move |_, _| run(&ui));
            self.window.add_action(&action);
        };
        action("details", |ui| ui.open("details"));
        action("history", |ui| ui.open("history"));
        action("settings", |ui| ui.open("settings"));
        action("about", |ui| ui.open("about"));
        app.set_accels_for_action("win.settings", &["<Primary>comma"]);
        app.set_accels_for_action("window.close", &["<Primary>q", "<Primary>w"]);
    }

    /// Opens a page: the details or the history over the overview, the preferences and the dialog about the
    /// application over the window. Any other name is the overview, which is there already.
    fn open(self: &Rc<Self>, page: &str) {
        match page {
            "details" | "history" => {
                if self.pages.visible_page().and_then(|page| page.tag()).as_deref() != Some(page) {
                    self.pages.pop_to_tag("overview");
                    self.pages.push_by_tag(page);
                }
            }
            // One dialog at a time: a second request leaves the one that is open.
            "settings" if self.window.visible_dialog().is_none() => settings(self).present(Some(&self.window)),
            "about" if self.window.visible_dialog().is_none() => about().present(Some(&self.window)),
            _ => {}
        }
    }
}

// ---------------------------
//   Ui: showing
// ---------------------------
impl Ui {
    /// Shows a reading, or why it failed.
    fn show(&self, view: View) {
        self.more.set_visible(view.advanced);
        self.show_history(&view.history);
        self.warning.set_title(&view.warning);
        self.warning.set_revealed(view.error.is_none() && !view.warning.is_empty());
        if let Some(error) = &view.error {
            // The title of a status page is plain text: nothing in it is markup.
            self.failure.set_title(&view.guide.title);
            self.show_steps(&view.guide.steps);
            self.aside.set_label(&view.guide.aside);
            self.aside.set_visible(!view.guide.aside.is_empty());
            self.error.set_label(error);
            self.phases.set_visible_child_name("error");
            return;
        }

        let icons = battery_icons(&view);
        let icons: Vec<&str> = icons.iter().map(String::as_str).collect();
        self.icon.set_from_gicon(&gio::ThemedIcon::from_names(&icons));
        self.status.set_label(&view.status);
        let class = match view.level {
            Level::Online => LEVEL_CLASSES[0],
            Level::OnBattery | Level::Unprotected => LEVEL_CLASSES[1],
            Level::LowBattery => LEVEL_CLASSES[2],
            Level::Unknown => LEVEL_CLASSES[3],
        };
        for other in LEVEL_CLASSES {
            self.status.remove_css_class(other);
        }
        self.status.add_css_class(class);
        self.note.set_label(&view.note);
        self.note.set_visible(!view.note.is_empty());

        let charge = if view.advanced { "value.charge" } else { "easy.charge" };
        self.charge.show(t(charge), view.charge, &view.charge_text);
        self.load.show(t("value.load"), view.load, &view.load_text);
        self.show_values(&view.rows);
        self.show_variables(&view.vars);
        self.database.set_label(&tf("details.database", &[&view.database]));
        self.database.set_visible(!view.database.is_empty());
        self.estimated.set_visible(view.estimated);

        if let Some(available) = &view.available {
            self.available.replace(available.clone());
        }
        self.updated.set(Some(Instant::now()));
        self.last.replace(Some(view));
        self.show_age();
        self.phases.set_visible_child_name("ok");
    }

    /// The values of the overview below the bars. The rows are made again only when the values
    /// there are change; otherwise each keeps its row and takes its new text.
    fn show_values(&self, rows: &[(String, String)]) {
        let mut shown = self.value_rows.borrow_mut();
        let same = shown.len() == rows.len() && shown.iter().zip(rows).all(|((row, _), (name, _))| row.title() == *name);
        if !same {
            for (row, _) in shown.drain(..) {
                self.values.remove(&row);
            }
            for (name, _) in rows {
                let text = gtk::Label::builder().css_classes(["numeric"]).build();
                let row = adw::ActionRow::builder().title(name).use_markup(false).build();
                row.add_suffix(&text);
                self.values.add(&row);
                shown.push((row, text));
            }
        }
        for ((_, label), (_, text)) in shown.iter().zip(rows) {
            label.set_label(text);
        }
    }

    /// The list of every variable, kept the same way: a row per variable, made again only when
    /// the variables there are change, so that the list keeps its place while it is read.
    fn show_variables(&self, vars: &[(String, String)]) {
        let mut shown = self.variable_rows.borrow_mut();
        let same = shown.len() == vars.len() && shown.iter().zip(vars).all(|(row, (key, _))| row.title() == *key);
        if !same {
            for row in shown.drain(..) {
                self.variables.remove(&row);
            }
            for (key, _) in vars {
                // The name above and small, the value below: what GNOME calls a property row.
                let row = adw::ActionRow::builder()
                    .title(key)
                    .use_markup(false)
                    .subtitle_selectable(true)
                    .css_classes(["property"])
                    .build();
                self.variables.append(&row);
                shown.push(row);
            }
        }
        for (row, (_, value)) in shown.iter().zip(vars) {
            row.set_subtitle(value);
        }
    }

    /// The blackouts seen, each with its date as the session writes dates. The list is made
    /// again only when it changes.
    fn show_history(&self, history: &[(u64, String)]) {
        self.history
            .set_visible_child_name(if history.is_empty() { "none" } else { "list" });
        if *self.blackouts_shown.borrow() == history {
            return;
        }
        self.blackouts.remove_all();
        for (start, text) in history {
            let date = i64::try_from(*start)
                .ok()
                .and_then(|secs| glib::DateTime::from_unix_local(secs).ok())
                .and_then(|date| date.format("%c").ok())
                .map(|date| date.to_string())
                .unwrap_or_default();
            let row = adw::ActionRow::builder().title(date).subtitle(text).use_markup(false).build();
            self.blackouts.append(&row);
        }
        self.blackouts_shown.replace(history.to_vec());
    }

    /// Fills the list of the steps that put a failed reading right, when they changed. They are
    /// numbered when there are several, and can be selected, to copy their commands.
    fn show_steps(&self, steps: &[String]) {
        if *self.steps_shown.borrow() == steps {
            return;
        }
        self.steps.remove_all();
        for (at, step) in steps.iter().enumerate() {
            let row = adw::ActionRow::builder()
                .title(step)
                .use_markup(false)
                .title_selectable(true)
                .build();
            if steps.len() > 1 {
                let number = gtk::Label::builder()
                    .label((at + 1).to_string())
                    .css_classes(["dim-label", "numeric"])
                    .build();
                row.add_prefix(&number);
            }
            self.steps.append(&row);
        }
        self.steps_shown.replace(steps.to_vec());
    }

    /// The line at the foot of the overview: the UPS, its server, and how long ago they were
    /// read. The advanced interface has it.
    fn show_age(&self) {
        let last = self.last.borrow();
        let (Some(view), Some(updated)) = (last.as_ref(), self.updated.get()) else {
            return;
        };
        self.footer.set_visible(view.advanced);
        let (name, host) = view.source.split_once('@').unwrap_or((&view.source, ""));
        let age = updated.elapsed().as_secs();
        if age < 2 {
            self.footer.set_label(&tf("window.updated_now", &[&name, &host]));
        } else {
            self.footer.set_label(&tf("window.updated_ago", &[&name, &host, &age]));
        }
    }

    /// Changes the settings, saves them and hands them to the reading thread, which reads again
    /// at once. A failure is told in the dialog the change came from.
    fn change(&self, dialog: &adw::PreferencesDialog, edit: impl FnOnce(&mut Config)) {
        let mut cfg = self.saved.borrow().clone();
        edit(&mut cfg);
        let cfg = cfg.checked();
        if cfg == *self.saved.borrow() {
            return;
        }
        match cfg.save() {
            Ok(()) => {
                let _ = self.apply.send(cfg.clone());
                self.saved.replace(cfg);
            }
            Err(e) => dialog.add_toast(adw::Toast::new(&tf("settings.save_failed", &[&e]))),
        }
    }
}

// ---------------------------
//   settings
// ---------------------------
/// The preferences. Each takes effect as it is changed, as the preferences of GNOME do; the
/// easy interface shows the few that matter, the advanced one all of them.
fn settings(ui: &Rc<Ui>) -> adw::PreferencesDialog {
    let saved = ui.saved.borrow().clone();
    let dialog = adw::PreferencesDialog::builder().title(t("window.settings")).build();
    let page = adw::PreferencesPage::new();
    dialog.add(&page);
    // What only the advanced interface shows.
    let mut advanced_only: Vec<gtk::Widget> = Vec::new();

    // The interface: easy or advanced.
    let interface = adw::PreferencesGroup::builder().title(t("settings.interface")).build();
    let (easy_row, easy) = choice(t("settings.easy"), t("settings.easy_note"), !saved.advanced, None);
    let (advanced_row, advanced) = choice(
        t("settings.advanced"),
        t("settings.advanced_note"),
        saved.advanced,
        Some(&easy),
    );
    interface.add(&easy_row);
    interface.add(&advanced_row);
    page.add(&interface);

    // The mode: NUT on this computer, or on a server of the network.
    let mode = adw::PreferencesGroup::builder().title(t("settings.mode")).build();
    let remote = !saved.is_local();
    let (standalone_row, standalone) = choice(t("settings.standalone"), t("settings.standalone_note"), !remote, None);
    let (client_row, client) = choice(t("settings.client"), t("settings.client_note"), remote, Some(&standalone));
    let server = adw::EntryRow::builder()
        .title(t("settings.server"))
        .text(if remote { saved.host.as_str() } else { "" })
        .show_apply_button(true)
        .sensitive(remote)
        .build();
    let port = adw::SpinRow::with_range(1.0, 65535.0, 1.0);
    port.set_title(t("settings.port"));
    port.set_value(f64::from(saved.port));
    let upses: Vec<String> = {
        let mut names = ui.available.borrow().clone();
        if !saved.ups.is_empty() && !names.contains(&saved.ups) {
            names.push(saved.ups.clone());
        }
        names
    };
    let ups_texts: Vec<&str> = std::iter::once(t("settings.first"))
        .chain(upses.iter().map(String::as_str))
        .collect();
    let ups = combo(
        t("settings.ups"),
        &ups_texts,
        upses.iter().position(|name| *name == saved.ups).map_or(0, |at| at + 1),
    );
    mode.add(&standalone_row);
    mode.add(&client_row);
    mode.add(&server);
    mode.add(&port);
    mode.add(&ups);
    page.add(&mode);
    advanced_only.push(port.clone().upcast());
    advanced_only.push(ups.clone().upcast());

    // The model: the one the models table tells, or one picked from it. The list can be searched.
    let (auto_model, candidates) = ui
        .last
        .borrow()
        .as_ref()
        .map_or_else(Default::default, |view| (view.auto_model.clone(), view.candidates.clone()));
    let models: Vec<String> = {
        let mut names: Vec<String> = Vec::new();
        for name in std::iter::once(saved.model.clone()).chain(candidates).chain(db::names()) {
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        names
    };
    let auto_text = if auto_model.is_empty() {
        t("settings.model_auto").to_string()
    } else {
        tf("settings.model_auto_found", &[&auto_model])
    };
    let model_texts: Vec<&str> = std::iter::once(auto_text.as_str())
        .chain(models.iter().map(String::as_str))
        .collect();
    let model = combo(t("settings.model"), &model_texts, usize::from(!saved.model.is_empty()));
    model.set_expression(Some(gtk::PropertyExpression::new(
        gtk::StringObject::static_type(),
        gtk::Expression::NONE,
        "string",
    )));
    model.set_enable_search(true);
    let model_group = adw::PreferencesGroup::new();
    model_group.add(&model);
    page.add(&model_group);
    advanced_only.push(model_group.clone().upcast());

    // The readings and the tray icon.
    let interval = adw::SpinRow::with_range(1.0, 300.0, 1.0);
    interval.set_title(t("settings.interval"));
    interval.set_subtitle(t("settings.interval_unit"));
    interval.set_value(saved.interval.clamp(1, 300) as f64);
    let icon_texts: Vec<&str> = ICON_STYLES.iter().map(|(_, text)| t(text)).collect();
    let icon = combo(
        t("settings.icon"),
        &icon_texts,
        ICON_STYLES.iter().position(|(style, _)| *style == saved.icon).unwrap_or(0),
    );
    let notify = adw::SwitchRow::builder()
        .title(t("settings.notify"))
        .active(saved.notify)
        .build();
    let warn_runtime = adw::SpinRow::with_range(0.0, f64::from(config::MAX_WARN_RUNTIME), 1.0);
    warn_runtime.set_title(t("settings.warn_runtime"));
    warn_runtime.set_subtitle(t("settings.warn_runtime_unit"));
    warn_runtime.set_value(f64::from(saved.warn_runtime.min(config::MAX_WARN_RUNTIME)));
    warn_runtime.set_sensitive(saved.notify);
    let autostart = adw::SwitchRow::builder()
        .title(t("settings.autostart"))
        .active(config::autostart_enabled())
        .build();
    let general = adw::PreferencesGroup::new();
    general.add(&interval);
    general.add(&icon);
    general.add(&notify);
    general.add(&warn_runtime);
    general.add(&autostart);
    page.add(&general);
    advanced_only.push(interval.clone().upcast());
    advanced_only.push(icon.clone().upcast());
    advanced_only.push(warn_runtime.clone().upcast());

    for widget in &advanced_only {
        widget.set_visible(saved.advanced);
    }

    // From here on a change is the user's: each handler saves what it stands for.
    let on = {
        let (ui, dialog) = (Rc::clone(ui), dialog.clone());
        move |edit: &dyn Fn(&mut Config)| ui.change(&dialog, edit)
    };
    let on = Rc::new(on);

    let change = Rc::clone(&on);
    advanced.connect_toggled(move |button| {
        let advanced = button.is_active();
        for widget in &advanced_only {
            widget.set_visible(advanced);
        }
        change(&|cfg| cfg.advanced = advanced);
    });

    let (change, entry) = (Rc::clone(&on), server.clone());
    client.connect_toggled(move |button| {
        let remote = button.is_active();
        entry.set_sensitive(remote);
        let host = entry.text().trim().to_string();
        if !remote {
            change(&|cfg| cfg.host = LOCAL_HOST.to_string());
        } else if host.is_empty() {
            // The mode follows the server: there is nothing to save until one is named.
            entry.grab_focus();
        } else {
            change(&|cfg| cfg.host.clone_from(&host));
        }
    });
    let change = Rc::clone(&on);
    server.connect_apply(move |entry| {
        let host = entry.text().trim().to_string();
        if !host.is_empty() {
            change(&|cfg| cfg.host.clone_from(&host));
        }
    });
    let change = Rc::clone(&on);
    port.connect_value_notify(move |row| {
        let port = row.value().round().clamp(1.0, 65535.0) as u16;
        change(&|cfg| cfg.port = port);
    });
    let change = Rc::clone(&on);
    ups.connect_selected_notify(move |row| {
        let chosen = (row.selected() as usize)
            .checked_sub(1)
            .and_then(|at| upses.get(at))
            .cloned()
            .unwrap_or_default();
        change(&|cfg| cfg.ups.clone_from(&chosen));
    });
    let change = Rc::clone(&on);
    model.connect_selected_notify(move |row| {
        let chosen = (row.selected() as usize)
            .checked_sub(1)
            .and_then(|at| models.get(at))
            .cloned()
            .unwrap_or_default();
        change(&|cfg| cfg.model.clone_from(&chosen));
    });
    let change = Rc::clone(&on);
    interval.connect_value_notify(move |row| {
        let seconds = row.value().round().clamp(1.0, 300.0) as u64;
        change(&|cfg| cfg.interval = seconds);
    });
    let change = Rc::clone(&on);
    icon.connect_selected_notify(move |row| {
        let style = ICON_STYLES
            .get(row.selected() as usize)
            .map_or(IconStyle::Auto, |(style, _)| *style);
        change(&|cfg| cfg.icon = style);
    });
    let change = Rc::clone(&on);
    let warning = warn_runtime.clone();
    notify.connect_active_notify(move |row| {
        let notify = row.is_active();
        warning.set_sensitive(notify);
        change(&|cfg| cfg.notify = notify);
    });
    let change = Rc::clone(&on);
    warn_runtime.connect_value_notify(move |row| {
        let minutes = row.value().round().clamp(0.0, f64::from(config::MAX_WARN_RUNTIME)) as u32;
        change(&|cfg| cfg.warn_runtime = minutes);
    });
    let toasts = dialog.clone();
    autostart.connect_active_notify(move |row| {
        if let Err(e) = config::set_autostart(row.is_active()) {
            toasts.add_toast(adw::Toast::new(&tf("settings.save_failed", &[&e])));
        }
    });
    dialog
}

// ---------------------------
//   about
// ---------------------------
/// The dialog about the application, GNOME's own.
fn about() -> adw::AboutDialog {
    let dialog = adw::AboutDialog::builder()
        .application_name(t("app.name"))
        .application_icon(APP_ID)
        .version(VERSION)
        .comments(t("about.description"))
        .developer_name(AUTHOR)
        .developers([AUTHOR])
        .copyright(COPYRIGHT)
        .license_type(gtk::License::Gpl30)
        .website(HOMEPAGE)
        .issue_url(format!("{HOMEPAGE}/issues"))
        .build();
    dialog.add_acknowledgement_section(Some(t("about.nut")), &["Network UPS Tools https://networkupstools.org"]);
    dialog.add_acknowledgement_section(Some(t("about.tux")), &["Larry Ewing"]);
    dialog
}

// ---------------------------
//   screenshot
// ---------------------------
/// Saves a picture of the window to a file, as it is drawn now. For the screenshots of the
/// documentation, and to check a change with no one at the screen.
fn screenshot(window: &adw::ApplicationWindow, file: &str) -> Result<(), String> {
    let (width, height) = (f64::from(window.width()), f64::from(window.height()));
    let snapshot = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(window)).snapshot(&snapshot, width, height);
    let node = snapshot.to_node().ok_or("the window has nothing drawn")?;
    let renderer = window.renderer().ok_or("the window is not on a display")?;
    renderer
        .render_texture(&node, None)
        .save_to_png(file)
        .map_err(|e| e.to_string())
}

// ---------------------------
//   activate
// ---------------------------
/// Builds the window, starts the reading thread and opens the page asked for. The requests of
/// later starts bring the window forward.
fn activate(app: &adw::Application, page: &str, requests: Option<Requests>) {
    let saved = Config::load();
    let (apply, changes) = mpsc::channel::<Config>();
    let ui = Ui::new(app, saved.clone(), apply);
    ui.more.set_visible(saved.advanced);
    ui.phases.set_visible_child_name("connecting");

    // The readings cross from their thread to this one, which alone may touch the interface.
    let (readings, mut shown) = futures_channel::mpsc::unbounded::<View>();
    thread::spawn(move || {
        // The window is gone when no one takes the reading any more.
        view::watch(saved, &changes, |view| readings.unbounded_send(view).is_ok());
    });
    let showing = Rc::clone(&ui);
    glib::spawn_future_local(async move {
        while let Some(view) = shown.next().await {
            showing.show(view);
        }
    });

    // A later start of ups-gui: the window comes forward, where the desktop lets a window do so
    // by itself, or asks for attention, and opens the page asked for.
    if let Some(requests) = requests {
        let (asked, mut pages) = futures_channel::mpsc::unbounded::<String>();
        requests.serve(move |page| {
            let _ = asked.unbounded_send(page);
        });
        let coming = Rc::clone(&ui);
        glib::spawn_future_local(async move {
            while let Some(page) = pages.next().await {
                coming.window.present();
                coming.open(&page);
            }
        });
    }

    // Counts the seconds since the last reading, for the line at the foot of the overview.
    let ageing = Rc::clone(&ui);
    glib::timeout_add_seconds_local(1, move || {
        ageing.show_age();
        glib::ControlFlow::Continue
    });

    ui.window.present();
    ui.open(page);

    if let Some(file) = std::env::var(SCREENSHOT).ok().filter(|file| !file.is_empty()) {
        let window = ui.window.clone();
        let height = std::env::var(SCREENSHOT_HEIGHT)
            .ok()
            .and_then(|height| height.parse::<i32>().ok());
        if let Some(height) = height.filter(|height| *height > 0) {
            window.set_default_size(window.default_width(), height);
        }
        let tries = Cell::new(0);
        glib::timeout_add_seconds_local(1, move || {
            tries.set(tries.get() + 1);
            if tries.get() < SCREENSHOT_DELAY {
                return glib::ControlFlow::Continue;
            }
            if let Err(e) = screenshot(&window, &file) {
                // A desktop draws no window while its screen is locked: it may yet.
                if tries.get() < SCREENSHOT_DELAY + SCREENSHOT_TRIES {
                    return glib::ControlFlow::Continue;
                }
                eprintln!("ups-gui-gnome: {e}");
            }
            // Not a close of the window: a dialog open over it would keep it.
            if let Some(app) = window.application() {
                app.quit();
            }
            glib::ControlFlow::Break
        });
    }
}

// ---------------------------
//   run
// ---------------------------
/// Shows the window, on the page named (empty for the overview), until it is closed.
pub fn run(page: &str, requests: Option<Requests>) -> Result<(), String> {
    glib::set_application_name(t("app.name"));
    // One window per session is kept by the lock every window of ups-gui shares: GTK need not
    // keep its own count, which would not see the window of another toolkit.
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let page = page.to_string();
    // GTK may activate more than once; the requests are for the first window.
    let requests = RefCell::new(requests);
    app.connect_activate(move |app| activate(app, &page, requests.take()));
    // The command line was read already: GTK gets none of it.
    let code = app.run_with_args::<&str>(&[]);
    if code == glib::ExitCode::SUCCESS {
        Ok(())
    } else {
        Err("the window did not open: it needs GTK 4 and libadwaita 1.5 or later".into())
    }
}
