import AVFoundation
import LaodaCore
import SwiftUI

struct TVDesktopView: View {
    @Environment(TVRemoteStore.self) private var remote
    @Environment(\.scenePhase) private var scenePhase
    @State private var model = TVDesktopModel()
    @State private var scanned = false
    @State private var showsPairing = false
    @State private var showsAddress = false
    @State private var search = ""

    var body: some View {
        NavigationStack {
            Group {
                if model.client == nil { pairingPrompt }
                else { library.searchable(text: $search, prompt: model.section.providerSearch ? "搜索片名" : "筛选当前列表") }
            }
            .background(Color(.systemGroupedBackground))
            .navigationTitle("电视")
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu("电视连接", systemImage: "tv") {
                        Button("扫码配对", systemImage: "qrcode.viewfinder", action: openScanner)
                        Button("电视地址", systemImage: "network") { showsAddress = true }
                    }
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if let player = model.playback {
                    Button { model.episodes = nil; model.showsControls = true } label: {
                        HStack(spacing: 12) {
                            Image(systemName: "play.tv.fill").foregroundStyle(Color.accentColor)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(player.title).font(.subheadline.weight(.semibold)).lineLimit(1)
                                Text("电视播放器").font(.caption).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Image(systemName: "chevron.up").font(.caption.weight(.semibold))
                        }
                        .padding(.horizontal, 18).padding(.vertical, 11)
                        .background(.regularMaterial)
                    }.buttonStyle(.plain)
                }
            }
            .sheet(isPresented: $showsAddress) { TVAddressSheet() }
            .fullScreenCover(isPresented: $showsPairing) { scanner }
            .sheet(isPresented: $model.showsControls) {
                NavigationStack {
                    if let episodes = model.episodes { episodePicker(episodes) }
                    else { playbackPanel }
                }.presentationDetents([.medium, .large])
            }
            .task(id: remote.address) { model.useAddress(remote.address) }
            .task(id: model.catalogKey) { await model.loadCatalog() }
            .task(id: model.sectionKey) { await model.loadExtras() }
            .task(id: scenePhase == .active && model.client != nil) {
                if scenePhase == .active && model.client != nil { await model.watchPlayback() }
            }
            .onSubmit(of: .search) { model.query = search.trimmingCharacters(in: .whitespacesAndNewlines) }
            .onChange(of: search) { _, text in if text.isEmpty { model.query = "" } }
            .alert("电视", isPresented: Binding(get: { model.actionError != nil }, set: { if !$0 { model.actionError = nil } })) {
                Button("好", role: .cancel) { model.actionError = nil }
            } message: { Text(model.actionError ?? "") }
        }
    }

    private var pairingPrompt: some View {
        ContentUnavailableView {
            Label("连接牢大桌面", systemImage: "tv")
        } description: {
            Text("在电视打开「桌面设置 → 手机遥控与点播」，扫描二维码。")
        } actions: {
            Button("扫码配对", systemImage: "qrcode.viewfinder", action: openScanner)
                .buttonStyle(.borderedProminent).disabled(model.actionBusy)
            if model.actionBusy { ProgressView("正在连接电视") }
        }
    }

    private var library: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                sectionPicker
                if !model.folders.isEmpty {
                    Button("上一级", systemImage: "chevron.backward") { model.folders.removeLast() }
                    Text(model.folders.last?.title ?? "").font(.headline).lineLimit(2)
                }
                if model.query.isEmpty && !model.filters.isEmpty { filterBar }
                if model.query.isEmpty && model.selectedFilters.isEmpty && !model.hot.isEmpty { hotShelf }
                if let error = model.catalogError {
                    ContentUnavailableView {
                        Label("暂时读不到电视片单", systemImage: "wifi.exclamationmark")
                    } description: { Text(error) } actions: {
                        Button("重试") { Task { await model.loadCatalog() } }.buttonStyle(.bordered)
                    }
                } else if model.loading && model.items.isEmpty {
                    ProgressView().frame(maxWidth: .infinity, minHeight: 100)
                } else {
                    if model.visibleItems.isEmpty {
                        Text(model.section == .cloud && model.folders.isEmpty && model.query.isEmpty
                             ? "请先在电视网盘页添加账号" : "没有找到内容")
                            .foregroundStyle(.secondary).frame(maxWidth: .infinity, minHeight: 100)
                    }
                    if model.section == .cloud { fileRows }
                    else {
                        if model.query.isEmpty && !model.hot.isEmpty { Text("全部内容").font(.headline) }
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 144), spacing: 12)], alignment: .leading, spacing: 16) {
                            ForEach(model.visibleItems) { item in card(item) }
                        }
                    }
                    if model.hasMore {
                        Button(model.loading ? "正在加载…" : "加载更多") { Task { await model.loadCatalog(more: true) } }
                            .buttonStyle(.bordered).disabled(model.loading).frame(maxWidth: .infinity)
                    }
                }
            }.padding(16)
        }.refreshable { await model.loadCatalog() }
    }

    private var sectionPicker: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(TVDesktopSection.allCases) { section in
                    Button {
                        search = ""
                        model.select(section)
                    } label: {
                        Text(section.title).font(.subheadline.weight(.semibold)).fixedSize()
                            .padding(.horizontal, 14).padding(.vertical, 9)
                            .foregroundStyle(model.section == section ? Color.white : Color.primary)
                            .background(model.section == section ? Color.accentColor : Color(.secondarySystemGroupedBackground), in: Capsule())
                    }.buttonStyle(.plain).accessibilityAddTraits(model.section == section ? .isSelected : [])
                }
            }
        }.scrollIndicators(.hidden)
    }

    private var filterBar: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 10) {
                ForEach(model.filters) { filter in
                    Menu {
                        ForEach(filter.options) { option in
                            Button {
                                model.selectedFilters[filter.id] = option.id
                            } label: {
                                if chosen(filter)?.id == option.id { Label(option.title, systemImage: "checkmark") }
                                else { Text(option.title) }
                            }
                        }
                    } label: { Label("\(filter.title) · \(chosen(filter)?.title ?? "全部")", systemImage: "chevron.down").font(.caption.weight(.medium)) }
                }
            }
        }.scrollIndicators(.hidden)
    }

    private func chosen(_ filter: TVDesktopFilter) -> TVDesktopFilter.Option? {
        filter.options.first { $0.id == model.selectedFilters[filter.id] } ?? filter.options.first
    }

    private var hotShelf: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("热播榜").font(.headline)
            ScrollView(.horizontal) {
                LazyHStack(alignment: .top, spacing: 10) {
                    ForEach(model.hot) { card($0).frame(width: 122) }
                }
            }.scrollIndicators(.hidden)
        }
    }

    private func card(_ item: TVDesktopItem) -> some View {
        Button { Task { await model.open(item) } } label: {
            VStack(alignment: .leading, spacing: 6) {
                Color(.tertiarySystemFill)
                    .aspectRatio(model.section == .videos ? 16.0 / 10 : 3.0 / 4, contentMode: .fit)
                    .overlay {
                        GeometryReader { geometry in
                            AsyncImage(url: item.image.isEmpty ? nil : URL(string: item.image)) { phase in
                                if let image = phase.image { image.resizable().scaledToFill() }
                                else { Image(systemName: "film").font(.title2).foregroundStyle(.secondary) }
                            }.frame(width: geometry.size.width, height: geometry.size.height)
                        }
                    }.clipped().clipShape(.rect(cornerRadius: 11))
                Text(item.title).font(.subheadline.weight(.semibold)).lineLimit(2)
                if !item.subtitle.isEmpty { Text(item.subtitle).font(.caption).foregroundStyle(.secondary).lineLimit(1) }
            }.frame(maxWidth: .infinity, alignment: .leading)
        }.buttonStyle(.plain).disabled(model.actionBusy)
    }

    private var fileRows: some View {
        LazyVStack(spacing: 1) {
            ForEach(model.visibleItems) { item in
                Button { Task { await model.open(item) } } label: {
                    HStack {
                        Image(systemName: item.kind == .folder ? "folder.fill" : "play.circle.fill")
                            .foregroundStyle(Color.accentColor)
                        Text(item.title).multilineTextAlignment(.leading)
                        Spacer()
                        Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
                    }.padding(12).background(Color(.secondarySystemGroupedBackground))
                }.buttonStyle(.plain).disabled(model.actionBusy)
            }
        }.clipShape(.rect(cornerRadius: 12))
    }

    private func episodePicker(_ episodes: TVDesktopResponse) -> some View {
        List {
            if let summary = episodes.description, !summary.isEmpty { Text(summary).font(.subheadline).foregroundStyle(.secondary) }
            ForEach(episodes.items ?? []) { episode in
                Button { Task { await model.open(episode) } } label: {
                    HStack {
                        Label(episode.title, systemImage: "play.circle")
                        Spacer()
                        if !episode.subtitle.isEmpty { Text(episode.subtitle).font(.caption).foregroundStyle(.secondary) }
                    }
                }.disabled(model.actionBusy)
            }
        }.navigationTitle(episodes.title ?? "选择剧集").navigationBarTitleDisplayMode(.inline)
    }

    private var playbackPanel: some View {
        Group {
            if let player = model.playback {
                TVDesktopPlayerControls(player: player, busy: model.actionBusy) { command, position in
                    Task { await model.control(command, position: position) }
                } select: { command, option in
                    Task { await model.control(command, option: option) }
                }.id(player.session + player.media)
            } else if model.pendingSession != nil {
                ProgressView("等待电视开始播放")
            } else {
                ContentUnavailableView("电视当前没有在播放", systemImage: "tv")
            }
        }.navigationTitle("电视播放器").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("完成") { model.showsControls = false } } }
    }

    private var scanner: some View {
        NavigationStack {
            DesktopQRScanner { code in
                guard !scanned else { return }
                scanned = true
                showsPairing = false
                Task { await model.pair(address: remote.address, qr: code) }
            }
            .ignoresSafeArea(edges: .bottom)
            .navigationTitle("扫描电视上的二维码").navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("取消") { showsPairing = false } } }
        }
    }

    private func openScanner() {
        Task {
            let allowed = await AVCaptureDevice.requestAccess(for: .video)
            guard allowed else {
                model.actionError = "请在 iPhone 设置里允许牢大快跑访问相机，再扫描电视二维码。"
                return
            }
            scanned = false
            showsPairing = true
        }
    }
}

private struct TVDesktopPlayerControls: View {
    let player: TVDesktopPlayback
    let busy: Bool
    let command: (String, Int64?) -> Void
    let select: (String, String) -> Void
    @State private var draft: Double?

    var body: some View {
        VStack(spacing: 18) {
            Text(player.title).font(.headline).multilineTextAlignment(.center)
            if let error = player.error { Text(error).font(.footnote).foregroundStyle(.red) }
            else if player.loading { ProgressView("电视正在加载") }
            if player.durationMs > 0 {
                Slider(value: Binding(get: { draft ?? Double(min(player.positionMs, player.durationMs)) }, set: { draft = $0 }),
                       in: 0...Double(max(1, player.durationMs))) { editing in
                    if !editing, let draft { command("seek", Int64(draft)); self.draft = nil }
                }.disabled(!player.seekable || busy).accessibilityLabel("播放进度")
                HStack {
                    Text(time(Int64(draft ?? Double(player.positionMs))))
                    Spacer()
                    Text(time(player.durationMs))
                }.font(.caption.monospacedDigit()).foregroundStyle(.secondary)
            }
            HStack(spacing: 20) {
                if player.shortVideo { button("上一条", symbol: "backward.end.fill", "previous") }
                button("后退 15 秒", symbol: "gobackward.15", "skip", position: -15_000).disabled(!player.seekable)
                button(player.error != nil ? "重试" : player.playIntent ? "暂停" : "播放",
                       symbol: player.error != nil ? "arrow.clockwise" : player.playIntent ? "pause.fill" : "play.fill",
                       player.error != nil || !player.playIntent ? "play" : "pause", prominent: true)
                button("前进 15 秒", symbol: "goforward.15", "skip", position: 15_000).disabled(!player.seekable)
                if player.shortVideo { button("下一条", symbol: "forward.end.fill", "next") }
            }
            if let settings = player.settings {
                HStack(spacing: 8) {
                    optionMenu("音轨", icon: "waveform", command: "audio", choices: settings.audio)
                    optionMenu("字幕", icon: "captions.bubble", command: "subtitles", choices: settings.subtitles)
                    optionMenu(settings.qualityTitle, icon: "tv", command: "quality", choices: settings.quality)
                    optionMenu("倍速", icon: nil, value: settings.speedLabel, command: "speed", choices: settings.speed)
                }
            }
            Button("结束电视播放", role: .destructive) { command("stop", nil) }.font(.subheadline)
        }.disabled(busy).padding(22).frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func optionMenu(_ title: String, icon: String?, value: String? = nil, command: String,
                            choices: [TVDesktopPlayback.Choice]) -> some View {
        let enabled = choices.contains { $0.available }
        return Menu {
            ForEach(choices) { choice in
                Button { select(command, choice.id) } label: {
                    if choice.selected { Label(choice.label, systemImage: "checkmark") }
                    else { Text(choice.label) }
                }.disabled(!choice.available)
            }
        } label: {
            VStack(spacing: 3) {
                if let icon { Image(systemName: icon).font(.body) }
                else { Text(value ?? "").font(.subheadline.weight(.semibold).monospacedDigit()) }
                Text(title).font(.caption).lineLimit(1)
            }
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(Color(.secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 10))
        }
        .buttonStyle(.plain).disabled(!enabled).opacity(enabled ? 1 : 0.45)
        .accessibilityLabel(title).accessibilityValue(value ?? "")
    }

    private func button(_ title: String, symbol: String, _ action: String, position: Int64? = nil, prominent: Bool = false) -> some View {
        Button { command(action, position) } label: {
            Image(systemName: symbol).font(.title2).frame(width: 42, height: 42)
                .background(prominent ? Color.accentColor : Color(.secondarySystemGroupedBackground), in: Circle())
                .foregroundStyle(prominent ? Color.white : Color.primary)
        }.buttonStyle(.plain).accessibilityLabel(title)
    }
    private func time(_ value: Int64) -> String {
        let seconds = max(0, value / 1_000)
        return seconds >= 3600 ? String(format: "%lld:%02lld:%02lld", seconds / 3600, seconds / 60 % 60, seconds % 60)
            : String(format: "%lld:%02lld", seconds / 60, seconds % 60)
    }
}

