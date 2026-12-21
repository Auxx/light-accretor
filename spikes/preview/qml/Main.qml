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

    // Raised once the native surfaces exist, so the areas report their place.
    signal surfacesAttached()

    Component.onCompleted: {
        preview.attachSurfaces(contentItem)
        surfacesAttached()
        preview.start()
    }

    // The native surfaces go while their parent window still exists
    // (Kinoteka, problem 5).
    onClosing: preview.shutdown()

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
            // window is on. The native surface (Task 2) also needs the place,
            // relative to the window, so any move of the item or an ancestor
            // reports again.
            // The window's ratio, not the screen's: on Wayland with fractional
            // scaling the screen reports the integer wl_output scale (2 at
            // 150 %), the window the real one (Linux Task 2).
            function dpr() {
                return mainWindow.devicePixelRatio || Screen.devicePixelRatio
            }
            function report() {
                const dpr = surface.dpr()
                const w = Math.round(width * dpr)
                const h = Math.round(height * dpr)
                preview.setAreaSize(area.index, w, h)
                const p = surface.mapToItem(null, 0, 0)
                preview.setAreaGeometry(area.index, Math.round(p.x * dpr), Math.round(p.y * dpr), w, h)
            }
            onXChanged: report()
            onYChanged: report()
            onWidthChanged: report()
            onHeightChanged: report()
            Screen.onDevicePixelRatioChanged: report()
            Component.onCompleted: report()
            Connections {
                target: area
                function onXChanged() { surface.report() }
                function onYChanged() { surface.report() }
            }
            Connections {
                target: mainWindow
                function onWidthChanged() { surface.report() }
                function onHeightChanged() { surface.report() }
                function onSurfacesAttached() { surface.report() }
                function onDevicePixelRatioChanged() { surface.report() }
            }

            // W7: a menu over the native surface. The surface lets the mouse
            // through, and the menu is its own window (Popup.Window), without
            // transitions (Kinoteka, problem 1).
            MouseArea {
                anchors.fill: parent
                acceptedButtons: Qt.RightButton
                onClicked: mouse => {
                    menuAnchor.x = mouse.x
                    menuAnchor.y = mouse.y
                    areaMenu.popup(menuAnchor, 0, 0)
                }
            }
            // The menu's parent, moved to the click. On Wayland Qt ignores the
            // position given to a Popup.Window menu and opens it at the
            // bottom left of its parent item: with the whole area as the
            // parent, under the window (Linux Task 4).
            Item {
                id: menuAnchor
                width: 1
                height: 1
                Menu {
                    id: areaMenu
                    objectName: "areaMenu" + area.index
                    popupType: Popup.Window
                    enter: null
                    exit: null
                    MenuItem { text: qsTr("Fit (dummy)") }
                    MenuItem { text: qsTr("Actual size (dummy)") }
                    MenuSeparator {}
                    MenuItem { text: qsTr("Copy (dummy)") }
                }
            }

            Rectangle {
                anchors.fill: parent
                color: "transparent"
                border.color: palette.mid
                border.width: 1
            }
            Label {
                anchors.centerIn: parent
                color: palette.mid
                text: Math.round(surface.width * surface.dpr()) + " × "
                    + Math.round(surface.height * surface.dpr()) + " px ("
                    + surface.dpr() + "×)"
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
