//! The window: a libadwaita interface, in the style, colours, fonts and icons of GNOME.
//!
//! It draws what the core of ups-gui gives (`View`): an overview of the UPS, every NUT variable
//! with a search, the preferences, which take effect as they are changed, as GNOME's do, and a
//! dialog about the application. The UPS is read on a thread of its own.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use futures_util::StreamExt;
use gtk::{gio, glib};
use ups_gui_core::config::{self, Config, IconStyle, ShutdownAction, ShutdownWhen, APP_ID, LOCAL_HOST};
use ups_gui_core::i18n::{spoken, t, tf};
use ups_gui_core::launch::{self, Requests};
use ups_gui_core::nut::Level;
use ups_gui_core::samples::{self, Chart, Measure};
use ups_gui_core::setup;
use ups_gui_core::shutdown::{self, NutLimit};
use ups_gui_core::upsmon;
use ups_gui_core::view::{self, View};
use ups_gui_core::{db, AUTHOR, COPYRIGHT, HOMEPAGE, VERSION};

use crate::report;
use crate::setup::{News, Wizard};

/// The size the window opens at.
const DEFAULT_SIZE: (i32, i32) = (480, 600);

/// How wide the content grows in a wide window.
const CONTENT_WIDTH: i32 = 560;

/// The space around the content.
pub const MARGIN: i32 = 18;

/// How wide the bars of the charge and of the load are.
const BAR_WIDTH: i32 = 140;

/// The minutes the graphs can go back; they open on the first.
const RANGES: [u32; 3] = [60, 360, 1440];

/// How tall the plot of a graph is.
const PLOT_HEIGHT: i32 = 120;

/// The room left above and below the axis of a plot, for the line and the mark of the pointer.
const PLOT_EDGE: f64 = 6.0;

/// Seconds between two readings of the graphs, while their page is shown.
const GRAPHS_EVERY: u32 = 15;

/// The style classes of the state, one per level.
const LEVEL_CLASSES: [&str; 4] = ["success", "warning", "error", "dim-label"];

/// The styles of the tray icon, in the order the preferences list them.
const ICON_STYLES: [(IconStyle, &str); 5] = [
    (IconStyle::Auto, "settings.icon_auto"),
    (IconStyle::Minimal, "settings.icon_minimal"),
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
pub struct Ui {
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
    /// The button of the guided setup, where that is the way out.
    to_setup: gtk::Button,
    /// The button of the repair of NUT, where that is a way out.
    to_repair: gtk::Button,
    /// The guided setup, while it is open.
    wizard: RefCell<Option<Rc<Wizard>>>,
    /// Whether the first reading came.
    greeted: Cell<bool>,
    /// A warning over the overview: nothing will shut this computer down. Not a banner, which cuts a text
    /// after three lines: this one says at its end what to do.
    warning: adw::PreferencesGroup,
    /// Its text.
    warning_text: adw::ActionRow,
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
    /// Over that list, that the UPS answers no more and the values are old.
    old: adw::Banner,
    /// The model the models table knows the UPS as.
    database: gtk::Label,
    /// What ≈ means, shown when a value has it.
    estimated: gtk::Label,
    /// The page of the blackouts: "none", or the "list" of them.
    history: gtk::Stack,
    /// What they tell of the battery.
    health: gtk::Label,
    /// The list of the blackouts.
    blackouts: gtk::ListBox,
    /// The blackouts that list shows.
    blackouts_shown: RefCell<Vec<(u64, String)>>,
    /// The graphs, one per measure.
    graphs: Vec<Graph>,
    /// What stands in their place when none has anything to draw.
    no_graphs: adw::StatusPage,
    /// The minutes the graphs go back.
    range: Cell<u32>,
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
        unspoken(&bar);
        Self { row, bar, text }
    }

    /// Shows a percentage as a bar, and in words beside it; hides the row for none.
    fn show(&self, title: &str, percent: Option<u8>, text: &str) {
        self.row.set_visible(percent.is_some());
        let Some(percent) = percent else { return };
        self.row.set_title(title);
        self.bar.set_fraction(f64::from(percent) / 100.0);
        self.text.set_label(text);
        describe(&self.row, text);
    }
}

// ---------------------------
//   Graph
// ---------------------------
/// What marks a reading of a graph, its time and its value, or none.
type Mark = Rc<dyn Fn(Option<(u64, f64)>)>;

/// One graph: a measure over time, its axis at the left, the times under it, and beside its
/// title the last value, or the one under the pointer with its time.
struct Graph {
    /// What it is of.
    measure: Measure,
    /// The whole of it: hidden when there is nothing to draw.
    whole: gtk::Box,
    /// The two ends of the axis, in words.
    ends: (gtk::Label, gtk::Label),
    /// The times under the plot.
    times: gtk::Box,
    /// What the plot draws.
    chart: Rc<RefCell<Chart>>,
    /// The plot.
    plot: gtk::DrawingArea,
    /// The reading marked: the one under the pointer, or the one the arrows chose.
    pointed: Rc<Cell<Option<(u64, f64)>>>,
    /// Marks a reading of the plot, or none, and tells it in words.
    mark: Mark,
}

// ---------------------------
//   Graph impl
// ---------------------------
impl Graph {
    /// The graph of a measure, with nothing in it yet.
    fn new(measure: Measure) -> Self {
        let title = gtk::Label::builder()
            .label(measure.title())
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["heading"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        let readout = gtk::Label::builder().css_classes(["numeric"]).build();
        let head = gtk::Box::builder().spacing(6).build();
        head.append(&title);
        head.append(&readout);

        let end = |valign: gtk::Align| {
            gtk::Label::builder()
                .xalign(1.0)
                .valign(valign)
                .vexpand(true)
                .css_classes(["dim-label", "caption", "numeric"])
                // A screen reader has the plot told in words: its axis and its times are noise.
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build()
        };
        let ends = (end(gtk::Align::Start), end(gtk::Align::End));
        let axis = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        axis.append(&ends.0);
        axis.append(&ends.1);
        // The accent colour of the desktop is the colour of this widget, and of its line.
        let plot = gtk::DrawingArea::builder()
            .content_height(PLOT_HEIGHT)
            .hexpand(true)
            .css_classes(["accent"])
            .focusable(true)
            .accessible_role(gtk::AccessibleRole::Img)
            .build();
        plot.update_property(&[gtk::accessible::Property::Label(measure.title())]);
        let body = gtk::Box::builder().spacing(6).build();
        body.append(&axis);
        body.append(&plot);

        // The times start where the plot does: under the axis there is a blank as wide.
        let blank = gtk::Box::builder().build();
        let beside = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        beside.add_widget(&axis);
        beside.add_widget(&blank);
        let times = gtk::Box::builder().homogeneous(true).hexpand(true).build();
        let foot = gtk::Box::builder().spacing(6).build();
        foot.append(&blank);
        foot.append(&times);

        let whole = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
        whole.append(&head);
        whole.append(&body);
        whole.append(&foot);

        let chart: Rc<RefCell<Chart>> = Rc::default();
        let pointed: Rc<Cell<Option<(u64, f64)>>> = Rc::default();
        let (drawn, marked) = (Rc::clone(&chart), Rc::clone(&pointed));
        plot.set_draw_func(move |plot, cr, width, height| {
            draw_chart(plot, cr, (f64::from(width), f64::from(height)), &drawn.borrow(), marked.get());
        });

        // Marks a reading, and tells it beside the title; none tells the last one.
        let mark: Mark = {
            let (read, marked, words, area) = (Rc::clone(&chart), Rc::clone(&pointed), readout.clone(), plot.clone());
            Rc::new(move |reading| {
                marked.set(reading);
                words.set_label(&readout_text(measure, &read.borrow(), reading));
                area.queue_draw();
            })
        };

        // The pointer over the plot picks the reading nearest to it.
        let motion = gtk::EventControllerMotion::new();
        let (read, area, pick) = (Rc::clone(&chart), plot.clone(), Rc::clone(&mark));
        motion.connect_motion(move |_, x, _| {
            let reading = read.borrow().nearest(x / f64::from(area.width().max(1)));
            pick(reading);
        });
        let unpick = Rc::clone(&mark);
        motion.connect_leave(move |_| unpick(None));
        plot.add_controller(motion);

        // So do the arrows, reading by reading, once the plot has the keyboard; a screen reader
        // tells each one.
        let keys = gtk::EventControllerKey::new();
        let (read, marked, pick, area) = (Rc::clone(&chart), Rc::clone(&pointed), Rc::clone(&mark), plot.clone());
        keys.connect_key_pressed(move |_, key, _, _| {
            let places = match key {
                gtk::gdk::Key::Left => -1,
                gtk::gdk::Key::Right => 1,
                gtk::gdk::Key::Home => isize::MIN,
                gtk::gdk::Key::End => isize::MAX,
                _ => return glib::Propagation::Proceed,
            };
            let reading = read.borrow().step(marked.get().map(|(time, _)| time), places);
            pick(reading);
            describe(&area, &readout_text(measure, &read.borrow(), reading));
            glib::Propagation::Stop
        });
        plot.add_controller(keys);
        // The mark on the last reading shows that the plot has the keyboard.
        let focus = gtk::EventControllerFocus::new();
        let (read, pick) = (Rc::clone(&chart), Rc::clone(&mark));
        focus.connect_enter(move |_| {
            let reading = read.borrow().step(None, 0);
            pick(reading);
        });
        let (read, unpick, area) = (Rc::clone(&chart), Rc::clone(&mark), plot.clone());
        focus.connect_leave(move |_| {
            unpick(None);
            describe(&area, &summary_text(measure, &read.borrow()));
        });
        plot.add_controller(focus);

        Self {
            measure,
            whole,
            ends,
            times,
            chart,
            plot,
            pointed,
            mark,
        }
    }

    /// Shows a chart, with those labels of time under it.
    fn show(&self, chart: Chart, times: &[String]) {
        self.whole.set_visible(!chart.is_empty());
        self.ends.0.set_label(&self.measure.end_label(chart.high));
        self.ends.1.set_label(&self.measure.end_label(chart.low));
        // The arrows keep their place on the graph while it is drawn again.
        let kept = self.pointed.get().filter(|_| self.plot.has_focus());
        let kept = kept.and_then(|(time, _)| chart.step(Some(time), 0));
        if kept.is_none() {
            describe(&self.plot, &summary_text(self.measure, &chart));
        }
        self.chart.replace(chart);
        (self.mark)(kept);

        // Each label starts at its place along the plot; the last, now, ends at the end of it.
        while let Some(label) = self.times.first_child() {
            self.times.remove(&label);
        }
        let label = |text: &str| {
            gtk::Label::builder()
                .label(text)
                .xalign(0.0)
                .css_classes(["dim-label", "caption", "numeric"])
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build()
        };
        let Some((now, before)) = times.split_last() else { return };
        for (at, text) in before.iter().enumerate() {
            let cell = gtk::Box::builder().build();
            cell.append(&label(text));
            if at + 1 == before.len() {
                let last = label(now);
                last.set_hexpand(true);
                last.set_halign(gtk::Align::End);
                cell.append(&last);
            }
            self.times.append(&cell);
        }
    }
}

/// The words beside the title of a graph: the reading under the pointer with its time, or the
/// last one.
fn readout_text(measure: Measure, chart: &Chart, pointed: Option<(u64, f64)>) -> String {
    match (pointed, chart.last()) {
        (Some((time, value)), _) => {
            let time = i64::try_from(time)
                .ok()
                .and_then(|secs| glib::DateTime::from_unix_local(secs).ok())
                .and_then(|date| date.format("%R").ok())
                .map(|time| time.to_string())
                .unwrap_or_default();
            format!("{time} · {}", measure.label(value))
        }
        (None, Some((_, value))) => measure.label(value),
        (None, None) => String::new(),
    }
}

/// What a whole graph says, in words; empty for one with nothing in it.
fn summary_text(measure: Measure, chart: &Chart) -> String {
    match (chart.last(), chart.extremes()) {
        (Some((_, latest)), Some((lowest, highest))) => measure.summary(latest, lowest, highest),
        _ => String::new(),
    }
}

/// Draws a chart in a plot of that width and height: a grid of three hairlines, the readings
/// as a line that breaks where they paused, and a mark on the reading under the pointer.
fn draw_chart(
    plot: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    size: (f64, f64),
    chart: &Chart,
    pointed: Option<(u64, f64)>,
) {
    if chart.is_empty() {
        return;
    }
    let (width, height) = size;
    // The colour of the plot is the accent; the one of the text is that of what holds it.
    let accent = plot.color();
    let ink = plot.parent().map_or(accent, |parent| parent.color());
    let paint = |colour: gtk::gdk::RGBA, alpha: f64| {
        cr.set_source_rgba(
            f64::from(colour.red()),
            f64::from(colour.green()),
            f64::from(colour.blue()),
            alpha,
        );
    };
    let span = chart.to.saturating_sub(chart.from).max(1) as f64;
    let across = |time: u64| time.saturating_sub(chart.from) as f64 / span * width;
    let down = |value: f64| PLOT_EDGE + (1.0 - (value - chart.low) / (chart.high - chart.low)) * (height - 2.0 * PLOT_EDGE);

    // A drawing that fails leaves the plot as it is: there is no one to tell.
    paint(ink, 0.15);
    cr.set_line_width(1.0);
    for part in [0.0, 0.5, 1.0] {
        let y = (PLOT_EDGE + part * (height - 2.0 * PLOT_EDGE)).round() + 0.5;
        cr.move_to(0.0, y);
        cr.line_to(width, y);
    }
    let _ = cr.stroke();

    paint(accent, 1.0);
    cr.set_line_width(2.0);
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    for line in &chart.lines {
        for (at, (time, value)) in line.iter().enumerate() {
            let (x, y) = (across(*time), down(*value));
            if at == 0 {
                // A reading alone is a dot: a line to itself, with round ends.
                cr.move_to(x, y);
                cr.line_to(x + 0.01, y);
            } else {
                cr.line_to(x, y);
            }
        }
    }
    let _ = cr.stroke();

    if let Some((time, value)) = pointed {
        let (x, y) = (across(time), down(value));
        paint(ink, 0.4);
        cr.set_line_width(1.0);
        cr.move_to(x.round() + 0.5, 0.0);
        cr.line_to(x.round() + 0.5, height);
        let _ = cr.stroke();
        paint(accent, 1.0);
        cr.arc(x, y, 4.0, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
    }
}

// ---------------------------
//   Small widgets
// ---------------------------
/// The content of a page: scrolled, and no wider than is good to read.
pub fn scrolled(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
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

/// Has a screen reader say a text after the name of a widget: the value of a row, which is drawn
/// beside it, or what a graph shows.
pub fn describe(widget: &impl IsA<gtk::Accessible>, text: &str) {
    // A row of libadwaita is described by its subtitle, and that would win.
    widget.reset_relation(gtk::AccessibleRelation::DescribedBy);
    widget.update_property(&[gtk::accessible::Property::Description(text)]);
}

/// What a screen reader is to say with the keyboard elsewhere: what changed in a page. Not at
/// once, or it would be lost: the keyboard that moves to another button cuts it short, and Orca
/// takes one announcement in a tenth of a second.
#[derive(Clone, Default)]
pub struct Voice(Rc<RefCell<Vec<String>>>);

impl Voice {
    /// How long it waits for more to say.
    const PAUSE: Duration = Duration::from_millis(250);

    /// Has a widget say some texts, one after the other, after those still to be said.
    pub fn say(&self, widget: &impl IsA<gtk::Widget>, texts: &[&str]) {
        let waits = !self.0.borrow().is_empty();
        self.0.borrow_mut().extend(texts.iter().map(ToString::to_string));
        if waits {
            return;
        }
        let (texts, widget) = (Rc::clone(&self.0), widget.as_ref().downgrade());
        glib::timeout_add_local_once(Self::PAUSE, move || {
            let whole = spoken(&texts.take());
            if let Some(widget) = widget.upgrade().filter(|_| !whole.is_empty()) {
                widget.announce(&whole, gtk::AccessibleAnnouncementPriority::Medium);
            }
        });
    }

    /// The same, in the place of those still to be said.
    pub fn say_afresh(&self, widget: &impl IsA<gtk::Widget>, texts: &[&str]) {
        let waits = !self.0.borrow().is_empty();
        if waits {
            *self.0.borrow_mut() = texts.iter().map(ToString::to_string).collect();
        } else {
            self.say(widget, texts);
        }
    }
}

/// Leaves a widget out of what a screen reader tells: it is an ornament, or says in a picture
/// what is said in words beside it.
pub fn unspoken(widget: &impl IsA<gtk::Accessible>) {
    widget.set_accessible_role(gtk::AccessibleRole::Presentation);
}

/// A message that comes and goes, as it is: an error may have a sign in it that markup does not take.
fn toast(text: &str) -> adw::Toast {
    adw::Toast::builder().title(text).use_markup(false).build()
}

/// A line of small print: it wraps, and starts where the text does.
pub fn small_print() -> gtk::Label {
    gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .css_classes(["dim-label", "caption"])
        .build()
}

/// The arrow at the end of a row that opens a page.
fn next_arrow() -> gtk::Image {
    let arrow = gtk::Image::from_icon_name("go-next-symbolic");
    unspoken(&arrow);
    arrow
}

/// A row that is one of the choices of a group: a title, a note, and a radio button before them.
pub fn choice(title: &str, note: &str, chosen: bool, group: Option<&gtk::CheckButton>) -> (adw::ActionRow, gtk::CheckButton) {
    let button = gtk::CheckButton::builder().valign(gtk::Align::Center).active(chosen).build();
    button.set_group(group);
    let row = adw::ActionRow::builder().title(title).subtitle(note).build();
    row.add_prefix(&button);
    row.set_activatable_widget(Some(&button));
    (row, button)
}

/// A row that picks one of a list of texts.
pub fn combo(title: &str, texts: &[&str], selected: usize) -> adw::ComboRow {
    let row = adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(texts))
        .selected(u32::try_from(selected).unwrap_or(0))
        .build();
    let tell = |row: &adw::ComboRow| {
        let chosen = row.selected_item().and_downcast::<gtk::StringObject>();
        describe(row, &chosen.map(|chosen| chosen.string()).unwrap_or_default());
    };
    tell(&row);
    row.connect_selected_notify(tell);
    row
}

/// The other way to shut down, NUT's own service: the command that sets it up, with a button that
/// copies it.
fn upsmon_group() -> adw::PreferencesGroup {
    let copy = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .tooltip_text(t("upsmon.copy"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let row = adw::ActionRow::builder()
        .title(upsmon::COMMAND)
        .css_classes(["monospace"])
        .activatable_widget(&copy)
        .build();
    row.add_suffix(&copy);
    // The row gives the button it activates its own title, the command, for a name.
    copy.reset_relation(gtk::AccessibleRelation::LabelledBy);
    copy.update_property(&[gtk::accessible::Property::Label(t("upsmon.copy"))]);
    let copied = row.downgrade();
    copy.connect_clicked(move |button| {
        button.clipboard().set_text(upsmon::COMMAND);
        if let Some(row) = copied.upgrade() {
            row.set_subtitle(t("upsmon.copied"));
        }
    });
    let group = adw::PreferencesGroup::builder()
        .title(t("upsmon.title"))
        .description(t("upsmon.note"))
        .build();
    group.add(&row);
    group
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
            to_setup: gtk::Button::builder()
                .label(t("setup.open"))
                .action_name("win.setup")
                .halign(gtk::Align::Center)
                .css_classes(["pill", "suggested-action"])
                .build(),
            to_repair: gtk::Button::builder()
                .label(t("repair.title"))
                .tooltip_text(t("repair.open_note"))
                .action_name("win.repair")
                .halign(gtk::Align::Center)
                .css_classes(["pill", "suggested-action"])
                .build(),
            wizard: RefCell::default(),
            greeted: Cell::default(),
            warning: adw::PreferencesGroup::builder()
                .accessible_role(gtk::AccessibleRole::Alert)
                .visible(false)
                .build(),
            warning_text: adw::ActionRow::builder().use_markup(false).title_lines(0).build(),
            icon: gtk::Image::builder().pixel_size(64).build(),
            status: gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .css_classes(["title-1"])
                .accessible_role(gtk::AccessibleRole::Heading)
                .build(),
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
            old: adw::Banner::builder().use_markup(false).build(),
            database: small_print(),
            estimated: small_print(),
            history: gtk::Stack::new(),
            health: gtk::Label::builder().wrap(true).xalign(0.0).build(),
            blackouts: gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .css_classes(["boxed-list"])
                .build(),
            blackouts_shown: RefCell::default(),
            graphs: Measure::ALL.into_iter().map(Graph::new).collect(),
            no_graphs: adw::StatusPage::builder()
                .icon_name("power-profile-performance-symbolic")
                .title(t("graph.none"))
                .description(t("graph.none_note"))
                .css_classes(["compact"])
                .build(),
            range: Cell::new(RANGES[0]),
            last: RefCell::default(),
            available: RefCell::default(),
            updated: Cell::default(),
            saved: RefCell::new(saved),
            apply,
        });
        ui.pages.add(&ui.overview_page());
        ui.pages.add(&ui.details_page());
        ui.pages.add(&ui.history_page());
        ui.pages.add(&ui.graphs_page());
        ui.add_actions(app);
        ui
    }

    /// The overview: the state, the two bars and the other values, or why there are none.
    fn overview_page(self: &Rc<Self>) -> adw::NavigationPage {
        let menu = gio::Menu::new();
        menu.append(Some(t("window.history")), Some("win.history"));
        menu.append(Some(t("window.settings")), Some("win.settings"));
        menu.append(Some(t("report.title")), Some("win.report"));
        menu.append(Some(&tf("window.about", &[&t("app.name")])), Some("win.about"));
        let last = gio::Menu::new();
        last.append(Some(t("window.quit")), Some("win.quit"));
        menu.append_section(None, &last);
        let header = adw::HeaderBar::new();
        header.pack_end(
            &gtk::MenuButton::builder()
                .icon_name("open-menu-symbolic")
                .menu_model(&menu)
                .tooltip_text(t("window.menu"))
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
        // The words beside it say the state.
        unspoken(&self.icon);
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
        details.add_suffix(&next_arrow());
        self.more.add(&details);
        let graphs = adw::ActionRow::builder()
            .title(t("window.graphs"))
            .activatable(true)
            .action_name("win.graphs")
            .build();
        graphs.add_suffix(&next_arrow());
        self.more.add(&graphs);

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(MARGIN)
            .build();
        // The words say it.
        let sign = gtk::Image::builder()
            .icon_name("dialog-warning-symbolic")
            .css_classes(["warning"])
            .build();
        unspoken(&sign);
        self.warning_text.add_prefix(&sign);
        self.warning.add(&self.warning_text);
        content.append(&self.warning);
        content.append(&head);
        content.append(&self.values);
        content.append(&self.more);
        content.append(&self.footer);

        // A failed reading: under what is missing, the steps that put it right, another way
        // out, the failure as it was told, and the ways to the settings and to the report.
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
        way_out.append(&self.to_repair);
        way_out.append(&self.to_setup);
        way_out.append(&to_settings);
        way_out.append(
            &gtk::Button::builder()
                .label(t("report.title"))
                .action_name("win.report")
                .halign(gtk::Align::Center)
                .css_classes(["pill"])
                .build(),
        );
        self.failure.set_child(Some(&way_out));

        self.phases.add_named(&connecting, Some("connecting"));
        self.phases.add_named(&self.failure, Some("error"));
        self.phases.add_named(&scrolled(&content), Some("ok"));

        let page = adw::ToolbarView::new();
        page.add_top_bar(&header);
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
        search.update_property(&[gtk::accessible::Property::Label(t("window.search"))]);
        self.variables
            .update_property(&[gtk::accessible::Property::Label(t("window.details"))]);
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
        // Nothing to list, and nothing to say of it, before the first reading.
        self.estimated.set_visible(false);
        self.database.set_visible(false);
        self.variables.set_visible(false);

        let page = adw::ToolbarView::new();
        page.add_top_bar(&adw::HeaderBar::new());
        page.add_top_bar(&self.old);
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
        let list = gtk::Box::new(gtk::Orientation::Vertical, MARGIN);
        list.append(&self.health);
        list.append(&self.blackouts);
        self.history.add_named(&scrolled(&list), Some("list"));
        self.blackouts.set_valign(gtk::Align::Start);
        self.blackouts
            .update_property(&[gtk::accessible::Property::Label(t("window.history"))]);

        let page = adw::ToolbarView::new();
        page.add_top_bar(&adw::HeaderBar::new());
        page.set_content(Some(&self.history));
        adw::NavigationPage::builder()
            .title(t("window.history"))
            .tag("history")
            .child(&page)
            .build()
    }

    /// The graphs: the charge, the load and the input voltage over the last hour, or longer.
    fn graphs_page(self: &Rc<Self>) -> adw::NavigationPage {
        // How far back they go: one choice of a few, as buttons in a row.
        let ranges = gtk::Box::builder().halign(gtk::Align::Center).css_classes(["linked"]).build();
        let mut first: Option<gtk::ToggleButton> = None;
        for minutes in RANGES {
            let text = if minutes == 60 {
                t("graph.hour").to_string()
            } else {
                tf("graph.hours", &[&(minutes / 60)])
            };
            let button = gtk::ToggleButton::builder()
                .label(text)
                .active(minutes == self.range.get())
                .build();
            button.set_group(first.as_ref());
            let ui = Rc::clone(self);
            button.connect_toggled(move |button| {
                if button.is_active() {
                    ui.range.set(minutes);
                    ui.show_graphs();
                }
            });
            ranges.append(&button);
            first.get_or_insert(button);
        }

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(MARGIN)
            .build();
        content.append(&ranges);
        content.append(&self.no_graphs);
        for graph in &self.graphs {
            content.append(&graph.whole);
        }

        let page = adw::ToolbarView::new();
        page.add_top_bar(&adw::HeaderBar::new());
        page.set_content(Some(&scrolled(&content)));
        let page = adw::NavigationPage::builder()
            .title(t("window.graphs"))
            .tag("graphs")
            .child(&page)
            .build();
        // Read when the page is opened, and then now and then for as long as it is shown.
        let ui = Rc::clone(self);
        page.connect_showing(move |_| ui.show_graphs());
        page
    }

    /// Reads the readings kept and draws the graphs of them.
    fn show_graphs(&self) {
        let to = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let from = to.saturating_sub(u64::from(self.range.get()) * 60);
        let kept = samples::read(from);
        let times = samples::time_labels(self.range.get());
        let mut any = false;
        for graph in &self.graphs {
            let chart = samples::chart(&kept, graph.measure, from, to);
            any |= !chart.is_empty();
            graph.show(chart, &times);
        }
        self.no_graphs.set_visible(!any);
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
        action("graphs", |ui| ui.open("graphs"));
        action("settings", |ui| ui.open("settings"));
        action("setup", |ui| ui.open("setup"));
        action("report", |ui| ui.open("report"));
        action("about", |ui| ui.open("about"));
        action("quit", Self::ask_to_quit);
        action("repair", Self::ask_to_repair);
        app.set_accels_for_action("win.settings", &["<Primary>comma"]);
        app.set_accels_for_action("window.close", &["<Primary>q", "<Primary>w"]);
    }

    /// Asks whether to end the tray icon too, as it ends the notifications and the shutdown of
    /// ups-gui; then ends it, and the window with it.
    fn ask_to_quit(self: &Rc<Self>) {
        if self.window.visible_dialog().is_some() {
            return;
        }
        let dialog = adw::AlertDialog::new(Some(t("window.quit_title")), Some(t("window.quit_note")));
        dialog.add_responses(&[("cancel", t("settings.cancel")), ("quit", t("window.quit_button"))]);
        dialog.set_response_appearance("quit", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let window = self.window.clone();
        dialog.connect_response(Some("quit"), move |_, _| {
            launch::quit_icon();
            window.close();
        });
        dialog.present(Some(&self.window));
    }

    /// Asks whether to put NUT back as it last worked, saying first what that replaces and where
    /// the files of now are kept; then repairs it.
    fn ask_to_repair(self: &Rc<Self>) {
        // Over the preferences too, where it is asked from there.
        if !setup::can_repair() {
            return;
        }
        let dialog = adw::AlertDialog::new(Some(t("repair.question")), Some(&setup::repair_lines().join("\n\n")));
        dialog.add_responses(&[("cancel", t("settings.cancel")), ("repair", t("repair.button"))]);
        dialog.set_response_appearance("repair", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let ui = Rc::clone(self);
        dialog.connect_response(Some("repair"), move |_, _| ui.repair());
        dialog.present(Some(&self.window));
    }

    /// Repairs NUT on a thread of its own, in a dialog that tells each step and then how it went.
    fn repair(self: &Rc<Self>) {
        let dialog = adw::AlertDialog::new(Some(t("repair.working")), Some(t("setup.password")));
        dialog.add_responses(&[("close", t("repair.close"))]);
        dialog.set_close_response("close");
        // It closes once the repair is over: the password, then the UPS, are waited for.
        dialog.set_response_enabled("close", false);
        dialog.set_can_close(false);
        dialog.present(Some(&self.window));
        let (tell, mut told) = futures_channel::mpsc::unbounded::<News>();
        thread::spawn(move || {
            let step = tell.clone();
            let outcome = setup::repair(|line| {
                let _ = step.unbounded_send(News::Step(line.to_string()));
            });
            let _ = tell.unbounded_send(News::End(outcome));
        });
        // The keyboard is on no button while it is at work: a screen reader is told how it goes.
        let (ui, voice) = (Rc::clone(self), Voice::default());
        glib::spawn_future_local(async move {
            while let Some(news) = told.next().await {
                match news {
                    News::Step(step) => {
                        dialog.set_body(&step);
                        voice.say_afresh(&dialog, &[&step]);
                    }
                    News::End(outcome) => {
                        let (heading, body) = (t("repair.title"), outcome.problem);
                        let body = if body.is_empty() { t("repair.done").to_string() } else { body };
                        dialog.set_heading(Some(heading));
                        dialog.set_body(&body);
                        voice.say_afresh(&dialog, &[heading, &body]);
                        // What is behind the dialog is read again now, and not at its next turn.
                        let _ = ui.apply.send(ui.saved());
                        dialog.set_can_close(true);
                        dialog.set_response_enabled("close", true);
                        return;
                    }
                }
            }
        });
    }

    /// Opens a page: the details, the history or the graphs over the overview, the preferences
    /// and the dialog about the application over the window. Any other name is the overview,
    /// which is there already.
    fn open(self: &Rc<Self>, page: &str) {
        match page {
            "details" | "history" | "graphs" => {
                if self.pages.visible_page().and_then(|page| page.tag()).as_deref() != Some(page) {
                    self.pages.pop_to_tag("overview");
                    self.pages.push_by_tag(page);
                }
            }
            // Asked for again, the one that is open stays where it is.
            "setup" if self.pages.visible_page().and_then(|page| page.tag()).as_deref() != Some(page) => {
                self.open_setup();
            }
            "report" if self.pages.visible_page().and_then(|page| page.tag()).as_deref() != Some(page) => {
                self.pages.pop_to_tag("overview");
                self.pages.push(&report::page());
            }
            // One dialog at a time: a second request leaves the one that is open.
            "settings" if self.window.visible_dialog().is_none() => settings(self).present(Some(&self.window)),
            "about" if self.window.visible_dialog().is_none() => about().present(Some(&self.window)),
            _ => {}
        }
    }
}

// ---------------------------
//   Ui: the guided setup
// ---------------------------
impl Ui {
    /// Opens the guided setup over the overview.
    fn open_setup(self: &Rc<Self>) -> Rc<Wizard> {
        // The preferences, which it can be opened from, would stay over it.
        if let Some(dialog) = self.window.visible_dialog() {
            dialog.close();
        }
        self.pages.pop_to_tag("overview");
        let wizard = Wizard::new(self);
        self.pages.push(&wizard.page);
        let ui = Rc::downgrade(self);
        wizard.page.connect_hidden(move |_| {
            if let Some(ui) = ui.upgrade() {
                ui.wizard.replace(None);
            }
        });
        self.wizard.replace(Some(Rc::clone(&wizard)));
        wizard
    }

    /// A button that opens it at its question on the shutdown.
    fn change_shutdown(self: &Rc<Self>) -> gtk::Button {
        let button = gtk::Button::builder()
            .label(t("settings.shutdown_change"))
            .valign(gtk::Align::Center)
            .build();
        describe(&button, t("settings.shutdown_change_note"));
        let ui = Rc::clone(self);
        button.connect_clicked(move |_| {
            // The preferences may have been opened over the setup itself.
            let open = ui.wizard.borrow().clone();
            if open.is_some() {
                if let Some(dialog) = ui.window.visible_dialog() {
                    dialog.close();
                }
            }
            open.unwrap_or_else(|| ui.open_setup()).ask_shutdown();
        });
        button
    }

    /// When NUT shuts this computer down, by the last reading; None when it does not.
    pub fn by_nut(&self) -> Option<NutLimit> {
        self.last.borrow().as_ref().and_then(|view| view.by_nut)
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
        self.health.set_label(&view.health);
        self.warning_text.set_title(&view.warning);
        self.warning.set_visible(view.error.is_none() && !view.warning.is_empty());
        // The details keep the last values: nothing else there would say that they are old.
        let any = !self.variable_rows.borrow().is_empty();
        self.old.set_title(if any { t("details.old") } else { &view.guide.title });
        self.old.set_revealed(view.error.is_some());
        if let Some(error) = &view.error {
            // The title of a status page is plain text: nothing in it is markup.
            self.failure.set_title(&view.guide.title);
            self.show_steps(&view.guide.steps);
            self.aside.set_label(&view.guide.aside);
            self.aside.set_visible(!view.guide.aside.is_empty());
            self.error.set_label(error);
            self.to_setup.set_visible(view.guide.setup);
            self.to_repair.set_visible(view.guide.repair);
            // One way out stands out: the repair, where there is one.
            if view.guide.repair {
                self.to_setup.remove_css_class("suggested-action");
            } else {
                self.to_setup.add_css_class("suggested-action");
            }
            self.phases.set_visible_child_name("error");
            if let Some(wizard) = self.wizard.borrow().as_ref() {
                wizard.unheard();
            }
            return;
        }

        let icons = battery_icons(&view);
        let icons: Vec<&str> = icons.iter().map(String::as_str).collect();
        self.icon.set_from_gicon(&gio::ThemedIcon::from_names(&icons));
        self.status.set_label(&view.status);
        let class = match view.level {
            Level::Online => LEVEL_CLASSES[0],
            Level::OnBattery | Level::Testing | Level::Unprotected => LEVEL_CLASSES[1],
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
        if let Some(wizard) = self.wizard.borrow().as_ref() {
            wizard.observe(&view);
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
        for ((row, label), (_, text)) in shown.iter().zip(rows) {
            label.set_label(text);
            describe(row, text);
        }
    }

    /// The list of every variable, kept the same way: a row per variable, made again only when
    /// the variables there are change, so that the list keeps its place while it is read.
    fn show_variables(&self, vars: &[(String, String)]) {
        self.variables.set_visible(!vars.is_empty());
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
        let before = self.saved();
        let mut cfg = before.clone();
        edit(&mut cfg);
        let cfg = cfg.checked();
        if cfg == before {
            return;
        }
        if let Err(e) = self.adopt(cfg) {
            dialog.add_toast(toast(&e));
        }
    }

    /// The settings on disk.
    pub fn saved(&self) -> Config {
        Config::current(&self.saved.borrow())
    }

    /// Writes settings to the disk and hands them to the reading thread.
    pub fn adopt(&self, cfg: Config) -> Result<(), String> {
        cfg.save().map_err(|e| tf("settings.save_failed", &[&e]))?;
        let _ = self.apply.send(cfg.clone());
        self.saved.replace(cfg);
        Ok(())
    }

    /// The guided setup is over: the overview is back.
    pub fn leave_setup(&self) {
        self.pages.pop_to_tag("overview");
    }
}

// ---------------------------
//   settings
// ---------------------------
/// The preferences. Each takes effect as it is changed, as the preferences of GNOME do; the
/// easy interface shows the few that matter, the advanced one all of them.
fn settings(ui: &Rc<Ui>) -> adw::PreferencesDialog {
    let saved = ui.saved();
    let dialog = adw::PreferencesDialog::builder().title(t("window.settings")).build();
    let page = adw::PreferencesPage::new();
    dialog.add(&page);
    // What only the advanced interface shows.
    let mut advanced_only: Vec<gtk::Widget> = Vec::new();

    // The guided setup, for who would rather be asked.
    let guided = adw::PreferencesGroup::new();
    let guided_row = adw::ActionRow::builder()
        .title(t("setup.open"))
        .subtitle(t("setup.open_note"))
        .activatable(true)
        .build();
    guided_row.add_suffix(&next_arrow());
    let window = Rc::clone(ui);
    guided_row.connect_activated(move |_| window.open("setup"));
    guided.add(&guided_row);
    // The repair, where the guided setup kept the files of NUT that worked here.
    if saved.is_local() && setup::can_repair() {
        let repair_row = adw::ActionRow::builder()
            .title(t("repair.title"))
            .subtitle(t("repair.open_note"))
            .activatable(true)
            .build();
        repair_row.add_suffix(&next_arrow());
        repair_row.set_action_name(Some("win.repair"));
        guided.add(&repair_row);
    }
    page.add(&guided);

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

    // When this computer shuts down in a blackout. The easy interface says it, and leaves the choice
    // to the question of the guided setup, where that can be asked.
    let watched = ui.last.borrow().as_ref().and_then(|view| view.watched);
    let by_nut = shutdown::by_nut(&saved, watched);
    let can_ask = shutdown::can_ask(&saved);
    let now = ui
        .last
        .borrow()
        .as_ref()
        .map(|view| view.shutdown.clone())
        .unwrap_or_default();
    let asks = can_ask && !now.is_empty();
    let easy_row = adw::ActionRow::builder().title(t("shutdown.label")).subtitle(&now).build();
    easy_row.add_suffix(&ui.change_shutdown());
    let easy_group = adw::PreferencesGroup::new();
    easy_group.add(&easy_row);
    easy_group.set_visible(asks && !saved.advanced);
    client
        .bind_property("active", &easy_group, "sensitive")
        .invert_boolean()
        .sync_create()
        .build();
    page.add(&easy_group);
    let nut_choice = shutdown::nut_does_it(ui.by_nut());
    let shutdown_texts = ShutdownWhen::ALL.map(|when| match when {
        ShutdownWhen::Never if by_nut => nut_choice.as_str(),
        ShutdownWhen::Never => t("settings.shutdown_never"),
        ShutdownWhen::Charge => t("settings.shutdown_charge"),
        ShutdownWhen::Runtime => t("settings.shutdown_runtime"),
        ShutdownWhen::Time => t("settings.shutdown_time"),
        ShutdownWhen::Fsd => t("settings.shutdown_fsd"),
    });
    let change_row = adw::ActionRow::builder().title(t("settings.shutdown_change_note")).build();
    change_row.add_suffix(&ui.change_shutdown());
    let shutdown = combo(
        t("settings.shutdown"),
        &shutdown_texts,
        ShutdownWhen::ALL.iter().position(|when| *when == saved.shutdown).unwrap_or(0),
    );
    let (lowest, highest) = config::SHUTDOWN_CHARGES;
    let shutdown_charge = adw::SpinRow::with_range(f64::from(lowest), f64::from(highest), 5.0);
    shutdown_charge.set_title(t("settings.shutdown_level"));
    shutdown_charge.set_subtitle("%");
    shutdown_charge.set_value(f64::from(saved.shutdown_charge.clamp(lowest, highest)));
    let minutes = |title: &str, (least, most): (u32, u32), value: u32| {
        let row = adw::SpinRow::with_range(f64::from(least), f64::from(most), 1.0);
        row.set_title(title);
        row.set_subtitle(t("settings.shutdown_minutes"));
        row.set_value(f64::from(value.clamp(least, most)));
        row
    };
    let shutdown_runtime = minutes(t("settings.shutdown_left"), config::SHUTDOWN_RUNTIMES, saved.shutdown_runtime);
    let shutdown_time = minutes(t("settings.shutdown_after"), config::SHUTDOWN_TIMES, saved.shutdown_time);
    let shutdown_action = combo(
        t("settings.shutdown_action"),
        &ShutdownAction::ALL.map(|action| match action {
            ShutdownAction::PowerOff => t("settings.shutdown_poweroff"),
            ShutdownAction::Hibernate => t("settings.shutdown_hibernate"),
        }),
        ShutdownAction::ALL
            .iter()
            .position(|action| *action == saved.shutdown_action)
            .unwrap_or(0),
    );
    let try_button = gtk::Button::builder()
        .label(t("settings.shutdown_try_button"))
        .valign(gtk::Align::Center)
        .build();
    let try_row = adw::ActionRow::builder()
        .title(t("settings.shutdown_try"))
        .subtitle(t("settings.shutdown_try_note"))
        .activatable_widget(&try_button)
        .build();
    try_row.add_suffix(&try_button);
    // Each limit is shown with the choice it is of, the way to turn off with any of them.
    let show_limits = {
        let (charge, runtime) = (shutdown_charge.clone(), shutdown_runtime.clone());
        let (time, action) = (shutdown_time.clone(), shutdown_action.clone());
        let (trial, ask_again) = (try_row.clone(), change_row.clone());
        move |when: ShutdownWhen| {
            ask_again.set_visible(when == ShutdownWhen::Never && by_nut && can_ask);
            charge.set_visible(when == ShutdownWhen::Charge);
            runtime.set_visible(when == ShutdownWhen::Runtime);
            time.set_visible(when == ShutdownWhen::Time);
            action.set_visible(when != ShutdownWhen::Never);
            trial.set_visible(when != ShutdownWhen::Never);
        }
    };
    show_limits(saved.shutdown);
    let shutdown_group = adw::PreferencesGroup::new();
    // What the choice means, and the way to turn off: of none, only how NUT does it.
    let describe = {
        let group = shutdown_group.clone();
        let too = by_nut.then(|| shutdown::nut_does_it_too(ui.by_nut()));
        move |when: ShutdownWhen, action: ShutdownAction| {
            let note = match when {
                ShutdownWhen::Never => return group.set_description(by_nut.then(|| t("settings.shutdown_by_nut"))),
                ShutdownWhen::Fsd => t("settings.shutdown_fsd_note"),
                ShutdownWhen::Charge | ShutdownWhen::Runtime | ShutdownWhen::Time => t("settings.shutdown_limit_note"),
            };
            let hibernate = (action == ShutdownAction::Hibernate).then(|| t("settings.shutdown_hibernate_note"));
            let notes: Vec<&str> = too.as_deref().into_iter().chain([note]).chain(hibernate).collect();
            group.set_description(Some(&notes.join("\n\n")));
        }
    };
    describe(saved.shutdown, saved.shutdown_action);
    shutdown_group.add(&shutdown);
    shutdown_group.add(&change_row);
    shutdown_group.add(&shutdown_charge);
    shutdown_group.add(&shutdown_runtime);
    shutdown_group.add(&shutdown_time);
    shutdown_group.add(&shutdown_action);
    shutdown_group.add(&try_row);
    page.add(&shutdown_group);
    if asks {
        advanced_only.push(shutdown_group.clone().upcast());
    }
    let service = upsmon_group();
    // The command is for the NUT of this computer.
    client
        .bind_property("active", &service, "sensitive")
        .invert_boolean()
        .sync_create()
        .build();
    page.add(&service);
    advanced_only.push(service.upcast());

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
    let save_power = adw::SwitchRow::builder()
        .title(t("settings.save_power"))
        .active(saved.save_power)
        .build();
    let autostart = adw::SwitchRow::builder()
        .title(t("settings.autostart"))
        .active(config::autostart_enabled())
        .build();
    let general = adw::PreferencesGroup::new();
    general.add(&interval);
    general.add(&icon);
    general.add(&notify);
    general.add(&warn_runtime);
    general.add(&save_power);
    general.add(&autostart);
    page.add(&general);
    advanced_only.push(interval.clone().upcast());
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
        easy_group.set_visible(asks && !advanced);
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
    // The action a row of the list stands for.
    let chosen_of = |row: &adw::ComboRow| ShutdownAction::ALL.get(row.selected() as usize).copied().unwrap_or_default();
    let (change, at_login) = (Rc::clone(&on), autostart.clone());
    let (describe_choice, action_row) = (describe.clone(), shutdown_action.clone());
    shutdown.connect_selected_notify(move |row| {
        let when = ShutdownWhen::ALL.get(row.selected() as usize).copied().unwrap_or_default();
        show_limits(when);
        describe_choice(when, chosen_of(&action_row));
        change(&|cfg| cfg.shutdown = when);
        if when != ShutdownWhen::Never {
            // The icon does it: without it at the next login, nothing would.
            at_login.set_active(true);
        }
    });
    let change = Rc::clone(&on);
    shutdown_charge.connect_value_notify(move |row| {
        let percent = row.value().round().clamp(f64::from(lowest), f64::from(highest)) as u8;
        change(&|cfg| cfg.shutdown_charge = percent);
    });
    let change = Rc::clone(&on);
    shutdown_runtime.connect_value_notify(move |row| {
        let minutes = row.value().round().max(0.0) as u32;
        change(&|cfg| cfg.shutdown_runtime = minutes);
    });
    let change = Rc::clone(&on);
    shutdown_time.connect_value_notify(move |row| {
        let minutes = row.value().round().max(0.0) as u32;
        change(&|cfg| cfg.shutdown_time = minutes);
    });
    let action_row = shutdown_action.clone();
    try_button.connect_clicked(move |_| try_row.set_subtitle(launch::try_shutdown(chosen_of(&action_row))));
    let (change, when_row) = (Rc::clone(&on), shutdown.clone());
    shutdown_action.connect_selected_notify(move |row| {
        let action = chosen_of(row);
        let when = ShutdownWhen::ALL
            .get(when_row.selected() as usize)
            .copied()
            .unwrap_or_default();
        describe(when, action);
        change(&|cfg| cfg.shutdown_action = action);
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
    let change = Rc::clone(&on);
    save_power.connect_active_notify(move |row| {
        let save_power = row.is_active();
        change(&|cfg| cfg.save_power = save_power);
    });
    let toasts = dialog.clone();
    autostart.connect_active_notify(move |row| {
        if let Err(e) = config::set_autostart(row.is_active()) {
            toasts.add_toast(toast(&tf("settings.save_failed", &[&e])));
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
    // The very first start, with nothing set up yet: the guided setup opens by itself.
    let first = page.is_empty() && config::first_start();
    glib::spawn_future_local(async move {
        while let Some(view) = shown.next().await {
            let greeted = showing.greeted.replace(true);
            let offered = view.error.is_some() && view.guide.setup;
            showing.show(view);
            if first && offered && !greeted {
                showing.open("setup");
            }
        }
    });

    // A later start of ups-gui: the window comes forward, with the token of the click where the desktop
    // wants one, and opens the page asked for. With none Wayland lets only a window that opens be in
    // front: this one opens again.
    if let Some(requests) = requests {
        let (asked, mut pages) = futures_channel::mpsc::unbounded::<(String, Option<String>)>();
        requests.serve(move |page, token| {
            let _ = asked.unbounded_send((page, token));
        });
        let coming = Rc::clone(&ui);
        glib::spawn_future_local(async move {
            while let Some((page, token)) = pages.next().await {
                let window = &coming.window;
                if let Some(token) = token {
                    window.set_startup_id(&token);
                } else if !window.is_active() && WidgetExt::display(window).backend().is_wayland() {
                    let maximized = window.is_maximized();
                    window.set_visible(false);
                    window.set_maximized(maximized);
                }
                window.present();
                coming.open(&page);
            }
        });
    }

    // The graphs are read again now and then, while their page is the one shown.
    let drawing = Rc::clone(&ui);
    glib::timeout_add_seconds_local(GRAPHS_EVERY, move || {
        if drawing.pages.visible_page().and_then(|page| page.tag()).as_deref() == Some("graphs") {
            drawing.show_graphs();
        }
        glib::ControlFlow::Continue
    });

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
