import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Panel.js" as Panel

BarWidget {
  id: root
  moduleName: "phren0logy.dashtext"
  implicitWidth: buttons.implicitWidth
  implicitHeight: buttons.implicitHeight
  property int count: -1
  property bool popupOpen: false
  property bool menuReady: false
  property var drafts: []
  property bool failed: false
  readonly property bool showTitles: setting("showTitles", true) === true

  function close() { popupOpen = false }
  function launch(args) {
    close()
    Quickshell.execDetached(["dashtext"].concat(args))
  }
  function refresh() {
    if (bar && !counter.running) counter.running = true
  }
  onPopupOpenChanged: {
    menuReady = false
    deadline.stop()
    if (!popupOpen && !popup.visible) drafts = []
    if (popupOpen) {
      failed = false
      refresh()
      if (showTitles) {
        deadline.start()
        titles.running = true
      } else {
        showMenu()
      }
    }
  }
  onShowTitlesChanged: if (!showTitles) drafts = []

  // Size the Wayland popup once the rows are laid out. A slow library
  // must never hold up the three main actions.
  function showMenu() {
    if (!popupOpen) return
    deadline.stop()
    column.forceLayout()
    menuReady = true
  }
  Timer { id: deadline; interval: 80; onTriggered: root.showMenu() }

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("i18n") }
  Timer {
    interval: 30000
    running: !!root.bar && root.visible && !root.underFullscreen && root.setting("autoRefresh", true) === true
    repeat: true
    triggeredOnStart: true
    onTriggered: root.refresh()
  }
  Process {
    id: counter
    command: ["dashtext", "list", "--inbox-count"]
    stdout: StdioCollector {
      onStreamFinished: root.count = /^[0-9]{1,9}$/.test(text.trim()) ? Number(text.trim()) : -1
    }
    onExited: function(code) { if (code !== 0) root.count = -1 }
  }
  Process {
    id: titles
    command: ["dashtext", "list", "--panel"]
    stdout: StdioCollector {
      onStreamFinished: {
        if (!root.popupOpen || !root.showTitles) return
        const items = Panel.rows(text)
        root.failed = items === null
        root.drafts = items || []
        Qt.callLater(root.showMenu)
      }
    }
    onExited: function(code) { if (code !== 0) root.failed = true }
  }

  Grid {
    id: buttons
    anchors.centerIn: parent
    columns: root.vertical ? 1 : 2
    WidgetButton {
      bar: root.bar
      text: "󱉴" + (root.count < 0 ? "" : (root.vertical ? "\n" : " ") + Commons.I18n.formatNumber(root.count))
      tooltipText: strings.t("tooltip")
      horizontalMargin: 5
      onPressed: function(button) {
        if (button === Qt.RightButton) root.launch(["capture"])
        else if (button === Qt.MiddleButton) root.launch(["omarchy", "search"])
        else root.launch(["inbox"])
      }
    }
    WidgetButton {
      bar: root.bar
      horizontalMargin: 4
      text: "󰅀"
      textRotation: root.popupOpen ? 180 : 0
      foreground: root.popupOpen ? Commons.Color.accent : (bar ? bar.barForeground : Commons.Color.foreground)
      Behavior on textRotation {
        NumberAnimation { duration: Style.duration(125); easing.type: Easing.Bezier; easing.bezierCurve: Style.easeOut }
      }
      tooltipText: strings.t("menu")
      onPressed: root.popupOpen = !root.popupOpen
    }
  }

  PopupCard {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen && root.menuReady
    // Hold the layout steady through the shell’s closing fade.
    onVisibleChanged: if (!visible) root.drafts = []
    contentWidth: popup.fittedContentWidth(Style.space(330))
    contentHeight: popup.fittedContentHeight(column.implicitHeight)

    Column {
      id: column
      width: parent.width
      spacing: Style.space(2)
      component MenuEntry: Rectangle {
        id: entry
        required property string label
        property string glyph: ""
        signal picked()
        width: parent.width
        height: Style.spacing.popupRowHeight
        radius: Style.cornerRadius
        color: hit.containsMouse ? Style.hoverFill : "transparent"
        property real reveal: hit.containsMouse ? 1 : 0
        Behavior on reveal {
          NumberAnimation {
            duration: Style.duration(hit.containsMouse ? 110 : 80)
            easing.type: Easing.Bezier
            easing.bezierCurve: Style.easeOut
          }
        }
        Rectangle {
          anchors.left: parent.left
          anchors.verticalCenter: parent.verticalCenter
          width: Style.space(2)
          height: parent.height * 0.68 * entry.reveal
          opacity: entry.reveal
          color: Commons.Color.accent
        }
        Text {
          anchors.left: parent.left
          anchors.leftMargin: Style.spacing.controlPaddingX
          anchors.verticalCenter: parent.verticalCenter
          textFormat: Text.PlainText
          text: entry.glyph
          color: Commons.Color.accent
          font.family: Style.font.family
          font.pixelSize: Style.font.subtitle
        }
        Text {
          anchors.fill: parent
          leftPadding: Style.spacing.controlPaddingX + (entry.glyph ? Style.space(24) : 0)
          rightPadding: Style.spacing.controlPaddingX
          verticalAlignment: Text.AlignVCenter
          textFormat: Text.PlainText
          text: entry.label
          elide: Text.ElideRight
          color: Commons.Color.popups.text
          font.family: Style.font.family
          font.pixelSize: Style.font.body
        }
        MouseArea {
          id: hit
          anchors.fill: parent
          hoverEnabled: true
          cursorShape: Qt.PointingHandCursor
          onClicked: entry.picked()
        }
      }
      MenuEntry { glyph: "󱞂"; label: strings.t("capture"); onPicked: root.launch(["capture"]) }
      MenuEntry { glyph: "󰃶"; label: strings.t("daily"); onPicked: root.launch(["daily"]) }
      MenuEntry { glyph: "󰍉"; label: strings.t("search"); onPicked: root.launch(["omarchy", "search"]) }

      component Caption: Text {
        width: parent.width
        topPadding: Style.space(8)
        leftPadding: Style.spacing.controlPaddingX
        textFormat: Text.PlainText
        color: Commons.Color.accent
        font.capitalization: Font.AllUppercase
        font.family: Style.font.family
        font.pixelSize: Style.font.caption
        font.bold: true
      }
      Caption {
        visible: root.showTitles && !root.drafts.length
        text: strings.t(root.failed ? "unavailable" : titles.running ? "loading" : "empty")
      }
      Repeater {
        model: [true, false]
        delegate: Column {
          id: section
          required property bool modelData
          width: column.width
          readonly property var items: root.drafts.filter(item => item.pinned === section.modelData)
          visible: items.length > 0
          Caption { text: strings.t(section.modelData ? "pinned" : "recent") }
          Repeater {
            model: section.items
            delegate: MenuEntry {
              required property var modelData
              label: modelData.title || strings.t("untitled")
              onPicked: if (Panel.validId(modelData.id)) root.launch(["open", modelData.id])
            }
          }
        }
      }
    }
  }
}
