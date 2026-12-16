import SwiftUI

struct SyncView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @ObservedObject private var sync = SyncController.shared
    @State private var confirming = false

    private var status: SyncReply? { sync.status }
    private var batch: SyncBatch? { sync.batch }
    private var working: Bool { sync.working }
    private var stopping: Bool { sync.stopping }
    private var problem: String? { sync.problem }

    private var online: [SyncReply.Peer] { status?.peers?.filter(\.online) ?? [] }

    var body: some View {
        NavigationStack {
            List {
                Section {
                    if working {
                        if stopping { ProgressView("Stopping…") }
                        else if let peer = batch?.next { ProgressView("Syncing with \(peer.name)…") }
                        else { ProgressView("Connecting…") }
                    } else {
                        if let problem { Text(problem).foregroundStyle(.red) }
                        if !online.isEmpty {
                            Button("Sync All") { confirming = true }
                                .buttonStyle(.borderedProminent)
                        }
                        Button(status == nil ? "Connect to Tailscale" : "Refresh Devices") { sync.discover() }
                    }
                    if let status { details(status) }
                } footer: {
                    Text("Keep Dashtext open. Offline devices wait until your next sync. Stopping preserves changes already saved.")
                }
            }
            .navigationTitle("Draft Sync")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(working ? "Stop" : "Done") {
                        if working { sync.stop() } else { dismiss() }
                    }
                    .disabled(stopping)
                }
            }
            .confirmationDialog("Sync all drafts?", isPresented: $confirming, titleVisibility: .visible) {
                Button("Sync All") {
                    sync.start(online)
                }
            } message: {
                Text("Exchange drafts, tags, history and deletions with \(online.map(\.name).formatted()). Other synced devices may receive copies.")
            }
            .onAppear { sync.open() }
            .onChange(of: phase) { if phase != .active { confirming = false } }
            .onDisappear { sync.close() }
        }
        .interactiveDismissDisabled(working)
    }

    @ViewBuilder
    private func details(_ result: SyncReply) -> some View {
        switch result.state {
        case "login":
            if let url = result.url, url.scheme == "https" {
                Link("Sign in to Tailscale", destination: url)
            }
        case "approval": Text("Waiting for your tailnet administrator to approve this iPhone.")
        case "offline": Text("Tailscale is offline.")
        case "starting": Text("Starting Tailscale…")
        default:
            if let peers = result.peers, !peers.isEmpty {
                ForEach(peers) { peer in
                    VStack(alignment: .leading) {
                        Text(peer.name)
                        Group {
                            switch batch?.outcomes[peer.id] {
                            case .synced: Label("Synced", systemImage: "checkmark.circle")
                            case .pending: Text("Changes pending. Sync again.")
                            case .failed(let reason): Text(reason).foregroundStyle(.red)
                            case nil:
                                if !peer.online { Text("Offline") }
                                else if let last = peer.last {
                                    Text("Last sync \(Date(timeIntervalSince1970: last), format: .dateTime)")
                                } else { Text("Online · Dashtext must be open") }
                            }
                        }
                        .font(.caption)
                    }
                }
            } else { Text("No eligible devices found.") }
        }
    }

}

extension View {
    func automaticDraftSync(editing: Bool, onChange: @escaping () -> Void) -> some View {
        modifier(ForegroundSync(editing: editing, reload: onChange))
    }
}

private struct ForegroundSync: ViewModifier {
    @Environment(\.scenePhase) private var phase
    @AppStorage("automaticDraftSync") private var automatic = false
    @AppStorage("hasConnectedToTailnet") private var connected = false
    let editing: Bool
    let reload: () -> Void

    func body(content: Content) -> some View {
        let conditions = SyncSchedule.Conditions(
            active: phase == .active,
            enabled: automatic && connected && dashtext_sync_available(),
            editing: editing
        )
        content
            .onChange(of: conditions, initial: true) { _, next in
                SyncController.shared.update(next)
            }
            .onReceive(NotificationCenter.default.publisher(for: Notification.Name("Dashtext.savedDraft"))) { _ in
                SyncController.shared.saved()
            }
            .onReceive(NotificationCenter.default.publisher(for: Notification.Name("Dashtext.syncedDrafts"))) { _ in
                if phase == .active && !editing { reload() }
            }
    }
}

// Both the sheet and foreground triggers use one owner. In particular, don't
// rearm the process-wide Rust cancellation flag until the last callback runs.
@MainActor
private final class SyncController: ObservableObject {
    static let shared = SyncController()
    @Published private(set) var status: SyncReply?
    @Published private(set) var batch: SyncBatch?
    @Published private(set) var problem: String?
    @Published private(set) var working = false
    @Published private(set) var stopping = false
    private var schedule = SyncSchedule()
    private var timer: Task<Void, Never>?
    private var automatic = false
    private var sheetOpen = false
    private var refreshOnReturn = false
    private var attempts = 0

    func open() {
        sheetOpen = true
        if !working && UserDefaults.standard.bool(forKey: "hasConnectedToTailnet") {
            discover()
        }
    }

    func close() {
        sheetOpen = false
        refreshOnReturn = false
        scheduleIfNeeded()
    }

    func update(_ next: SyncSchedule.Conditions) {
        let resumed = next.active && !schedule.conditions.active
        schedule.update(next)
        if !next.active || (automatic && (!next.enabled || next.editing)) {
            if automatic && next.editing { schedule.enqueue() }
            cancelRequest()
        }
        if resumed && sheetOpen { resumeDiscovery() }
        scheduleIfNeeded()
    }

    func saved() {
        schedule.enqueue()
        scheduleIfNeeded()
    }

    private func scheduleIfNeeded() {
        guard !working else { return }
        timer?.cancel()
        guard schedule.ready && !sheetOpen else { return }
        timer = Task { @MainActor in
            do { try await Task.sleep(for: .seconds(1)) } catch { return }
            guard self.schedule.ready && !self.working && !self.sheetOpen else { return }
            self.schedule.clear()
            self.automatic = true
            self.attempts = 0
            self.batch = nil
            self.request()
        }
    }

    func stop() {
        schedule.clear()
        refreshOnReturn = false
        cancelRequest()
    }

    private func cancelRequest() {
        timer?.cancel()
        if working && !stopping {
            stopping = true
            dashtext_interrupt()
        }
    }

    private func resumeDiscovery() {
        guard refreshOnReturn && !working && sheetOpen && schedule.conditions.active else { return }
        discover()
    }

    func discover() {
        guard !working && schedule.conditions.active else { return }
        timer?.cancel()
        automatic = false
        attempts = 0
        batch = nil
        refreshOnReturn = true
        request()
    }

    func start(_ peers: [SyncReply.Peer]) {
        guard !working && schedule.conditions.active else { return }
        timer?.cancel()
        schedule.clear()
        automatic = false
        batch = SyncBatch(peers)
        if let peer = batch?.next { request(peer.id) }
    }

    private func request(_ peer: String? = nil) {
        dashtext_begin_sync()
        working = true
        problem = nil
        var fields = ["op": "sync"]
        fields["peer"] = peer
        Library.request(fields, as: SyncReply.self) { [self] result in
            if stopping || !schedule.conditions.active {
                finish("Sync stopped. Refresh to check the latest results.")
                resumeDiscovery()
                return
            }
            do {
                let reply = try result.get()
                if peer != nil && (reply.state == "complete" || reply.state == "partial") {
                    batch?.record(reply.state == "complete" ? .synced : .pending,
                                  changed: reply.changed == true)
                } else {
                    status = reply
                    refreshOnReturn = sheetOpen && ["login", "starting", "approval"].contains(reply.state)
                    if reply.state == "ready" {
                        UserDefaults.standard.set(true, forKey: "hasConnectedToTailnet")
                        if automatic { batch = SyncBatch(reply.peers ?? []) }
                        else { finish(); return }
                    } else if reply.state == "starting" && attempts < 5 {
                        attempts += 1
                        // Keep ownership through startup, but allow Stop during the delay.
                        timer = Task { @MainActor in
                            do { try await Task.sleep(for: .seconds(2)) }
                            catch { self.finish(); self.resumeDiscovery(); return }
                            self.request()
                        }
                        return
                    } else {
                        finish()
                        return
                    }
                }
            } catch {
                guard peer != nil else {
                    status = nil
                    finish(error.localizedDescription)
                    return
                }
                batch?.record(.failed(error.localizedDescription), changed: false)
            }
            if let next = batch?.next { request(next.id) }
            else { finish() }
        }
    }

    private func finish(_ message: String? = nil) {
        working = false
        stopping = false
        automatic = false
        problem = message
        if batch != nil {
            NotificationCenter.default.post(name: Notification.Name("Dashtext.syncedDrafts"), object: nil)
        }
        scheduleIfNeeded()
    }
}
