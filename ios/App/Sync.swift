import SwiftUI

struct SyncView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @AppStorage("hasConnectedToTailnet") private var connected = false
    @State private var status: SyncReply?
    @State private var batch: SyncBatch?
    @State private var confirming = false
    @State private var problem: String?
    @State private var working = false
    @State private var stopping = false
    @State private var refresh: Task<Void, Never>?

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
                        Button(status == nil ? "Connect to Tailscale" : "Refresh Devices") { request() }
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
                        if working { stop() } else { dismiss() }
                    }
                    .disabled(stopping)
                }
            }
            .confirmationDialog("Sync all drafts?", isPresented: $confirming, titleVisibility: .visible) {
                Button("Sync All") {
                    batch = SyncBatch(online)
                    if let peer = batch?.next { request(peer.id) }
                }
            } message: {
                Text("Exchange drafts, tags, history and deletions with \(online.map(\.name).formatted()). Other synced devices may receive copies.")
            }
            .onAppear { if connected && status == nil { request() } }
            .onChange(of: phase) {
                if phase != .active {
                    refresh?.cancel()
                    confirming = false
                    if working { stop() }
                } else if status?.state == "login" || status?.state == "starting" {
                    request()
                }
            }
            .onDisappear { refresh?.cancel() }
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

    private func stop() {
        stopping = true
        dashtext_interrupt()
    }

    private func request(_ peer: String? = nil) {
        guard !working, phase == .active else { return }
        refresh?.cancel()
        if peer == nil { batch = nil }
        dashtext_begin_sync()
        working = true
        problem = nil
        var fields = ["op": "sync"]
        fields["peer"] = peer
        Library.request(fields, as: SyncReply.self) { result in
            working = false
            if stopping || phase != .active {
                stopping = false
                problem = "Sync stopped. Refresh to check the latest results."
                return
            }
            do {
                let reply = try result.get()
                if peer != nil && (reply.state == "complete" || reply.state == "partial") {
                    batch?.record(reply.state == "complete" ? .synced : .pending,
                                  changed: reply.changed == true)
                } else {
                    status = reply
                    if reply.state == "ready" { connected = true }
                    if reply.state == "starting" {
                        refresh = Task { @MainActor in
                            do { try await Task.sleep(for: .seconds(2)) } catch { return }
                            request()
                        }
                    }
                    return
                }
            } catch {
                guard peer != nil else {
                    status = nil
                    problem = error.localizedDescription
                    return
                }
                batch?.record(.failed(error.localizedDescription), changed: false)
            }
            if let next = batch?.next { request(next.id) }
        }
    }
}
