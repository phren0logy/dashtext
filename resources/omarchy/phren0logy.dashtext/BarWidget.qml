import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Panel.js" as Panel

BarWidget {
  id: root
  moduleName: "phren0logy.dashtext"
  implicitWidth: buttons.implicitWidth
  implicitHeight: buttons.implicitHeight
  property var shortcuts: ({})
  property int count: -1
  property bool popupOpen: false
  property bool pending: false
  property bool pendingUpdated: false
  property string destination: ""
  readonly property bool available: !!bar && visible && !underFullscreen && !bar.barHidden && !bar.sessionLocked
  property bool historyOpen: false
  property bool historyFailed: false
  property var clips: []
  property bool needsApp: false
  readonly property var entries: needsApp ? [{ key: "retry", glyph: "󰑐" }] : historyOpen
    ? [{ key: "historyBack", glyph: "󰁍" }].concat(clips) : Panel.menu(drafts, showTitles)
  property int selected: 0
  property var drafts: []
  property bool failed: false
  readonly property bool showTitles: setting("showTitles", true) === true

  function close() { popupOpen = false }
  function launch(args) {
    close()
    Quickshell.execDetached(["dashtext"].concat(args))
  }
  function setHistory(open) {
    selected = 0
    historyOpen = open
    historyFailed = false
    clips = []
    if (open) historyReader.request()
    else historyReader.cancel()
  }
  function activate(row) {
    if (!row || historySave.running) return
    if (needsApp) refresh()
    else if (row.key === "history") setHistory(true)
    else if (row.key === "historyBack") setHistory(false)
    else if (row.token) {
      historySave.command = ["dashtext", "omarchy", "history", "--save", row.token]
      historySave.running = true
    } else if (row.args) launch(row.args)
  }
  function refresh() {
    if (!available) return
    reconcile.stop()
    counter.request()
  }
  onAvailableChanged: {
    if (available) Qt.callLater(refresh)
    else {
      close()
      reconcile.stop()
      counter.cancel()
      confirmation.stop()
      pulse.stop()
      destination = ""
    }
  }
  onNeedsAppChanged: {
    setHistory(false)
    drafts = []
    if (!needsApp && popupOpen && showTitles) titles.request()
    else titles.cancel()
  }
  onPopupOpenChanged: {
    if (!popupOpen) {
      shortcutReader.cancel()
      shortcuts = ({})
      titles.cancel()
      setHistory(false)
      drafts = []
    } else {
      selected = 0
      failed = false
      if (!needsApp) { refresh(); shortcutReader.request() }
      if (showTitles && !needsApp) titles.request()
    }
  }
  onShowTitlesChanged: {
    if (!showTitles) {
      titles.cancel()
      setHistory(false)
      drafts = []
      selected = 0
    } else if (popupOpen && !needsApp) titles.request()
  }

  function captureDrop(text, urls) {
    if (!available || needsApp || ingest.running) return false
    const value = Panel.droppedText(text, urls)
    if (value === null) return false
    ingest.payload = value
    ingest.stdinEnabled = true
    ingest.running = true
    return true
  }

  DropArea {
    id: dropTarget
    anchors.fill: parent
    enabled: root.available && !root.needsApp && !ingest.running
    onEntered: function(drag) {
      if ((drag.supportedActions & Qt.CopyAction) && (drag.hasText || drag.hasUrls)) drag.accept(Qt.CopyAction)
      else drag.accepted = false
    }
    onDropped: function(drop) {
      if ((drop.supportedActions & Qt.CopyAction) && root.captureDrop(drop.hasText ? drop.text : "", drop.hasUrls ? drop.urls : [])) drop.accept(Qt.CopyAction)
      else drop.accepted = false
    }
  }

  // Keep dropped content out of command arguments and process listings.
  Process {
    id: ingest
    property string payload: ""
    command: ["dashtext", "new", "--verbatim"]
    onStarted: {
      write(payload)
      payload = ""
      stdinEnabled = false
    }
    onExited: function(code) {
      payload = ""
      if (code !== 0) Quickshell.execDetached(["notify-send", "-a", "Dashtext", strings.t("dropFailed")])
    }
  }

  Commons.Translations { id: strings; directory: Qt.resolvedUrl("i18n") }
  // The file contains no draft text. Never replay a stale confirmation
  // when the shell starts or the parent directory changes.
  FileView {
    property bool initialized: false
    property string lastId: ""
    path: (Quickshell.env("XDG_STATE_HOME") || Quickshell.env("HOME") + "/.local/state") + "/dashtext/widget-event.json"
    printErrors: false
    watchChanges: true
    onFileChanged: reload()
    onLoadFailed: initialized = true
    onLoaded: {
      const event = Panel.widgetEvent(text())
      const fresh = initialized && event && event.id !== lastId
      initialized = true
      if (!event) return
      lastId = event.id
      if (!fresh || !root.available) return
      if (event.pending !== null) {
        root.pendingUpdated = true
        root.pending = event.pending
      }
      // A burst of atomic replacements can hide a save behind a stash.
      // Coalesce typing into one count check after the last pending event.
      if (!event.saved) {
        reconcile.restart()
        return
      }
      root.refresh()
      if (event.saved !== "refresh") {
        root.destination = event.saved
        confirmation.restart()
        if (!Style.reduceMotion) pulse.restart()
      }
    }
  }
  Timer { id: reconcile; interval: 1500; onTriggered: root.refresh() }
  IdleMonitor {
    enabled: root.available
    timeout: 60
    respectInhibitors: true
    onIsIdleChanged: if (!isIdle && root.available) Qt.callLater(root.refresh)
  }
  // reader.py withholds output until the command succeeds within its byte
  // budget and deadline. A cancelled attempt must never populate a new popup.
  component Reader: Process {
    id: reader
    required property string query
    property bool cancelled: false
    property bool queued: false
    property string response: ""
    signal finished(int code, string line)
    readonly property string helper: decodeURIComponent(Qt.resolvedUrl("reader.py").toString().slice("file://".length))
    command: ["/usr/bin/env", "/usr/bin/python3", "-I", "-S", helper, query]

    function request() {
      if (running) {
        queued = true
        return
      }
      queued = false
      cancelled = false
      running = true
    }
    function cancel() {
      queued = false
      cancelled = true
      response = ""
      if (running) signal(15)
    }
    onStarted: if (cancelled) signal(15)
    stdout: SplitParser {
      onRead: data => { if (!reader.cancelled) reader.response = data }
    }
    onExited: function(code) {
      const line = response
      response = ""
      if (!cancelled) finished(code, line)
      if (queued) Qt.callLater(retry)
    }
    function retry() { if (queued) request() }
  }
  Reader {
    id: counter
    query: "count"
    onStarted: root.pendingUpdated = false
    onFinished: function(code, line) {
      if (queued) return
      root.needsApp = code === 126 || code === 127 || code === 2
      const state = code === 0 ? Panel.widgetState(line) : null
      if (!state) root.count = -1
      else {
        if (!Style.reduceMotion && root.count >= 0 && state.count > root.count && !confirmation.running) pulse.restart()
        root.count = state.count
        // Keep a newer in-flight capture event ahead of this snapshot.
        if (!root.pendingUpdated) root.pending = state.pending
      }
    }
  }
  Reader {
    id: shortcutReader
    query: "shortcuts"
    onFinished: function(code, line) {
      if (root.popupOpen && !queued) root.shortcuts = code === 0 ? Panel.shortcuts(line) : ({})
    }
  }
  Reader {
    id: titles
    query: "titles"
    onFinished: function(code, line) {
      if (root.needsApp || !root.popupOpen || !root.showTitles) return
      const items = code === 0 ? Panel.rows(line) : null
      root.failed = items === null
      root.drafts = items || []
    }
  }
  Reader {
    id: historyReader
    query: "history"
    onFinished: function(code, line) {
      if (!root.historyOpen || !root.popupOpen || !root.showTitles) return
      const rows = code === 0 ? Panel.clipboardRows(line) : null
      root.historyFailed = rows === null
      root.clips = rows || []
    }
  }
  Process {
    id: historySave
    onExited: function(code) {
      if (code === 0) root.close()
      else {
        root.selected = 0
        root.clips = []
        root.historyFailed = true
      }
    }
  }

  Grid {
    id: buttons
    anchors.centerIn: parent
    columns: root.vertical ? 1 : 2
    WidgetButton {
      bar: root.bar
      text: "󱉴" + (root.count < 0 ? "" : (root.vertical ? "\n" : " ") + Commons.I18n.formatNumber(root.count))
      tooltipText: strings.t(root.needsApp ? "install" : root.pending ? "pending" : "tooltip")
      foreground: pulse.running ? Commons.Color.accent : (bar ? bar.barForeground : Commons.Color.foreground)
      Rectangle {
        visible: root.pending
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.margins: Style.space(2)
        width: Style.space(4)
        height: width
        radius: width / 2
        color: Commons.Color.accent
      }
      horizontalMargin: 5
      onPressed: function(button) {
        if (root.needsApp) root.popupOpen = !root.popupOpen
        else if (button === Qt.RightButton) root.launch(["capture"])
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

  Timer { id: confirmation; interval: 1300 }
  Timer { id: pulse; interval: Style.duration(100) }

  Rectangle {
    anchors.horizontalCenter: parent.horizontalCenter
    anchors.bottom: parent.bottom
    height: Style.space(2)
    width: root.width * reveal
    color: Commons.Color.accent
    property real reveal: root.popupOpen || pulse.running || dropTarget.containsDrag ? 1 : 0
    Behavior on reveal {
      NumberAnimation { duration: Style.duration(90); easing.type: Easing.OutCubic }
    }
  }

  // A non-interactive save receipt never takes focus from the previous app
  // or claims the bar's active popout.
  PopupWindow {
    id: receipt
    visible: confirmation.running && root.available && !root.bar.activePopout && root.setting("confirmSaves", true) === true
    color: "transparent"
    mask: Region {}
    readonly property int edge: !root.bar ? Edges.Bottom : root.bar.position === "bottom" ? Edges.Top
      : root.bar.position === "left" ? Edges.Right : root.bar.position === "right" ? Edges.Left : Edges.Bottom
    anchor {
      item: root
      edges: receipt.edge
      gravity: receipt.edge
      adjustment: PopupAdjustment.Slide
    }
    implicitWidth: message.implicitWidth + Style.space(24)
    implicitHeight: message.implicitHeight + Style.space(16)
    BorderSurface {
      anchors.fill: parent
      anchors.margins: Style.space(2)
      color: Commons.Color.tooltip.background
      radius: Style.cornerRadius
      borderSpec: Border.surfaceSpec("tooltip", "border", Commons.Color.tooltip.border, Style.normalBorderWidth)
      Text {
        id: message
        anchors.centerIn: parent
        textFormat: Text.PlainText
        text: root.destination ? strings.t("saved." + root.destination) : ""
        color: Commons.Color.tooltip.text
        font.family: Style.font.family
        font.pixelSize: Style.font.bodySmall
      }
    }
  }

  KeyboardPanel {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
    focusTarget: popup.loadedContent
    onVisibleChanged: if (!visible) root.selected = 0
    contentWidth: popup.fittedContentWidth(Style.space(390))
    contentHeight: popup.fittedContentHeight(popup.loadedContentHeight)

    content: PanelKeyCatcher {
      implicitHeight: column.implicitHeight + guide.height
      onCloseRequested: root.close()
      onActivateRequested: root.activate(root.entries[root.selected])
      onMoveRequested: function(dx, dy) { if (dy) move(dy) }
      onTabRequested: function(direction) { move(direction) }
      function move(direction) {
        const n = root.entries.length
        root.selected = (root.selected + n + direction) % n
        const row = rows.itemAt(root.selected)
        if (!row) return
        scroll.contentY = Math.max(0, Math.min(row.y, Math.max(scroll.contentY, row.y + row.height - scroll.height)))
      }

      component MenuEntry: Rectangle {
        id: entry
        required property string label
        property string glyph: ""
        property string shortcut: ""
        Accessible.name: label + (shortcut ? " " + shortcut : "")
        Accessible.role: Accessible.Button
        required property int row
        readonly property bool current: root.selected === row
        width: parent.width
        height: Style.spacing.popupRowHeight
        radius: Style.cornerRadius
        color: entry.current ? Style.hoverFill : "transparent"
        property real reveal: entry.current ? 1 : 0
        Behavior on reveal {
          NumberAnimation {
            duration: Style.duration(entry.current ? 110 : 80)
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
          id: keyLabel
          anchors.right: parent.right
          anchors.rightMargin: Style.spacing.controlPaddingX
          anchors.verticalCenter: parent.verticalCenter
          text: entry.shortcut
          textFormat: Text.PlainText
          color: Commons.Color.accent
          font.family: Style.font.family
          font.pixelSize: Style.font.caption
        }
        Text {
          anchors.fill: parent
          anchors.rightMargin: keyLabel.width + Style.spacing.controlPaddingX
          leftPadding: Style.spacing.controlPaddingX + (entry.glyph && !Commons.I18n.rightToLeft ? Style.space(24) : 0)
          rightPadding: Style.spacing.controlPaddingX + (entry.glyph && Commons.I18n.rightToLeft ? Style.space(24) : 0)
          verticalAlignment: Text.AlignVCenter
          textFormat: Text.PlainText
          text: entry.label
          elide: Text.ElideRight
          color: Commons.Color.popups.text
          font.family: Style.font.family
          font.pixelSize: Style.font.body
        }
        MouseArea {
          anchors.fill: parent
          hoverEnabled: true
          cursorShape: Qt.PointingHandCursor
          onPositionChanged: root.selected = entry.row
          onEntered: root.selected = entry.row
          onClicked: root.activate(root.entries[entry.row])
        }
      }
      component Caption: Text {
        width: parent.width
        topPadding: Style.space(8)
        leftPadding: Style.spacing.controlPaddingX
        rightPadding: Style.spacing.controlPaddingX
        wrapMode: Text.WordWrap
        textFormat: Text.PlainText
        color: Commons.Color.accent
        font.capitalization: Font.AllUppercase
        font.family: Style.font.family
        font.pixelSize: Style.font.caption
        font.bold: true
      }
      Text {
        id: guide
        anchors.bottom: parent.bottom
        width: parent.width
        padding: Style.spacing.controlPaddingX
        textFormat: Text.PlainText
        text: strings.t("guide")
        wrapMode: Text.Wrap
        horizontalAlignment: Text.AlignHCenter
        color: Commons.Color.popups.text
        font.family: Style.font.family
        font.pixelSize: Style.font.caption
      }
      Flickable {
        id: scroll
        anchors.fill: parent
        anchors.bottomMargin: guide.height
        clip: true
        contentWidth: width
        contentHeight: column.implicitHeight
        boundsBehavior: Flickable.StopAtBounds
        interactive: contentHeight > height
        Column {
          id: column
          width: scroll.width
          spacing: Style.space(2)
          Text {
            visible: root.needsApp
            width: column.width
            padding: Style.spacing.controlPaddingX
            wrapMode: Text.WordWrap
            textFormat: Text.PlainText
            text: strings.t("install")
            color: Commons.Color.popups.text
            font.family: Style.font.family
            font.pixelSize: Style.font.body
          }
          Repeater {
            id: rows
            model: root.entries
            delegate: Column {
              id: item
              required property int index
              required property var modelData
              width: column.width
              Caption {
                visible: !!item.modelData.heading
                text: visible ? strings.t(item.modelData.heading) : ""
              }
              MenuEntry {
                row: item.index
                shortcut: root.shortcuts[item.modelData.key] || ""
                glyph: item.modelData.glyph || ""
                label: item.modelData.key
                  ? strings.t(item.modelData.key === "capture" && root.pending ? "resume" : item.modelData.key)
                  : item.modelData.title || strings.t("untitled")
              }
            }
          }
          Caption {
            visible: root.historyOpen
            text: strings.t(root.historyFailed ? "historyFailed" : historyReader.running
              ? "historyLoading" : root.clips.length ? "historySave" : "historyEmpty")
          }
          Caption {
            visible: !root.needsApp && !root.historyOpen && root.showTitles && !root.drafts.length
            text: strings.t(root.failed ? "unavailable" : titles.running ? "loading" : "empty")
          }
        }
      }
    }
  }
}
