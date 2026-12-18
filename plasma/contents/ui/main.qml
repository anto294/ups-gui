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

    Plasmoid.title: root.ups.title ?? "UPS Monitor"
    Plasmoid.icon: root.ups.icon ?? "battery-missing"
    // Always in sight, as the icon was: in front of the others while there is something to see to.
    Plasmoid.status: root.ups.urgent ? PlasmaCore.Types.NeedsAttentionStatus : PlasmaCore.Types.ActiveStatus
    toolTipMainText: root.ups.tooltip ?? Plasmoid.title
    toolTipSubText: root.ups.tooltipSub ?? ""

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

        onNewData: (source, data) => {
            if (data["exit code"] !== 0) {
                return;
            }
            try {
                const first = !root.known;
                root.ups = JSON.parse(data.stdout);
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
        onNewData: source => disconnectSource(source)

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

            Item {
                Layout.fillHeight: true
            }
        }

        footer: PlasmaExtras.PlasmoidHeading {
            position: PlasmaComponents3.ToolBar.Footer
            visible: root.known

            contentItem: RowLayout {
                spacing: Kirigami.Units.smallSpacing

                Item {
                    Layout.fillWidth: true
                }
                PlasmaComponents3.Button {
                    text: root.ups.stop ?? ""
                    icon.name: "dialog-cancel"
                    visible: root.ups.counting === true
                    onClicked: runner.run("ups-gui --stop")
                }
                PlasmaComponents3.Button {
                    text: root.ups.open ?? ""
                    icon.name: "io.github.anto294.ups-gui"
                    onClicked: root.open("")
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
