// The window of ups-gui: an overview of the UPS, every NUT variable, and the settings.
// Kirigami and Qt Quick Controls draw it in the style, colours, fonts and icons of the desktop.
// What it shows comes from Monitor, the QObject of src/window.rs, which draws what the core of
// ups-gui gives; its texts are those of i18n/.

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import upsgui

Kirigami.ApplicationWindow {
    id: root

    // The page to open on: "details", "settings", "about", or the overview for anything else.
    property string startPage: ""
    // Whether the first reading came.
    property bool greeted: false

    title: monitor.t("app.name")
    width: Kirigami.Units.gridUnit * 28
    height: Kirigami.Units.gridUnit * 30
    minimumWidth: Kirigami.Units.gridUnit * 18
    minimumHeight: Kirigami.Units.gridUnit * 16

    // A text of i18n/ with its {0}, {1}… replaced by the values given.
    function fill(text, values) {
        return text.replace(/\{(\d+)\}/g, (whole, index) => index < values.length ? values[index] : whole);
    }

    // The battery icon of the desktop theme for the charge and the state.
    function batteryIcon() {
        if (monitor.phase !== "ok" || monitor.level === "unknown") {
            return "battery-missing";
        }
        if (monitor.level === "unprotected") {
            return "dialog-warning";
        }
        if (monitor.charge < 0) {
            return monitor.level === "online" ? "battery-full-charged" : "battery-caution";
        }
        const tens = String(Math.round(monitor.charge / 10) * 10).padStart(3, "0");
        return "battery-" + tens + (monitor.charging ? "-charging" : "");
    }

    // The colour of the state: the theme's own for good, uncertain and bad news.
    function levelColor() {
        switch (monitor.level) {
        case "online":
            return Kirigami.Theme.positiveTextColor;
        case "battery":
        case "testing":
        case "unprotected":
            return Kirigami.Theme.neutralTextColor;
        case "low":
            return Kirigami.Theme.negativeTextColor;
        default:
            return Kirigami.Theme.disabledTextColor;
        }
    }

    Monitor {
        id: monitor
    }

    // Has a screen reader say some texts, one after the other: what changed in a page with the
    // keyboard elsewhere. They follow those still to be said, unless they are to take their place.
    function say(page, texts, afresh = false) {
        voice.page = page;
        voice.texts = afresh ? texts : voice.texts.concat(texts);
        voice.start();
    }

    // What is said at once is lost: the keyboard that moves to another button cuts it short, and
    // Orca takes one announcement in a tenth of a second.
    Timer {
        id: voice

        property Item page: null
        property var texts: []

        interval: 250
        onTriggered: {
            const whole = monitor.spoken(texts);
            // Qt has it from 6.8 on.
            if (whole !== "" && page && page.Accessible.announce) {
                page.Accessible.announce(whole);
            }
            texts = [];
        }
    }

    // Counts the seconds since the last reading, for the line at the foot of the overview.
    Timer {
        id: clock

        property real now: Date.now()

        interval: 1000
        running: root.visible
        repeat: true
        onTriggered: now = Date.now()
    }

    // The icon too: asked first, as it ends the notifications and the shutdown of ups-gui.
    Kirigami.PromptDialog {
        id: quitPrompt

        title: monitor.t("window.quit_title")
        subtitle: monitor.t("window.quit_note")
        standardButtons: Kirigami.Dialog.NoButton
        customFooterActions: [
            Kirigami.Action {
                icon.name: "application-exit"
                text: monitor.t("window.quit_button")
                onTriggered: {
                    monitor.quitIcon();
                    Qt.quit();
                }
            },
            Kirigami.Action {
                icon.name: "dialog-cancel"
                text: monitor.t("settings.cancel")
                onTriggered: quitPrompt.close()
            }
        ]
    }

    // The repair of NUT: what it does is said first, with where the files of now are kept.
    Kirigami.PromptDialog {
        id: repairPrompt

        readonly property string phase: monitor.repairPhase

        property Kirigami.Action go: Kirigami.Action {
            icon.name: "document-revert"
            text: monitor.t("repair.button")
            onTriggered: monitor.startRepair()
        }
        property Kirigami.Action cancel: Kirigami.Action {
            icon.name: "dialog-cancel"
            text: monitor.t("settings.cancel")
            onTriggered: repairPrompt.close()
        }
        property Kirigami.Action done: Kirigami.Action {
            icon.name: "dialog-close"
            text: monitor.t("repair.close")
            onTriggered: repairPrompt.close()
        }

        title: phase === "" ? monitor.t("repair.question") : phase === "working" ? monitor.t("repair.working") : monitor.t("repair.title")
        subtitle: phase === "" ? monitor.repairLines().join("\n\n")
                : phase === "working" ? monitor.repairStep
                : phase === "done" ? monitor.t("repair.done")
                : monitor.repairProblem
        standardButtons: Kirigami.Dialog.NoButton
        customFooterActions: phase === "" ? [go, cancel] : phase === "working" ? [] : [done]
        // It stays while it is at work: how it went is said here, and nowhere else.
        closePolicy: phase === "working" ? QQC2.Popup.NoAutoClose : QQC2.Popup.CloseOnEscape | QQC2.Popup.CloseOnReleaseOutside
        onPhaseChanged: Qt.callLater(tell)
        onClosed: monitor.resetRepair()

        // Has a screen reader say how it goes: the keyboard is on no button meanwhile.
        function tell() {
            if (phase !== "") {
                root.say(contentItem, [title, subtitle], true);
            }
        }
    }

    Connections {
        target: monitor

        function onRepairStepChanged() {
            if (repairPrompt.phase === "working") {
                root.say(repairPrompt.contentItem, [monitor.repairStep], true);
            }
        }
    }

    function askRepair() {
        monitor.resetRepair();
        repairPrompt.open();
    }

    Shortcut {
        sequences: [StandardKey.Quit]
        onActivated: Qt.quit()
    }

    // Opens a page over the overview, by the name the command line gives it. Any other name leaves
    // the window as it is.
    function openPage(page) {
        const pages = {
            "details": detailsPage,
            "history": historyPage,
            "graphs": graphsPage,
            "settings": settingsPage,
            "setup": setupPage,
            "report": reportPage,
            "about": aboutPage
        };
        if (pages[page] !== undefined) {
            pageStack.layers.pop(null);
            pageStack.layers.push(pages[page]);
        }
    }

    // Opens the guided setup at its question on the shutdown: the UPS is known already.
    function changeShutdown() {
        pageStack.layers.pop(null);
        pageStack.layers.push(setupPage, {
            "changing": true
        });
    }

    // A later start of ups-gui: the window comes forward, with the token of the click where the
    // desktop wants one, and opens the page asked for. The panel of Plasma has no token to give, and
    // then Wayland lets only a window that opens be in front: this one opens again.
    Connections {
        target: monitor

        function onShowRequested(page, allowed) {
            const again = !allowed && !root.active && Qt.platform.pluginName.startsWith("wayland");
            const maximized = root.visibility === Window.Maximized;
            if (again) {
                root.hide();
            }
            if (maximized) {
                root.showMaximized();
            } else {
                root.show();
            }
            if (!again && !root.active) {
                root.raise();
                root.requestActivate();
            }
            root.openPage(page);
        }

        // The very first start, with nothing set up yet: the guided setup opens by itself.
        function onPhaseChanged() {
            const first = !root.greeted && root.startPage === "" && monitor.setting("first_start") === "true";
            root.greeted = true;
            if (first && monitor.phase === "error" && monitor.setupOffered) {
                root.openPage("setup");
            }
        }
    }

    // The page asked for on the command line. Not at once: Kirigami installs the translations
    // of its own texts at the first turn of the event loop, and a page made before that would
    // keep them in English.
    Component.onCompleted: Qt.callLater(openPage, startPage)

    pageStack.initialPage: overviewPage
    pageStack.columnView.columnResizeMode: Kirigami.ColumnView.SingleColumn

    // A percentage as a bar. Some widget styles, as Fusion outside KDE Plasma, give a bar no
    // height of its own, and it would not be seen: it then takes one that suits the text.
    component Bar: QQC2.ProgressBar {
        Layout.preferredWidth: Kirigami.Units.gridUnit * 8
        Layout.preferredHeight: background && background.implicitHeight > 0 ? implicitHeight : topInset + bottomInset + Math.round(Kirigami.Units.gridUnit * 0.6)
        from: 0
        to: 100
    }

    // An amount that can be typed. A screen reader takes the name from the box, or from the
    // field in it, which is what has the keyboard: the label of the form is not tied to either.
    component Amount: QQC2.SpinBox {
        id: amount

        required property string label

        Kirigami.FormData.label: label + ":"
        Accessible.name: label
        editable: true

        Binding {
            target: amount.contentItem ? amount.contentItem.Accessible : null
            property: "name"
            value: amount.label
        }
    }

    // The texts of the window are shown as they are. Some come from the server or from the UPS, and Qt
    // would read a tag in them as markup: a picture in it is fetched, from whatever address it has.
    component Words: QQC2.Label {
        textFormat: Text.PlainText
    }

    component Title: Kirigami.Heading {
        textFormat: Text.PlainText
    }

    // A text that can be selected and copied, with the keyboard too.
    component Copyable: Kirigami.SelectableLabel {
        id: copyable

        textFormat: TextEdit.PlainText
        leftInset: -Kirigami.Units.smallSpacing
        rightInset: leftInset
        topInset: leftInset
        bottomInset: leftInset
        background: FocusFrame {
            visible: copyable.contentItem.activeFocus
        }
        // The text itself is what has the keyboard, not the control around it.
        Component.onCompleted: contentItem.activeFocusOnTab = true
    }

    // The frame around what has the keyboard, where the style draws none.
    component FocusFrame: Rectangle {
        color: "transparent"
        radius: Kirigami.Units.cornerRadius
        border.color: Kirigami.Theme.focusColor
    }

    // A list whose rows are read, not chosen. The arrows go over them all the same, for a screen
    // reader and for who has no pointer; a frame shows the row they are on.
    component Reading: ListView {
        currentIndex: -1
        activeFocusOnTab: true
        Accessible.role: Accessible.List
        onActiveFocusChanged: {
            if (activeFocus && currentIndex < 0 && count > 0) {
                currentIndex = 0;
            }
        }
    }

    component ReadingRow: Item {
        id: readingRow

        // The row in words, for a screen reader.
        required property string spoken

        width: ListView.view.width
        Accessible.role: Accessible.ListItem
        Accessible.name: spoken
        Accessible.focusable: true

        FocusFrame {
            anchors.fill: parent
            anchors.margins: 1
            visible: readingRow.activeFocus
        }
    }

    // ---------------------------
    //   Overview
    // ---------------------------
    Component {
        id: overviewPage

        Kirigami.ScrollablePage {
            title: monitor.t("window.overview")

            actions: [
                Kirigami.Action {
                    icon.name: "view-list-details"
                    text: monitor.t("window.details")
                    visible: monitor.advanced
                    enabled: monitor.phase === "ok"
                    onTriggered: root.pageStack.layers.push(detailsPage)
                },
                Kirigami.Action {
                    icon.name: "view-history"
                    text: monitor.t("window.history")
                    onTriggered: root.pageStack.layers.push(historyPage)
                },
                Kirigami.Action {
                    icon.name: "office-chart-line"
                    text: monitor.t("window.graphs")
                    visible: monitor.advanced
                    onTriggered: root.pageStack.layers.push(graphsPage)
                },
                Kirigami.Action {
                    icon.name: "configure"
                    text: monitor.t("window.settings")
                    shortcut: StandardKey.Preferences
                    onTriggered: root.pageStack.layers.push(settingsPage)
                },
                Kirigami.Action {
                    icon.name: "tools-report-bug"
                    text: monitor.t("report.title")
                    displayHint: Kirigami.DisplayHint.AlwaysHide
                    onTriggered: root.openPage("report")
                },
                Kirigami.Action {
                    icon.name: "help-about"
                    text: root.fill(monitor.t("window.about"), [monitor.t("app.name")])
                    // In the menu of the page, where the desktop's applications keep it.
                    displayHint: Kirigami.DisplayHint.AlwaysHide
                    onTriggered: root.pageStack.layers.push(aboutPage)
                },
                Kirigami.Action {
                    icon.name: "application-exit"
                    text: monitor.t("window.quit")
                    displayHint: Kirigami.DisplayHint.AlwaysHide
                    onTriggered: quitPrompt.open()
                }
            ]

            footer: QQC2.ToolBar {
                visible: monitor.advanced && monitor.phase === "ok"
                position: QQC2.ToolBar.Footer

                contentItem: Words {
                    readonly property int age: Math.max(0, Math.round((clock.now - monitor.updated) / 1000))

                    leftPadding: Kirigami.Units.largeSpacing
                    elide: Text.ElideRight
                    opacity: 0.7
                    text: {
                        const parts = monitor.source.split("@");
                        return age < 2 ? root.fill(monitor.t("window.updated_now"), parts) : root.fill(monitor.t("window.updated_ago"), parts.concat([age]));
                    }
                }
            }

            ColumnLayout {
                spacing: Kirigami.Units.largeSpacing

                Kirigami.LoadingPlaceholder {
                    Layout.fillWidth: true
                    Layout.topMargin: Kirigami.Units.gridUnit * 4
                    visible: monitor.phase === "connecting"
                    text: monitor.t("tray.connecting")
                }

                // A failed reading: what is missing, the steps that put it right, and the way
                // to the settings. The steps can be selected, to copy their commands.
                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.margins: Kirigami.Units.largeSpacing
                    visible: monitor.phase === "error"
                    spacing: Kirigami.Units.largeSpacing

                    Kirigami.Icon {
                        Layout.alignment: Qt.AlignHCenter
                        Layout.topMargin: Kirigami.Units.gridUnit
                        implicitWidth: Kirigami.Units.iconSizes.huge
                        implicitHeight: Kirigami.Units.iconSizes.huge
                        source: "network-disconnect"
                    }

                    Title {
                        Layout.fillWidth: true
                        level: 2
                        horizontalAlignment: Text.AlignHCenter
                        wrapMode: Text.WordWrap
                        text: monitor.problem
                    }

                    Repeater {
                        model: monitor.steps

                        RowLayout {
                            required property int index
                            required property string modelData

                            Layout.fillWidth: true
                            spacing: Kirigami.Units.smallSpacing

                            Words {
                                Layout.alignment: Qt.AlignTop
                                visible: monitor.steps.length > 1
                                text: (index + 1) + "."
                            }

                            Copyable {
                                Layout.fillWidth: true
                                text: modelData
                            }
                        }
                    }

                    Words {
                        Layout.fillWidth: true
                        visible: monitor.aside !== ""
                        wrapMode: Text.WordWrap
                        text: monitor.aside
                    }

                    Words {
                        Layout.fillWidth: true
                        visible: monitor.error !== ""
                        wrapMode: Text.WordWrap
                        opacity: 0.7
                        font: Kirigami.Theme.smallFont
                        text: monitor.error
                    }

                    QQC2.Button {
                        Layout.alignment: Qt.AlignHCenter
                        visible: monitor.repairOffered
                        icon.name: "document-revert"
                        text: monitor.t("repair.title")
                        Accessible.description: monitor.t("repair.open_note")
                        highlighted: true
                        onClicked: root.askRepair()
                    }

                    QQC2.Button {
                        Layout.alignment: Qt.AlignHCenter
                        visible: monitor.setupOffered
                        icon.name: "tools-wizard"
                        text: monitor.t("setup.open")
                        highlighted: !monitor.repairOffered
                        onClicked: root.openPage("setup")
                    }

                    QQC2.Button {
                        Layout.alignment: Qt.AlignHCenter
                        icon.name: "configure"
                        text: monitor.t("guide.settings")
                        onClicked: root.openPage("settings")
                    }

                    QQC2.Button {
                        Layout.alignment: Qt.AlignHCenter
                        icon.name: "tools-report-bug"
                        text: monitor.t("report.title")
                        onClicked: root.openPage("report")
                    }
                }

                Kirigami.InlineMessage {
                    Layout.fillWidth: true
                    type: Kirigami.MessageType.Warning
                    visible: monitor.phase === "ok" && monitor.warning !== ""
                    text: monitor.warning
                }

                RowLayout {
                    Layout.fillWidth: true
                    visible: monitor.phase === "ok"
                    spacing: Kirigami.Units.largeSpacing

                    Kirigami.Icon {
                        source: root.batteryIcon()
                        implicitWidth: Kirigami.Units.iconSizes.huge
                        implicitHeight: Kirigami.Units.iconSizes.huge
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 0

                        Title {
                            Layout.fillWidth: true
                            level: 1
                            text: monitor.status
                            color: root.levelColor()
                            wrapMode: Text.WordWrap
                        }

                        Words {
                            Layout.fillWidth: true
                            text: monitor.note
                            opacity: 0.7
                            wrapMode: Text.WordWrap
                        }
                    }
                }

                Kirigami.Separator {
                    Layout.fillWidth: true
                    visible: monitor.phase === "ok"
                }

                Kirigami.FormLayout {
                    Layout.fillWidth: true
                    visible: monitor.phase === "ok"

                    RowLayout {
                        Kirigami.FormData.label: monitor.t(monitor.advanced ? "value.charge" : "easy.charge") + ":"
                        visible: monitor.charge >= 0

                        Bar {
                            value: monitor.charge
                            Accessible.ignored: true
                        }

                        Words {
                            text: monitor.chargeText
                            Accessible.name: monitor.t(monitor.advanced ? "value.charge" : "easy.charge") + ": " + text
                        }
                    }

                    RowLayout {
                        Kirigami.FormData.label: monitor.t("value.load") + ":"
                        visible: monitor.load >= 0

                        Bar {
                            value: monitor.load
                            Accessible.ignored: true
                        }

                        Words {
                            text: monitor.loadText
                            Accessible.name: monitor.t("value.load") + ": " + text
                        }
                    }

                    Repeater {
                        model: monitor.labels

                        Words {
                            required property int index
                            required property string modelData

                            Kirigami.FormData.label: modelData + ":"
                            text: index < monitor.values.length ? monitor.values[index] : ""
                            Accessible.name: modelData + ": " + text
                        }
                    }
                }
            }
        }
    }

    // ---------------------------
    //   Details
    // ---------------------------
    Component {
        id: detailsPage

        Kirigami.ScrollablePage {
            id: details

            // The places, in monitor.keys, of the variables whose name has the words searched for.
            readonly property var shown: {
                const words = filter.text.toLowerCase();
                const places = [];
                for (let i = 0; i < monitor.keys.length; i++) {
                    if (monitor.keys[i].includes(words)) {
                        places.push(i);
                    }
                }
                return places;
            }

            title: monitor.t("window.details")

            header: QQC2.ToolBar {
                contentItem: ColumnLayout {
                    spacing: Kirigami.Units.smallSpacing

                    // The values stay when the UPS goes silent: nothing else here would say that they are old.
                    Kirigami.InlineMessage {
                        Layout.fillWidth: true
                        type: Kirigami.MessageType.Warning
                        visible: monitor.phase === "error"
                        text: monitor.keys.length > 0 ? monitor.t("details.old") : monitor.problem
                    }

                    Kirigami.SearchField {
                        id: filter

                        Layout.fillWidth: true
                        placeholderText: monitor.t("window.search")
                    }

                    Words {
                        Layout.fillWidth: true
                        Layout.leftMargin: Kirigami.Units.largeSpacing
                        Layout.rightMargin: Kirigami.Units.largeSpacing
                        visible: monitor.database !== ""
                        text: root.fill(monitor.t("details.database"), [monitor.database])
                        wrapMode: Text.WordWrap
                    }

                    Words {
                        Layout.fillWidth: true
                        Layout.leftMargin: Kirigami.Units.largeSpacing
                        Layout.rightMargin: Kirigami.Units.largeSpacing
                        Layout.bottomMargin: Kirigami.Units.smallSpacing
                        visible: monitor.estimated
                        text: monitor.t("details.estimated")
                        opacity: 0.7
                        wrapMode: Text.WordWrap
                    }
                }
            }

            Reading {
                model: details.shown
                Accessible.name: details.title

                delegate: ReadingRow {
                    id: row

                    required property int modelData

                    spoken: name.text + ": " + value.text
                    implicitHeight: line.implicitHeight + Kirigami.Units.mediumSpacing * 2

                    RowLayout {
                        id: line

                        anchors.fill: parent
                        anchors.leftMargin: Kirigami.Units.largeSpacing
                        anchors.rightMargin: Kirigami.Units.largeSpacing
                        spacing: Kirigami.Units.largeSpacing

                        Words {
                            id: name

                            Accessible.ignored: true
                            Layout.preferredWidth: Math.round(row.width * 0.5)
                            text: monitor.keys[row.modelData] ?? ""
                            font.family: "monospace"
                            elide: Text.ElideRight
                        }

                        Words {
                            id: value

                            Accessible.ignored: true
                            Layout.fillWidth: true
                            text: monitor.vars[row.modelData] ?? ""
                            elide: Text.ElideRight
                        }
                    }
                }
            }
        }
    }

    // ---------------------------
    //   History
    // ---------------------------
    Component {
        id: historyPage

        Kirigami.ScrollablePage {
            id: history

            title: monitor.t("window.history")

            Reading {
                model: monitor.historyTimes.length
                Accessible.name: history.title

                Kirigami.PlaceholderMessage {
                    anchors.centerIn: parent
                    width: parent.width - Kirigami.Units.gridUnit * 4
                    visible: monitor.historyTimes.length === 0
                    icon.name: "view-history"
                    text: monitor.t("history.none")
                    explanation: monitor.t("history.none_note")
                }

                // What they tell of the battery, above them.
                header: Words {
                    width: ListView.view.width
                    visible: text !== ""
                    padding: Kirigami.Units.largeSpacing
                    text: monitor.health
                    wrapMode: Text.WordWrap
                }

                delegate: ReadingRow {
                    id: blackout

                    required property int index

                    spoken: date.text + ": " + what.text
                    implicitHeight: lines.implicitHeight + Kirigami.Units.largeSpacing * 2

                    ColumnLayout {
                        id: lines

                        anchors.fill: parent
                        anchors.leftMargin: Kirigami.Units.largeSpacing
                        anchors.rightMargin: Kirigami.Units.largeSpacing
                        spacing: 0

                        // The date as the session writes dates.
                        Words {
                            id: date

                            Accessible.ignored: true
                            Layout.fillWidth: true
                            text: new Date(Number(monitor.historyTimes[blackout.index] ?? 0)).toLocaleString(Qt.locale(), Locale.ShortFormat)
                            elide: Text.ElideRight
                        }

                        Words {
                            id: what

                            Accessible.ignored: true
                            Layout.fillWidth: true
                            text: monitor.historyTexts[blackout.index] ?? ""
                            opacity: 0.7
                            wrapMode: Text.WordWrap
                        }
                    }
                }
            }
        }
    }

    // ---------------------------
    //   Graphs
    // ---------------------------
    // One graph: a measure over the last minutes, its axis at the left, the times under it,
    // and beside its title the last value, or the one under the pointer with its time.
    component Graph: ColumnLayout {
        id: graph

        required property string measure
        required property string title
        required property int minutes
        // Counted up to have the readings read again.
        property int turn: 0
        // The times the graph goes from and to, the values its axis goes from and to, then the
        // time and the value of each reading; a value that is not a number breaks the line.
        readonly property var numbers: {
            turn;
            return monitor.series(measure, minutes);
        }
        readonly property bool empty: numbers.length <= 4
        // The reading under the pointer, or the one the arrows chose, by its place in the
        // numbers; -1 for none.
        property int pointed: -1
        // What the plot shows, in words: the reading pointed at with its time, or the last one.
        readonly property string readout: {
            if (empty) {
                return "";
            }
            const at = pointed >= 0 && pointed < numbers.length ? pointed : numbers.length - 2;
            const value = monitor.valueLabel(measure, numbers[at + 1]);
            return pointed < 0 ? value : new Date(numbers[at] * 1000).toLocaleTimeString(Qt.locale(), Locale.ShortFormat) + " · " + value;
        }
        // The whole graph in words, for who does not see it.
        readonly property string summary: {
            const values = numbers.filter((number, at) => at >= 4 && at % 2 === 1 && !isNaN(number));
            return empty ? "" : monitor.summary(measure, values[values.length - 1], Math.min(...values), Math.max(...values));
        }

        // The plot has the keyboard now: its page scrolls to it.
        signal reached

        // Where a time and a value fall in the plot.
        function across(time) {
            return (time - numbers[0]) / (numbers[1] - numbers[0]) * plot.width;
        }
        function down(value) {
            return plot.edge + (1 - (value - numbers[2]) / (numbers[3] - numbers[2])) * (plot.height - 2 * plot.edge);
        }

        // The reading nearest to a place across the plot.
        function nearest(x) {
            let best = -1;
            for (let at = 4; at < numbers.length; at += 2) {
                if (!isNaN(numbers[at + 1]) && (best < 0 || Math.abs(across(numbers[at]) - x) < Math.abs(across(numbers[best]) - x))) {
                    best = at;
                }
            }
            return best;
        }

        // Goes to the next reading, or to the one before; a pause in them is stepped over.
        function step(by) {
            for (let at = pointed + by; at >= 4 && at < numbers.length; at += by) {
                if (!isNaN(numbers[at + 1])) {
                    pointed = at;
                    return;
                }
            }
        }

        visible: !empty
        spacing: Kirigami.Units.smallSpacing
        onNumbersChanged: {
            // The arrows keep their place while the graph is drawn again.
            pointed = plot.activeFocus && !empty ? nearest(across(plot.chosen)) : -1;
            plot.requestPaint();
        }
        onPointedChanged: {
            if (pointed >= 0) {
                plot.chosen = numbers[pointed];
            }
            plot.requestPaint();
        }

        RowLayout {
            Layout.fillWidth: true

            Title {
                Layout.fillWidth: true
                level: 4
                text: graph.title
            }

            Words {
                text: graph.readout
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            // The axis: its two ends, in words. A screen reader has the plot told instead, and
            // the axis and the times would only be noise.
            ColumnLayout {
                id: axis

                Layout.fillHeight: true

                Words {
                    Layout.alignment: Qt.AlignRight
                    Accessible.ignored: true
                    opacity: 0.7
                    font: Kirigami.Theme.smallFont
                    text: graph.empty ? "" : monitor.endLabel(graph.measure, graph.numbers[3])
                }

                Item {
                    Layout.fillHeight: true
                }

                Words {
                    Layout.alignment: Qt.AlignRight
                    Accessible.ignored: true
                    opacity: 0.7
                    font: Kirigami.Theme.smallFont
                    text: graph.empty ? "" : monitor.endLabel(graph.measure, graph.numbers[2])
                }
            }

            Canvas {
                id: plot

                // The room left above and below the axis, for the line and the mark of the pointer.
                readonly property real edge: 6
                readonly property color ink: Kirigami.Theme.textColor
                readonly property color line: Kirigami.Theme.highlightColor
                readonly property color surface: Kirigami.Theme.backgroundColor
                // The time of the reading the arrows are on.
                property real chosen: 0
                // Whether the arrows were used: a screen reader tells the whole graph first, and
                // then the readings they go over.
                property bool told: false

                activeFocusOnTab: true
                Accessible.role: Accessible.Chart
                Accessible.name: graph.title
                Accessible.description: told && graph.pointed >= 0 ? graph.readout : graph.summary
                Accessible.focusable: true
                // The mark on the last reading shows that the plot has the keyboard.
                onActiveFocusChanged: {
                    told = false;
                    graph.pointed = activeFocus ? graph.nearest(width) : -1;
                    if (activeFocus) {
                        graph.reached();
                    }
                }
                Keys.onPressed: event => {
                    switch (event.key) {
                    case Qt.Key_Left:
                        graph.step(-2);
                        break;
                    case Qt.Key_Right:
                        graph.step(2);
                        break;
                    case Qt.Key_Home:
                        graph.pointed = graph.nearest(0);
                        break;
                    case Qt.Key_End:
                        graph.pointed = graph.nearest(width);
                        break;
                    default:
                        return;
                    }
                    told = true;
                    event.accepted = true;
                }

                Layout.fillWidth: true
                Layout.preferredHeight: Kirigami.Units.gridUnit * 6
                onInkChanged: requestPaint()
                onLineChanged: requestPaint()
                onWidthChanged: requestPaint()

                onPaint: {
                    const ctx = getContext("2d");
                    ctx.reset();
                    if (graph.empty) {
                        return;
                    }
                    const numbers = graph.numbers;
                    // The grid: three hairlines, at the ends of the axis and half way.
                    ctx.strokeStyle = Qt.rgba(ink.r, ink.g, ink.b, 0.15);
                    ctx.lineWidth = 1;
                    for (const part of [0, 0.5, 1]) {
                        const y = Math.round(edge + part * (height - 2 * edge)) + 0.5;
                        ctx.beginPath();
                        ctx.moveTo(0, y);
                        ctx.lineTo(width, y);
                        ctx.stroke();
                    }
                    // The readings: a line that breaks where they paused. A reading alone is a dot.
                    ctx.strokeStyle = line;
                    ctx.lineWidth = 2;
                    ctx.lineJoin = "round";
                    ctx.lineCap = "round";
                    ctx.beginPath();
                    let drawing = false;
                    for (let at = 4; at < numbers.length; at += 2) {
                        if (isNaN(numbers[at + 1])) {
                            drawing = false;
                            continue;
                        }
                        const x = graph.across(numbers[at]);
                        const y = graph.down(numbers[at + 1]);
                        if (drawing) {
                            ctx.lineTo(x, y);
                        } else {
                            ctx.moveTo(x, y);
                            ctx.lineTo(x + 0.01, y);
                        }
                        drawing = true;
                    }
                    ctx.stroke();
                    // The reading under the pointer: a hairline down the plot and a ringed dot.
                    if (graph.pointed >= 0) {
                        const x = graph.across(numbers[graph.pointed]);
                        const y = graph.down(numbers[graph.pointed + 1]);
                        ctx.strokeStyle = Qt.rgba(ink.r, ink.g, ink.b, 0.4);
                        ctx.lineWidth = 1;
                        ctx.beginPath();
                        ctx.moveTo(Math.round(x) + 0.5, 0);
                        ctx.lineTo(Math.round(x) + 0.5, height);
                        ctx.stroke();
                        ctx.fillStyle = surface;
                        ctx.beginPath();
                        ctx.arc(x, y, 6, 0, 2 * Math.PI);
                        ctx.fill();
                        ctx.fillStyle = line;
                        ctx.beginPath();
                        ctx.arc(x, y, 4, 0, 2 * Math.PI);
                        ctx.fill();
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    hoverEnabled: true
                    acceptedButtons: Qt.NoButton
                    onPositionChanged: mouse => graph.pointed = graph.nearest(mouse.x)
                    onExited: graph.pointed = -1
                }
            }
        }

        // The times, from the start of the graph to now, evenly spaced under the plot.
        Item {
            Layout.fillWidth: true
            Layout.leftMargin: axis.width + Kirigami.Units.smallSpacing
            implicitHeight: childrenRect.height

            Repeater {
                id: times

                model: monitor.timeLabels(graph.minutes)

                Words {
                    required property int index
                    required property string modelData

                    // The first starts at the left edge and the last ends at the right one.
                    x: index / (times.count - 1) * (parent.width - width)
                    Accessible.ignored: true
                    opacity: 0.7
                    font: Kirigami.Theme.smallFont
                    text: modelData
                }
            }
        }
    }

    Component {
        id: graphsPage

        Kirigami.ScrollablePage {
            id: graphs

            // The minutes the graphs go back, of those that can be chosen.
            property int minutes: 60
            readonly property var ranges: [60, 360, 1440]
            // Counted up now and then, to have the graphs read again.
            property int turn: 0

            title: monitor.t("window.graphs")

            Timer {
                interval: 15000
                running: true
                repeat: true
                onTriggered: graphs.turn += 1
            }

            ColumnLayout {
                spacing: Kirigami.Units.largeSpacing

                RowLayout {
                    Layout.alignment: Qt.AlignHCenter
                    spacing: 0

                    Repeater {
                        model: graphs.ranges

                        QQC2.Button {
                            required property int modelData

                            checkable: true
                            autoExclusive: true
                            Accessible.role: Accessible.RadioButton
                            checked: graphs.minutes === modelData
                            text: modelData === 60 ? monitor.t("graph.hour") : root.fill(monitor.t("graph.hours"), [modelData / 60])
                            onClicked: graphs.minutes = modelData
                        }
                    }
                }

                Kirigami.PlaceholderMessage {
                    Layout.fillWidth: true
                    Layout.topMargin: Kirigami.Units.gridUnit * 4
                    visible: chargeGraph.empty && loadGraph.empty && voltageGraph.empty
                    icon.name: "office-chart-line"
                    text: monitor.t("graph.none")
                    explanation: monitor.t("graph.none_note")
                }

                Graph {
                    id: chargeGraph

                    Layout.fillWidth: true
                    measure: "charge"
                    title: monitor.t("value.charge")
                    minutes: graphs.minutes
                    turn: graphs.turn
                    onReached: graphs.ensureVisible(this)
                }

                Graph {
                    id: loadGraph

                    Layout.fillWidth: true
                    measure: "load"
                    title: monitor.t("value.load")
                    minutes: graphs.minutes
                    turn: graphs.turn
                    onReached: graphs.ensureVisible(this)
                }

                Graph {
                    id: voltageGraph

                    Layout.fillWidth: true
                    measure: "voltage"
                    title: monitor.t("value.input")
                    minutes: graphs.minutes
                    turn: graphs.turn
                    onReached: graphs.ensureVisible(this)
                }
            }
        }
    }

    // ---------------------------
    //   About
    // ---------------------------
    Component {
        id: aboutPage

        Kirigami.AboutPage {
            title: root.fill(monitor.t("window.about"), [monitor.t("app.name")])

            // The shape of KDE's KAboutData, which the page of Kirigami reads.
            aboutData: ({
                    "displayName": monitor.t("app.name"),
                    "productName": "",
                    "componentName": "ups-gui",
                    "desktopFileName": monitor.about("id"),
                    "shortDescription": monitor.t("about.description"),
                    "homepage": monitor.about("homepage"),
                    "bugAddress": monitor.about("bugs"),
                    "version": Qt.application.version,
                    "otherText": "",
                    "copyrightStatement": monitor.about("copyright"),
                    "authors": [
                        {
                            "name": monitor.about("author"),
                            "task": monitor.t("about.author"),
                            // Empty, not left out: older versions of the page read its length.
                            "webAddress": ""
                        }
                    ],
                    "credits": [
                        {
                            "name": "Network UPS Tools",
                            "task": monitor.t("about.nut"),
                            "webAddress": "https://networkupstools.org"
                        },
                        {
                            "name": "Larry Ewing",
                            "task": monitor.t("about.tux"),
                            "webAddress": ""
                        }
                    ],
                    "translators": [],
                    "licenses": [
                        {
                            "name": "GNU General Public License v3.0 or later",
                            "text": monitor.about("license"),
                            "spdx": "GPL-3.0-or-later"
                        }
                    ]
                })
        }
    }

    // ---------------------------
    //   Guided setup
    // ---------------------------
    // A checkbox whose text goes on a new line when the window is narrow: in some languages it is
    // long, and a line that runs past the edge of the window cannot be read.
    component Tick: QQC2.CheckBox {
        id: tick

        Layout.fillWidth: true
        contentItem: Wrapped {
            control: tick
        }
    }

    // A radio button whose text goes on a new line when the window is narrow, as a Tick.
    component Pick: QQC2.RadioButton {
        id: pick

        Layout.fillWidth: true
        contentItem: Wrapped {
            control: pick
        }
    }

    // The text of a Tick or a Pick, beside the box or the circle of the control.
    component Wrapped: Words {
        required property Item control

        leftPadding: control.indicator && !control.mirrored ? control.indicator.width + control.spacing : 0
        rightPadding: control.indicator && control.mirrored ? control.indicator.width + control.spacing : 0
        text: control.text
        wrapMode: Text.WordWrap
        verticalAlignment: Text.AlignVCenter
    }

    // A choice of the guided setup: a radio button, and under it what it means.
    component Choice: ColumnLayout {
        id: choice

        property alias text: button.text
        property bool checked: false
        property string note: ""

        signal chosen

        Layout.fillWidth: true
        spacing: 0

        Pick {
            id: button

            autoExclusive: false
            Accessible.description: choice.note
            // Chosen by whoever holds the choice: it is the state that is shown, not the click, nor
            // what a screen reader does to the button, which is no click.
            checked: choice.checked
            onCheckedChanged: {
                if (checked !== choice.checked) {
                    if (checked) {
                        choice.chosen();
                    }
                    checked = Qt.binding(() => choice.checked);
                }
            }
        }

        Words {
            Layout.fillWidth: true
            leftPadding: button.indicator.width + button.spacing
            visible: choice.note !== ""
            text: choice.note
            font: Kirigami.Theme.smallFont
            opacity: 0.7
            wrapMode: Text.WordWrap
        }
    }

    component Paragraph: Words {
        Layout.fillWidth: true
        wrapMode: Text.WordWrap
    }

    Component {
        id: setupPage

        Kirigami.ScrollablePage {
            id: setup

            // Where the questions are: "where", "shutdown" or "review"; after them what is shown
            // is how far the setup is.
            property string step: "where"
            readonly property string phase: monitor.setupPhase
            readonly property bool ended: phase === "done" || phase === "partly"
            // Opened to change when to shut down.
            property bool changing: false
            // The UPS is plugged into another computer: as the settings have it, until it is said here.
            property bool there: monitor.setting("local") !== "true"
            // What to check before the trial: with another computer, what is between the two as well.
            readonly property string proofNote: monitor.t(there ? "setup.proof_note_there" : "setup.proof_note")
            // The place of the UPS among those found.
            property int chosen: 0
            // When to shut down: "charge", "time", "low" or "never".
            property string when: "charge"
            // The list of those found is named for these to follow it: what they ask for is in no property.
            readonly property var plan: there || chosen >= monitor.found.length ? [] : monitor.setupPlan(chosen, when, level.value, after.value)
            readonly property bool guessed: !there && chosen < monitor.found.length && monitor.guessesCharge(chosen)

            function forward() {
                if (phase === "failed") {
                    monitor.resetSetup();
                    step = "where";
                } else if (ended) {
                    root.pageStack.layers.pop();
                } else if (step === "where") {
                    const offer = monitor.offered(there ? -1 : chosen, changing);
                    when = offer[0];
                    level.value = parseInt(offer[1]);
                    after.value = parseInt(offer[2]);
                    step = "shutdown";
                } else if (there) {
                    monitor.joinServer(server.text, when, level.value, after.value);
                } else if (step === "shutdown") {
                    step = "review";
                } else {
                    monitor.startSetup(chosen, when, level.value, after.value);
                }
            }

            // How it went, in words.
            function verdict() {
                return monitor.t(phase === "done" ? "setup.ready" : phase === "partly" ? "setup.partly" : "setup.failed");
            }

            // Has a screen reader say what is shown: the keyboard is on a button, away from what
            // is new. Of the work the message of Kirigami tells the start by itself.
            function tell() {
                if (phase === "working") {
                    return;
                }
                if (phase !== "") {
                    root.say(setup, [verdict(), monitor.setupProblem], true);
                } else if (step === "review") {
                    root.say(setup, [monitor.t("setup.review"), ...plan.slice(0, -1), monitor.t("setup.password")], true);
                } else if (step === "shutdown") {
                    root.say(setup, [monitor.t("setup.shutdown"), monitor.t("setup.shutdown_note")], true);
                } else {
                    root.say(setup, [monitor.t("setup.where"), monitor.t("setup.where_note")], true);
                }
            }

            title: monitor.t("setup.title")
            Component.onCompleted: {
                monitor.resetSetup();
                monitor.findUps();
                if (changing && phase === "" && monitor.found.length === 1) {
                    forward();
                } else {
                    tell();
                }
            }
            onStepChanged: tell()
            onPhaseChanged: tell()

            Connections {
                target: monitor

                function onFoundChanged() {
                    if (setup.step === "where" && setup.phase === "" && !setup.there) {
                        root.say(setup, [here.note]);
                    }
                }

                function onSetupStepChanged() {
                    if (setup.phase === "working") {
                        root.say(setup, [monitor.setupStep], true);
                    }
                }

                function onProofTextChanged() {
                    if (!setup.ended || monitor.proofText === "") {
                        return;
                    }
                    const starts = monitor.proof === "charging" || monitor.proof === "ready";
                    root.say(setup, starts ? [reading.text, monitor.t("setup.proof"), setup.proofNote, monitor.proofText] : [monitor.proofText]);
                }
            }

            // A UPS plugged in while the page is open shows up by itself.
            Timer {
                interval: 1500
                running: setup.step === "where" && setup.phase === ""
                repeat: true
                onTriggered: monitor.findUps()
            }

            footer: QQC2.ToolBar {
                visible: setup.phase !== "working"
                position: QQC2.ToolBar.Footer

                contentItem: RowLayout {
                    QQC2.Button {
                        visible: setup.phase === "" && setup.step !== "where"
                        icon.name: "go-previous"
                        text: monitor.t("setup.back")
                        Accessible.description: monitor.t("setup.back_note")
                        onClicked: setup.step = setup.step === "review" ? "shutdown" : "where"
                    }

                    Item {
                        Layout.fillWidth: true
                    }

                    QQC2.Button {
                        readonly property bool starts: setup.phase === "" && (setup.step === "review" || (setup.there && setup.step === "shutdown"))

                        highlighted: true
                        enabled: setup.phase !== "" || (setup.there ? server.text.trim() !== "" : setup.chosen < monitor.found.length)
                        icon.name: setup.ended ? "dialog-ok" : setup.phase === "failed" ? "view-refresh" : starts ? "run-build-configure" : "go-next"
                        text: monitor.t(setup.ended ? "setup.finish" : setup.phase === "failed" ? "setup.retry" : starts ? "setup.start" : "setup.next")
                        onClicked: setup.forward()
                    }
                }
            }

            ColumnLayout {
                spacing: Kirigami.Units.largeSpacing

                // Where the UPS is.
                ColumnLayout {
                    Layout.fillWidth: true
                    visible: setup.phase === "" && setup.step === "where"
                    spacing: Kirigami.Units.largeSpacing

                    Title {
                        Layout.fillWidth: true
                        wrapMode: Text.WordWrap
                        text: monitor.t("setup.where")
                    }

                    Paragraph {
                        text: monitor.t("setup.where_note")
                    }

                    Choice {
                        id: here

                        text: monitor.t("setup.here")
                        note: monitor.found.length === 0 ? monitor.t("setup.searching") : monitor.found.length === 1 ? root.fill(monitor.t("setup.found"), [monitor.found[0]]) : ""
                        checked: !setup.there
                        onChosen: setup.there = false
                    }

                    // With more than one, which.
                    QQC2.ComboBox {
                        Layout.fillWidth: true
                        Layout.leftMargin: Kirigami.Units.gridUnit * 2
                        visible: monitor.found.length > 1
                        enabled: !setup.there
                        Accessible.name: monitor.t("setup.here")
                        Accessible.description: displayText
                        model: monitor.found
                        onActivated: index => setup.chosen = index
                        onCountChanged: setup.chosen = Math.max(0, currentIndex)
                    }

                    Choice {
                        text: monitor.t("setup.there")
                        note: monitor.t("setup.there_note")
                        checked: setup.there
                        onChosen: {
                            setup.there = true;
                            server.forceActiveFocus();
                        }
                    }

                    QQC2.TextField {
                        id: server

                        Layout.fillWidth: true
                        Layout.leftMargin: Kirigami.Units.gridUnit * 2
                        visible: setup.there
                        Accessible.name: monitor.t("setup.server")
                        placeholderText: monitor.t("setup.server")
                        text: monitor.setting("local") === "true" ? "" : monitor.setting("host")
                        onAccepted: if (text.trim() !== "") {
                            setup.forward();
                        }
                    }

                    Paragraph {
                        visible: !setup.there && monitor.found.length === 0
                        text: monitor.t("setup.not_usb")
                        font: Kirigami.Theme.smallFont
                        opacity: 0.7
                    }
                }

                // When to shut down.
                ColumnLayout {
                    Layout.fillWidth: true
                    visible: setup.phase === "" && setup.step === "shutdown"
                    spacing: Kirigami.Units.largeSpacing

                    Title {
                        Layout.fillWidth: true
                        wrapMode: Text.WordWrap
                        text: monitor.t("setup.shutdown")
                    }

                    Paragraph {
                        text: monitor.t("setup.shutdown_note")
                    }

                    RowLayout {
                        Choice {
                            text: monitor.t("setup.at_charge")
                            note: setup.guessed ? monitor.t("setup.level_guessed") : ""
                            checked: setup.when === "charge"
                            onChosen: setup.when = "charge"
                        }

                        Amount {
                            id: level

                            Layout.alignment: Qt.AlignTop
                            label: monitor.t("setup.at_charge")
                            // Who sets the number means this choice.
                            onValueModified: setup.when = "charge"
                            from: parseInt(monitor.setting("min_shutdown_charge"))
                            to: parseInt(monitor.setting("max_shutdown_charge"))
                            stepSize: 5
                            value: 30
                            textFromValue: value => value + " %"
                            valueFromText: text => parseInt(text) || 30
                        }
                    }

                    RowLayout {
                        Choice {
                            text: monitor.t("setup.after_time")
                            checked: setup.when === "time"
                            onChosen: setup.when = "time"
                        }

                        Amount {
                            id: after

                            Layout.alignment: Qt.AlignTop
                            label: monitor.t("setup.after_time")
                            onValueModified: setup.when = "time"
                            from: 1
                            to: parseInt(monitor.setting("max_shutdown_time"))
                            value: 10
                            textFromValue: value => value + " min"
                            valueFromText: text => parseInt(text) || 10
                        }
                    }

                    Choice {
                        text: monitor.t("setup.at_low")
                        note: monitor.t("setup.at_low_note")
                        checked: setup.when === "low"
                        onChosen: setup.when = "low"
                    }

                    Choice {
                        text: monitor.t("setup.stay_on")
                        note: monitor.t("setup.stay_on_note")
                        checked: setup.when === "never"
                        onChosen: setup.when = "never"
                    }
                }

                // What is going to be done.
                ColumnLayout {
                    Layout.fillWidth: true
                    visible: setup.phase === "" && setup.step === "review"
                    spacing: Kirigami.Units.largeSpacing

                    Title {
                        Layout.fillWidth: true
                        wrapMode: Text.WordWrap
                        text: monitor.t("setup.review")
                    }

                    Repeater {
                        model: setup.plan.slice(0, -1)

                        QQC2.Control {
                            id: will

                            required property int index
                            required property string modelData

                            Layout.fillWidth: true
                            padding: Kirigami.Units.smallSpacing
                            activeFocusOnTab: true
                            Accessible.role: Accessible.ListItem
                            Accessible.name: modelData

                            background: FocusFrame {
                                visible: will.activeFocus
                            }

                            contentItem: RowLayout {
                                Words {
                                    Layout.alignment: Qt.AlignTop
                                    text: (will.index + 1) + "."
                                    Accessible.ignored: true
                                }

                                Paragraph {
                                    text: will.modelData
                                    Accessible.ignored: true
                                }
                            }
                        }
                    }

                    Paragraph {
                        text: monitor.t("setup.password")
                    }

                    Tick {
                        id: byHand

                        // Of a time on battery the command does a part only.
                        visible: setup.when !== "time"
                        text: monitor.t("setup.by_hand")
                    }

                    Copyable {
                        Layout.fillWidth: true
                        visible: byHand.visible && byHand.checked
                        font.family: "monospace"
                        text: setup.plan.length > 0 ? setup.plan[setup.plan.length - 1] : ""
                    }
                }

                // At work.
                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.topMargin: Kirigami.Units.gridUnit * 3
                    visible: setup.phase === "working"
                    spacing: Kirigami.Units.largeSpacing

                    QQC2.BusyIndicator {
                        Layout.alignment: Qt.AlignHCenter
                        running: visible
                        Accessible.ignored: true
                    }

                    Kirigami.PlaceholderMessage {
                        Layout.fillWidth: true
                        text: monitor.setupStep
                        explanation: monitor.t("setup.working_note")
                    }
                }

                // How it went.
                ColumnLayout {
                    Layout.fillWidth: true
                    visible: setup.ended || setup.phase === "failed"
                    spacing: Kirigami.Units.largeSpacing

                    Kirigami.Icon {
                        Layout.alignment: Qt.AlignHCenter
                        Layout.topMargin: Kirigami.Units.gridUnit
                        implicitWidth: Kirigami.Units.iconSizes.huge
                        implicitHeight: Kirigami.Units.iconSizes.huge
                        source: setup.phase === "done" ? "emblem-success" : setup.phase === "partly" ? "dialog-warning" : "dialog-error"
                    }

                    Title {
                        Layout.fillWidth: true
                        horizontalAlignment: Text.AlignHCenter
                        wrapMode: Text.WordWrap
                        text: setup.verdict()
                    }

                    Copyable {
                        Layout.fillWidth: true
                        visible: monitor.setupProblem !== ""
                        text: monitor.setupProblem
                    }

                    Paragraph {
                        id: reading

                        visible: setup.ended && monitor.phase === "ok"
                        horizontalAlignment: Text.AlignHCenter
                        text: monitor.status + (monitor.chargeText === "" ? "" : " · " + monitor.chargeText)
                    }

                    Kirigami.Separator {
                        Layout.fillWidth: true
                        visible: setup.ended
                    }

                    Title {
                        Layout.fillWidth: true
                        level: 2
                        visible: setup.ended
                        text: monitor.t("setup.proof")
                    }

                    Paragraph {
                        visible: setup.ended && monitor.proof !== "done"
                        text: setup.proofNote
                    }

                    Kirigami.InlineMessage {
                        Layout.fillWidth: true
                        visible: setup.ended && (monitor.phase === "ok" || monitor.proof === "deaf")
                        type: monitor.proof === "done" ? Kirigami.MessageType.Positive : monitor.proof === "out" || monitor.proof === "deaf" ? Kirigami.MessageType.Warning : Kirigami.MessageType.Information
                        text: monitor.proofText
                    }
                }
            }
        }
    }

    // ---------------------------
    //   Report
    // ---------------------------
    // The report for an issue: what it says, to be read first, and the button that saves it and
    // opens the page where a problem is told.
    Component {
        id: reportPage

        Kirigami.ScrollablePage {
            id: reporting

            title: monitor.t("report.title")

            Component.onCompleted: monitor.writeReport()

            Connections {
                target: monitor

                function onReportSavedChanged() {
                    if (monitor.reportSaved !== "") {
                        root.say(reporting, [monitor.reportSaved]);
                    }
                }
            }

            // Over the page, in sight however far it is scrolled.
            header: Kirigami.InlineMessage {
                position: Kirigami.InlineMessage.Position.Header
                visible: monitor.reportSaved !== ""
                text: monitor.reportSaved
            }

            footer: QQC2.ToolBar {
                position: QQC2.ToolBar.Footer

                contentItem: RowLayout {
                    Item {
                        Layout.fillWidth: true
                    }

                    QQC2.Button {
                        icon.name: "document-save"
                        text: monitor.t("report.save")
                        enabled: monitor.report !== ""
                        onClicked: {
                            if (monitor.saveReport()) {
                                Qt.openUrlExternally(monitor.about("issue_page"));
                            }
                        }
                    }
                }
            }

            ColumnLayout {
                spacing: Kirigami.Units.largeSpacing

                Paragraph {
                    text: monitor.t("report.note")
                }

                QQC2.TextArea {
                    Layout.fillWidth: true
                    Accessible.name: monitor.t("report.text")
                    readOnly: true
                    textFormat: TextEdit.PlainText
                    wrapMode: TextEdit.Wrap
                    font.family: "monospace"
                    text: monitor.report === "" ? monitor.t("report.writing") : monitor.report
                }
            }
        }
    }

    // ---------------------------
    //   Settings
    // ---------------------------
    // Asks again when to shut down, in the words of the guided setup.
    component ChangeShutdown: QQC2.Button {
        icon.name: "document-edit"
        text: monitor.t("settings.shutdown_change")
        Accessible.description: monitor.t("settings.shutdown_change_note")
        onClicked: root.changeShutdown()

        QQC2.ToolTip.text: monitor.t("settings.shutdown_change_note")
        QQC2.ToolTip.visible: hovered
        QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
    }

    Component {
        id: settingsPage

        Kirigami.ScrollablePage {
            id: settings

            // The styles of the tray icon, as the settings file writes them and as they are shown.
            readonly property var iconStyles: ["auto", "minimal", "light", "dark", "contrast"]
            // When this computer shuts down in a blackout, in the order the list shows them.
            readonly property var shutdowns: ["never", "charge", "runtime", "time", "fsd"]
            readonly property string shutdownChoice: shutdowns[shutdown.currentIndex] ?? "never"
            // What shutting it down is, in the order the list shows them.
            readonly property var shutdownActions: ["poweroff", "hibernate"]
            // The mode: the client of a server on the network, or this computer.
            property bool remote: monitor.setting("local") !== "true"
            // The model chosen; empty to let the models table tell it.
            property string chosenModel: monitor.setting("model")
            // The UPS chosen; empty for the first one the server lists.
            property string chosenUps: monitor.setting("ups")
            // The interface chosen: the advanced one, or the easy one.
            property bool advanced: monitor.setting("advanced") === "true"
            // How wide the fields are where there is room. A form takes the width of its longest
            // text before it wraps: with the notes as long as they are it would run off the page.
            readonly property real fieldWidth: Kirigami.Units.gridUnit * 20
            // Whether NUT shuts this computer down.
            readonly property bool byNut: monitor.setting("by_nut") === "true"
            // Whether the guided setup can ask again when to shut down. The easy interface then shows
            // when it is, and leaves the choice to that question.
            readonly property bool canAsk: monitor.setting("can_ask") === "true"
            readonly property bool asks: !advanced && !remote && canAsk && monitor.shutdown !== ""
            // Why the last save failed.
            property string failure: ""
            onFailureChanged: {
                if (failure !== "") {
                    root.say(settings, [failure]);
                }
            }

            // The models offered: the one chosen, those that fit the UPS, those searched for.
            readonly property var models: {
                const names = [];
                const add = name => {
                    if (name !== "" && !names.includes(name)) {
                        names.push(name);
                    }
                };
                add(chosenModel);
                monitor.candidates.forEach(add);
                monitor.search(modelSearch.text).forEach(add);
                return names;
            }
            // The UPSes offered: those of the server, and the one chosen when the server lacks it.
            readonly property var upses: {
                const names = Array.from(monitor.available);
                if (chosenUps !== "" && !names.includes(chosenUps)) {
                    names.push(chosenUps);
                }
                return names;
            }

            // What the page showed when it was opened: only what was changed since is saved, for the panel of
            // Plasma may have changed the rest meanwhile.
            property var opened: ({})

            function chosen() {
                return {
                    "host": remote ? host.text : "localhost",
                    "port": port.value,
                    "ups": chosenUps,
                    "interval": interval.value,
                    "notify": notify.checked,
                    "warn_runtime": warnRuntime.value,
                    "save_power": savePower.checked,
                    "shutdown": shutdownChoice,
                    "shutdown_charge": shutdownCharge.value,
                    "shutdown_runtime": shutdownRuntime.value,
                    "shutdown_time": shutdownTime.value,
                    "shutdown_action": shutdownActions[shutdownAction.currentIndex],
                    "autostart": autostart.checked,
                    "icon": iconStyles[iconStyle.currentIndex],
                    "model": chosenModel,
                    "advanced": advanced
                };
            }

            function save() {
                const now = chosen();
                const changed = Object.keys(now).filter(name => String(now[name]) !== String(opened[name]));
                failure = monitor.save(changed, changed.map(name => String(now[name])));
                if (failure === "") {
                    root.pageStack.layers.pop();
                }
            }

            title: monitor.t("window.settings")
            // Once every part of the page has its value: some take it as they are completed.
            Component.onCompleted: Qt.callLater(() => opened = chosen())

            // Over the page, in sight however far it is scrolled: the button that saves is at its foot.
            header: Kirigami.InlineMessage {
                position: Kirigami.InlineMessage.Position.Header
                type: Kirigami.MessageType.Error
                visible: settings.failure !== ""
                text: settings.failure
            }

            footer: QQC2.DialogButtonBox {
                QQC2.Button {
                    text: monitor.t("settings.save")
                    icon.name: "document-save"
                    enabled: !settings.remote || host.text.trim() !== ""
                    QQC2.DialogButtonBox.buttonRole: QQC2.DialogButtonBox.AcceptRole
                }

                QQC2.Button {
                    text: monitor.t("settings.cancel")
                    icon.name: "dialog-cancel"
                    QQC2.DialogButtonBox.buttonRole: QQC2.DialogButtonBox.RejectRole
                }

                onAccepted: settings.save()
                onRejected: root.pageStack.layers.pop()
            }

            ColumnLayout {
                spacing: Kirigami.Units.largeSpacing

                Kirigami.FormLayout {
                    Layout.fillWidth: true

                    QQC2.Button {
                        icon.name: "tools-wizard"
                        text: monitor.t("setup.open")
                        Accessible.description: monitor.t("setup.open_note")
                        onClicked: root.openPage("setup")

                        QQC2.ToolTip.text: monitor.t("setup.open_note")
                        QQC2.ToolTip.visible: hovered
                        QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                    }

                    QQC2.Button {
                        visible: monitor.canRepair()
                        icon.name: "document-revert"
                        text: monitor.t("repair.title")
                        Accessible.description: monitor.t("repair.open_note")
                        onClicked: root.askRepair()

                        QQC2.ToolTip.text: monitor.t("repair.open_note")
                        QQC2.ToolTip.visible: hovered
                        QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                    }

                    ColumnLayout {
                        Kirigami.FormData.label: monitor.t("settings.interface") + ":"
                        Kirigami.FormData.buddyFor: easy
                        Layout.preferredWidth: settings.fieldWidth
                        Layout.fillWidth: true

                        QQC2.RadioButton {
                            id: easy

                            text: monitor.t("settings.easy")
                            Accessible.description: monitor.t("settings.easy_note")
                            checked: !settings.advanced
                            onToggled: settings.advanced = !checked
                        }

                        Words {
                            Layout.fillWidth: true
                            leftPadding: easy.indicator.width + easy.spacing
                            text: monitor.t("settings.easy_note")
                            font: Kirigami.Theme.smallFont
                            opacity: 0.7
                            wrapMode: Text.WordWrap
                        }

                        QQC2.RadioButton {
                            id: advancedChoice

                            text: monitor.t("settings.advanced")
                            Accessible.description: monitor.t("settings.advanced_note")
                            checked: settings.advanced
                            onToggled: settings.advanced = checked
                        }

                        Words {
                            Layout.fillWidth: true
                            leftPadding: advancedChoice.indicator.width + advancedChoice.spacing
                            text: monitor.t("settings.advanced_note")
                            font: Kirigami.Theme.smallFont
                            opacity: 0.7
                            wrapMode: Text.WordWrap
                        }
                    }

                    Kirigami.Separator {
                        Kirigami.FormData.isSection: true
                    }

                    ColumnLayout {
                        Kirigami.FormData.label: monitor.t("settings.mode") + ":"
                        Kirigami.FormData.buddyFor: standalone
                        Layout.preferredWidth: settings.fieldWidth
                        Layout.fillWidth: true

                        QQC2.RadioButton {
                            id: standalone

                            text: monitor.t("settings.standalone")
                            Accessible.description: monitor.t("settings.standalone_note")
                            checked: !settings.remote
                            onToggled: settings.remote = !checked
                        }

                        Words {
                            Layout.fillWidth: true
                            leftPadding: standalone.indicator.width + standalone.spacing
                            text: monitor.t("settings.standalone_note")
                            font: Kirigami.Theme.smallFont
                            opacity: 0.7
                            wrapMode: Text.WordWrap
                        }

                        QQC2.RadioButton {
                            id: client

                            text: monitor.t("settings.client")
                            Accessible.description: monitor.t("settings.client_note")
                            checked: settings.remote
                            onToggled: settings.remote = checked
                        }

                        Words {
                            Layout.fillWidth: true
                            leftPadding: client.indicator.width + client.spacing
                            text: monitor.t("settings.client_note")
                            font: Kirigami.Theme.smallFont
                            opacity: 0.7
                            wrapMode: Text.WordWrap
                        }
                    }

                    QQC2.TextField {
                        id: host

                        Kirigami.FormData.label: monitor.t("settings.server") + ":"
                        Accessible.name: monitor.t("settings.server")
                        enabled: settings.remote
                        text: monitor.setting("local") === "true" ? "" : monitor.setting("host")
                        placeholderText: settings.remote ? monitor.t("settings.server_hint") : "localhost"
                    }

                    Amount {
                        id: port

                        label: monitor.t("settings.port")
                        visible: settings.advanced
                        from: 1
                        to: 65535
                        value: parseInt(monitor.setting("port"))
                        // A port is a number, not an amount: no thousands separator.
                        textFromValue: value => String(value)
                        valueFromText: text => parseInt(text) || 3493
                    }

                    QQC2.ComboBox {
                        Kirigami.FormData.label: monitor.t("settings.ups") + ":"
                        Accessible.name: monitor.t("settings.ups")
                        Accessible.description: displayText
                        visible: settings.advanced
                        Layout.preferredWidth: settings.fieldWidth
                        Layout.fillWidth: true
                        model: [monitor.t("settings.first")].concat(settings.upses)
                        currentIndex: settings.upses.indexOf(settings.chosenUps) + 1
                        onActivated: index => settings.chosenUps = index === 0 ? "" : settings.upses[index - 1]
                    }

                    Kirigami.Separator {
                        Kirigami.FormData.isSection: true
                        visible: settings.advanced
                    }

                    QQC2.ComboBox {
                        Kirigami.FormData.label: monitor.t("settings.model") + ":"
                        Accessible.name: monitor.t("settings.model")
                        Accessible.description: displayText
                        visible: settings.advanced
                        Layout.preferredWidth: settings.fieldWidth
                        Layout.fillWidth: true
                        model: [monitor.autoModel === "" ? monitor.t("settings.model_auto") : root.fill(monitor.t("settings.model_auto_found"), [monitor.autoModel])].concat(settings.models)
                        currentIndex: settings.models.indexOf(settings.chosenModel) + 1
                        onActivated: index => settings.chosenModel = index === 0 ? "" : settings.models[index - 1]
                    }

                    Kirigami.SearchField {
                        id: modelSearch

                        Layout.preferredWidth: settings.fieldWidth
                        Layout.fillWidth: true
                        visible: settings.advanced
                        placeholderText: monitor.t("settings.model_search")
                    }

                    Kirigami.Separator {
                        Kirigami.FormData.isSection: true
                    }

                    RowLayout {
                        Kirigami.FormData.label: monitor.t("shutdown.label") + ":"
                        Kirigami.FormData.buddyFor: easyChange
                        Layout.preferredWidth: settings.fieldWidth
                        Layout.fillWidth: true
                        visible: settings.asks

                        Words {
                            Layout.fillWidth: true
                            text: monitor.shutdown
                            wrapMode: Text.WordWrap
                        }

                        ChangeShutdown {
                            id: easyChange
                        }
                    }

                    ColumnLayout {
                        Kirigami.FormData.label: monitor.t("settings.shutdown") + ":"
                        Kirigami.FormData.buddyFor: shutdown
                        Layout.preferredWidth: settings.fieldWidth
                        Layout.fillWidth: true
                        visible: !settings.asks

                        QQC2.ComboBox {
                            id: shutdown

                            Accessible.name: monitor.t("settings.shutdown")
                            Accessible.description: displayText
                            Layout.fillWidth: true
                            model: [settings.byNut ? monitor.setting("nut_choice") : monitor.t("settings.shutdown_never"), monitor.t("settings.shutdown_charge"), monitor.t("settings.shutdown_runtime"), monitor.t("settings.shutdown_time"), monitor.t("settings.shutdown_fsd")]
                            Component.onCompleted: currentIndex = Math.max(0, settings.shutdowns.indexOf(monitor.setting("shutdown")))
                            // The icon does it: without it at the next login, nothing would.
                            onActivated: index => autostart.checked = autostart.checked || index > 0
                        }

                        ChangeShutdown {
                            visible: settings.byNut && settings.canAsk && settings.shutdownChoice === "never"
                        }

                        Words {
                            Layout.fillWidth: true
                            visible: settings.byNut && settings.shutdownChoice !== "never"
                            text: monitor.setting("nut_too")
                            font: Kirigami.Theme.smallFont
                            wrapMode: Text.WordWrap
                        }

                        Words {
                            Layout.fillWidth: true
                            visible: settings.shutdownChoice !== "never" || settings.byNut
                            text: settings.shutdownChoice === "never" ? monitor.t("settings.shutdown_by_nut") : settings.shutdownChoice === "fsd" ? monitor.t("settings.shutdown_fsd_note") : monitor.t("settings.shutdown_limit_note")
                            font: Kirigami.Theme.smallFont
                            opacity: 0.7
                            wrapMode: Text.WordWrap
                        }
                    }

                    Amount {
                        id: shutdownCharge

                        label: monitor.t("settings.shutdown_level")
                        visible: !settings.asks && settings.shutdownChoice === "charge"
                        from: parseInt(monitor.setting("min_shutdown_charge"))
                        to: parseInt(monitor.setting("max_shutdown_charge"))
                        stepSize: 5
                        value: parseInt(monitor.setting("shutdown_charge"))
                        textFromValue: value => value + " %"
                        valueFromText: text => parseInt(text) || 30
                    }

                    Amount {
                        id: shutdownRuntime

                        label: monitor.t("settings.shutdown_left")
                        visible: !settings.asks && settings.shutdownChoice === "runtime"
                        from: 1
                        to: parseInt(monitor.setting("max_shutdown_runtime"))
                        value: parseInt(monitor.setting("shutdown_runtime"))
                        textFromValue: value => value + " min"
                        valueFromText: text => parseInt(text) || 1
                    }

                    Amount {
                        id: shutdownTime

                        label: monitor.t("settings.shutdown_after")
                        visible: !settings.asks && settings.shutdownChoice === "time"
                        from: 1
                        to: parseInt(monitor.setting("max_shutdown_time"))
                        value: parseInt(monitor.setting("shutdown_time"))
                        textFromValue: value => value + " min"
                        valueFromText: text => parseInt(text) || 1
                    }

                    ColumnLayout {
                        Kirigami.FormData.label: monitor.t("settings.shutdown_action") + ":"
                        Kirigami.FormData.buddyFor: shutdownAction
                        Layout.preferredWidth: settings.fieldWidth
                        Layout.fillWidth: true
                        visible: !settings.asks && settings.shutdownChoice !== "never"

                        QQC2.ComboBox {
                            id: shutdownAction

                            Accessible.name: monitor.t("settings.shutdown_action")
                            Accessible.description: displayText
                            Layout.fillWidth: true
                            model: [monitor.t("settings.shutdown_poweroff"), monitor.t("settings.shutdown_hibernate")]
                            Component.onCompleted: currentIndex = Math.max(0, settings.shutdownActions.indexOf(monitor.setting("shutdown_action")))
                        }

                        Words {
                            Layout.fillWidth: true
                            visible: settings.shutdownActions[shutdownAction.currentIndex] === "hibernate"
                            text: monitor.t("settings.shutdown_hibernate_note")
                            font: Kirigami.Theme.smallFont
                            opacity: 0.7
                            wrapMode: Text.WordWrap
                        }

                        QQC2.Button {
                            icon.name: "system-run"
                            text: monitor.t("settings.shutdown_try")
                            onClicked: trial.text = monitor.tryShutdown(settings.shutdownActions[shutdownAction.currentIndex])
                        }

                        Words {
                            id: trial

                            Layout.fillWidth: true
                            text: monitor.t("settings.shutdown_try_note")
                            font: Kirigami.Theme.smallFont
                            opacity: 0.7
                            wrapMode: Text.WordWrap
                        }
                    }

                    // The other way: NUT's own service, set up by a command the user runs.
                    ColumnLayout {
                        Kirigami.FormData.label: monitor.t("upsmon.title") + ":"
                        Kirigami.FormData.buddyFor: upsmonRow
                        Layout.preferredWidth: settings.fieldWidth
                        Layout.fillWidth: true
                        visible: settings.advanced && !settings.remote

                        RowLayout {
                            id: upsmonRow

                            Layout.fillWidth: true

                            QQC2.TextField {
                                id: upsmonCommand

                                Accessible.name: monitor.t("upsmon.title")
                                Layout.fillWidth: true
                                readOnly: true
                                text: monitor.setting("upsmon_command")
                                font.family: "monospace"
                            }

                            QQC2.Button {
                                icon.name: "edit-copy"
                                text: monitor.t("upsmon.copy")
                                display: QQC2.AbstractButton.IconOnly
                                onClicked: {
                                    upsmonCommand.selectAll();
                                    upsmonCommand.copy();
                                    upsmonNote.text = monitor.t("upsmon.copied");
                                }

                                QQC2.ToolTip.text: text
                                QQC2.ToolTip.visible: hovered
                                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                            }
                        }

                        Words {
                            id: upsmonNote

                            Layout.fillWidth: true
                            text: monitor.t("upsmon.note")
                            font: Kirigami.Theme.smallFont
                            opacity: 0.7
                            wrapMode: Text.WordWrap
                        }
                    }

                    Kirigami.Separator {
                        Kirigami.FormData.isSection: true
                    }

                    Amount {
                        id: interval

                        label: monitor.t("settings.interval")
                        visible: settings.advanced
                        from: 1
                        to: 300
                        value: parseInt(monitor.setting("interval"))
                        textFromValue: value => value + " s"
                        valueFromText: text => parseInt(text) || 5
                    }

                    QQC2.ComboBox {
                        id: iconStyle

                        Kirigami.FormData.label: monitor.t("settings.icon") + ":"
                        Accessible.name: monitor.t("settings.icon")
                        Accessible.description: displayText
                        Layout.preferredWidth: settings.fieldWidth
                        Layout.fillWidth: true
                        model: [monitor.t("settings.icon_auto"), monitor.t("settings.icon_minimal"), monitor.t("settings.icon_light"), monitor.t("settings.icon_dark"), monitor.t("settings.icon_contrast")]
                        Component.onCompleted: currentIndex = Math.max(0, settings.iconStyles.indexOf(monitor.setting("icon")))
                    }

                    Tick {
                        id: notify

                        text: monitor.t("settings.notify")
                        checked: monitor.setting("notify") === "true"
                    }

                    Amount {
                        id: warnRuntime

                        label: monitor.t("settings.warn_runtime")
                        visible: settings.advanced
                        enabled: notify.checked
                        from: 0
                        to: parseInt(monitor.setting("max_warn_runtime"))
                        value: parseInt(monitor.setting("warn_runtime"))
                        textFromValue: value => value === 0 ? monitor.t("settings.warn_never") : value + " min"
                        valueFromText: text => parseInt(text) || 0
                    }

                    Tick {
                        id: savePower

                        text: monitor.t("settings.save_power")
                        checked: monitor.setting("save_power") === "true"
                    }

                    Tick {
                        id: autostart

                        text: monitor.t("settings.autostart")
                        checked: monitor.setting("autostart") === "true"
                    }
                }
            }
        }
    }
}
