import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts

import org.lightaccretor.preview

ApplicationWindow {
    id: mainWindow

    width: 1400
    height: 800
    minimumWidth: 640
    minimumHeight: 400
    visible: true
    title: qsTr("Preview prototype")

    Preview {
        id: preview
    }

    Component.onCompleted: preview.start()

    FileDialog {
        id: fileDialog
        title: qsTr("Open an image")
        nameFilters: [
            qsTr("Images (*.png *.jpg *.jpeg *.jxl *.avif *.webp)"),
            qsTr("All files (*)")
        ]
        onAccepted: preview.openFileUrl(selectedFile.toString())
    }

    header: ToolBar {
        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 8
            anchors.rightMargin: 8
            spacing: 8

            Button {
                text: qsTr("Open…")
                onClicked: fileDialog.open()
            }
            Label { text: qsTr("Profile") }
            ComboBox {
                id: profileBox
                model: preview.profiles
                currentIndex: preview.profileIndex
                implicitContentWidthPolicy: ComboBox.WidestText
                onActivated: index => preview.selectProfile(index)
            }
            Label { text: qsTr("Output") }
            ComboBox {
                id: outputBox
                model: preview.outputs
                currentIndex: preview.outputIndex
                implicitContentWidthPolicy: ComboBox.WidestText
                onActivated: index => preview.selectOutput(index)
            }
            BusyIndicator {
                running: preview.busy
                visible: preview.busy
                implicitHeight: 24
                implicitWidth: 24
            }
            Label {
                Layout.fillWidth: true
                elide: Text.ElideMiddle
                text: preview.status
                color: preview.isError ? "#c42b1c" : palette.windowText
            }
        }
    }

    // One preview area: an empty item, for now, that reports its size in
    // device pixels. Task 2 puts a native surface in it.
    component PreviewArea: ColumnLayout {
        id: area
        property int index
        property string heading
        property string info

        spacing: 4

        Label {
            text: area.heading
            font.bold: true
        }
        Label {
            Layout.fillWidth: true
            text: area.info === "" ? qsTr("(nothing)") : area.info
            wrapMode: Text.Wrap
            // Two lines, so that the area doesn't move when the text arrives.
            Layout.preferredHeight: fontMetrics.height * 2 + 4
            FontMetrics { id: fontMetrics }
        }
        Item {
            id: surface
            Layout.fillWidth: true
            Layout.fillHeight: true

            // The size the preview draws at: device pixels of the screen the
            // window is on.
            function report() {
                const dpr = Screen.devicePixelRatio
                preview.setAreaSize(area.index, Math.round(width * dpr), Math.round(height * dpr))
            }
            onWidthChanged: report()
            onHeightChanged: report()
            Screen.onDevicePixelRatioChanged: report()
            Component.onCompleted: report()

            Rectangle {
                anchors.fill: parent
                color: "transparent"
                border.color: palette.mid
                border.width: 1
            }
            Label {
                anchors.centerIn: parent
                color: palette.mid
                text: Math.round(surface.width * Screen.devicePixelRatio) + " × "
                    + Math.round(surface.height * Screen.devicePixelRatio) + " px ("
                    + Screen.devicePixelRatio + "×)"
            }
        }
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: 8
        spacing: 8

        PreviewArea {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredWidth: 1
            index: 0
            heading: qsTr("Source image")
            info: preview.sourceInfo
        }
        PreviewArea {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredWidth: 1
            index: 1
            heading: qsTr("Result")
            info: preview.resultInfo
        }
    }
}
