/*
    The panel of ups-gui in the system tray of Plasma, beside the battery and the network.

    It only draws: what it shows comes from ups-gui, which reads the UPS, in the words of the user's
    language and with the name of the icon. Plasma loads it while ups-gui runs, and takes it away
    when ups-gui ends.

    SPDX-License-Identifier: GPL-3.0-or-later
*/
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.extras as PlasmaExtras
import org.kde.plasma.plasma5support as P5Support
import org.kde.plasma.plasmoid

PlasmoidItem {
    id: root

    // What ups-gui shows, as `ups-gui --status` prints it; empty until it first answers.
    property var ups: ({})
    readonly property bool known: root.ups.heading !== undefined

    // A command of ups-gui failed: a switch that was pressed did nothing.
    signal refused

    Plasmoid.title: root.ups.title ?? "UPS Monitor"
    Plasmoid.icon: root.ups.icon ?? "battery-missing"
    // Always in sight, as the icon was: in front of the others while there is something to see to.
    Plasmoid.status: root.ups.urgent ? PlasmaCore.Types.NeedsAttentionStatus : PlasmaCore.Types.ActiveStatus
    toolTipMainText: root.ups.tooltip ?? Plasmoid.title
    toolTipSubText: root.ups.tooltipSub ?? ""
    toolTipTextFormat: Text.PlainText

    switchWidth: Kirigami.Units.gridUnit * 10
    switchHeight: Kirigami.Units.gridUnit * 10

    LayoutMirroring.enabled: Application.layoutDirection === Qt.RightToLeft
    LayoutMirroring.childrenInherit: true

    P5Support.DataSource {
        id: reader

        engine: "executable"
        connectedSources: ["ups-gui --status"]
        // ups-gui reads the UPS every few seconds, and writes only what changes.
        interval: 2000

        // What was read last: the same again changes nothing, and is not taken apart.
        property string last: ""

        onNewData: (source, data) => {
            if (data["exit code"] !== 0 || data.stdout === reader.last) {
                return;
            }
            try {
                const first = !root.known;
                root.ups = JSON.parse(data.stdout);
                reader.last = data.stdout;
                if (first) {
                    // For who looks into a problem, with the debug messages of QML on.
                    console.debug("ups-gui: the state is read");
                }
            } catch (error) {
                // One read while the file was being replaced: the next one is whole.
            }
        }
    }

    P5Support.DataSource {
        id: runner

        engine: "executable"
        onNewData: (source, data) => {
            disconnectSource(source);
            if (data["exit code"] !== 0) {
                root.refused();
            }
        }

        // Runs a command of ups-gui. The window stays with the command that opened it: a number
        // after it, a comment to the shell, makes each command a new one, so that the button
        // brings forward a window that is open already.
        function run(command: string): void {
            connectSource(`${command} # ${Date.now()}`);
        }
    }

    function open(page: string): void {
        runner.run(page ? `ups-gui --page=${page}` : "ups-gui");
        root.expanded = false;
    }

    fullRepresentation: PlasmaExtras.Representation {
        Layout.minimumWidth: Kirigami.Units.gridUnit * 14
        Layout.preferredWidth: Kirigami.Units.gridUnit * 20
        Layout.maximumWidth: Kirigami.Units.gridUnit * 40
        Layout.minimumHeight: Kirigami.Units.gridUnit * 6
        Layout.preferredHeight: implicitHeight

        contentItem: ColumnLayout {
            spacing: Kirigami.Units.smallSpacing

            PlasmaComponents3.BusyIndicator {
                Layout.alignment: Qt.AlignCenter
                visible: !root.known
                running: visible
            }

            RowLayout {
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.smallSpacing
                spacing: Kirigami.Units.gridUnit
                visible: root.known

                Kirigami.Icon {
                    Layout.alignment: Qt.AlignTop
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                    source: Plasmoid.icon
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 0

                    RowLayout {
                        spacing: Kirigami.Units.smallSpacing

                        PlasmaComponents3.Label {
                            Layout.fillWidth: true
                            text: root.ups.heading ?? ""
                            textFormat: Text.PlainText
                            elide: Text.ElideRight
                        }
                        PlasmaComponents3.Label {
                            text: root.ups.state ?? ""
                            textFormat: Text.PlainText
                            visible: text !== ""
                            opacity: 0.75
                        }
                        PlasmaComponents3.Label {
                            text: root.ups.chargeText ?? ""
                            textFormat: Text.PlainText
                            visible: text !== ""
                        }
                    }

                    PlasmaComponents3.ProgressBar {
                        Layout.fillWidth: true
                        Layout.topMargin: Kirigami.Units.smallSpacing
                        Layout.bottomMargin: Kirigami.Units.smallSpacing
                        from: 0
                        to: 100
                        value: root.ups.charge ?? 0
                        visible: root.ups.charge !== undefined && root.ups.charge !== null
                        Accessible.name: root.ups.chargeText ?? ""
                    }

                    // What the state means, in the easy interface; or why the UPS cannot be reached.
                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        text: root.ups.note ?? ""
                        textFormat: Text.PlainText
                        wrapMode: Text.WordWrap
                        visible: text !== ""
                        opacity: 0.75
                    }

                    Repeater {
                        model: root.ups.rows ?? []

                        delegate: RowLayout {
                            required property var modelData

                            Layout.fillWidth: true
                            spacing: Kirigami.Units.smallSpacing

                            PlasmaComponents3.Label {
                                Layout.fillWidth: true
                                text: parent.modelData.label
                                textFormat: Text.PlainText
                                font: Kirigami.Theme.smallFont
                                wrapMode: Text.WordWrap
                                opacity: 0.75
                            }
                            PlasmaComponents3.Label {
                                text: parent.modelData.value
                                textFormat: Text.PlainText
                                font: Kirigami.Theme.smallFont
                                opacity: 0.75
                            }
                        }
                    }

                    // The power saver held, a shutdown that will not come.
                    Repeater {
                        model: root.ups.notes ?? []

                        delegate: PlasmaComponents3.Label {
                            required property string modelData

                            Layout.fillWidth: true
                            Layout.topMargin: Kirigami.Units.smallSpacing
                            text: modelData
                            textFormat: Text.PlainText
                            wrapMode: Text.WordWrap
                            font: Kirigami.Theme.smallFont
                            color: Kirigami.Theme.neutralTextColor
                        }
                    }
                }
            }

            // The power the devices draw from the UPS, an item of its own below the battery, as the
            // panel of the battery has one for each: the more, the sooner the battery ends.
            RowLayout {
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.smallSpacing
                spacing: Kirigami.Units.gridUnit
                visible: root.known && root.ups.load !== undefined && root.ups.load !== null

                Kirigami.Icon {
                    Layout.alignment: Qt.AlignTop
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                    source: "speedometer"
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 0

                    RowLayout {
                        spacing: Kirigami.Units.smallSpacing

                        PlasmaComponents3.Label {
                            Layout.fillWidth: true
                            text: root.ups.loadLabel ?? ""
                            textFormat: Text.PlainText
                            elide: Text.ElideRight
                        }
                        PlasmaComponents3.Label {
                            text: root.ups.loadText ?? ""
                            textFormat: Text.PlainText
                        }
                    }
                    PlasmaComponents3.ProgressBar {
                        Layout.fillWidth: true
                        Layout.topMargin: Kirigami.Units.smallSpacing
                        Layout.bottomMargin: Kirigami.Units.smallSpacing
                        from: 0
                        to: 100
                        value: root.ups.load ?? 0
                        Accessible.name: `${root.ups.loadLabel ?? ""} ${root.ups.loadText ?? ""}`
                    }
                }
            }

            // What the panel turns on and off at once, as the settings do.
            Kirigami.Separator {
                Layout.fillWidth: true
                Layout.topMargin: Kirigami.Units.smallSpacing
                visible: root.known
            }
            Repeater {
                model: root.known ? (root.ups.switches ?? []) : []

                delegate: RowLayout {
                    id: row

                    required property var modelData

                    Layout.fillWidth: true
                    Layout.leftMargin: Kirigami.Units.smallSpacing
                    Layout.rightMargin: Kirigami.Units.smallSpacing
                    spacing: Kirigami.Units.gridUnit

                    Kirigami.Icon {
                        Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                        Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                        source: row.modelData.option === "--notify" ? "notifications" : "battery-profile-powersave"
                    }
                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        text: row.modelData.label
                        textFormat: Text.PlainText
                        wrapMode: Text.WordWrap
                    }
                    PlasmaComponents3.Switch {
                        id: toggle

                        checked: row.modelData.on
                        Accessible.name: row.modelData.label
                        onToggled: runner.run(`ups-gui ${row.modelData.option}=${checked ? "on" : "off"}`)

                        // Back to what the setting is: that did not change, and would not move it by itself.
                        Connections {
                            target: root

                            function onRefused() {
                                toggle.checked = Qt.binding(() => row.modelData.on);
                            }
                        }
                    }
                }
            }

            Item {
                Layout.fillHeight: true
            }
        }

        // The button that opens the window is in the heading, where the system tray puts the
        // actions of the menu: here only the one that stops a shutdown, while it counts down.
        footer: PlasmaExtras.PlasmoidHeading {
            position: PlasmaComponents3.ToolBar.Footer
            visible: root.ups.counting === true

            contentItem: RowLayout {
                spacing: Kirigami.Units.smallSpacing

                Item {
                    Layout.fillWidth: true
                }
                PlasmaComponents3.Button {
                    text: root.ups.stop ?? ""
                    icon.name: "dialog-cancel"
                    onClicked: runner.run("ups-gui --stop")
                }
            }
        }
    }

    PlasmaCore.Action {
        id: configureAction

        text: root.ups.configure ?? ""
        icon.name: "configure"
        onTriggered: root.open("settings")
    }

    Plasmoid.contextualActions: [
        PlasmaCore.Action {
            text: root.ups.open ?? ""
            icon.name: "io.github.anto294.ups-gui"
            visible: root.known
            onTriggered: root.open("")
        }
    ]

    Component.onCompleted: Plasmoid.setInternalAction("configure", configureAction)
}
