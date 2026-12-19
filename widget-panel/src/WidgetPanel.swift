// QUILL widget (Sprint 1 / E4): non-activating NSPanel docking to the
// focused text field. Clicking it NEVER steals focus from the target app.
//
// Hosting decision: standalone LSUIElement AppKit helper process, NOT a Tauri
// window (Tauri windows activate the host app). Receives events over a local
// Unix socket (~/Library/Application Support/Quill/widget.sock).

import AppKit
import QuartzCore

// MARK: - Taxonomy Colors

extension SuggestionCategory {
    /// Matches the Sprint 1 taxonomy: correctness red, clarity blue,
    /// engagement green, voice-drift purple.
    var nsColor: NSColor {
        switch self {
        case .correctness: return .systemRed
        case .clarity: return .systemBlue
        case .engagement: return .systemGreen
        case .voiceDrift: return .systemPurple
        }
    }

    /// Priority used to pick the pill indicator dot color when multiple issues exist.
    var severityRank: Int {
        switch self {
        case .correctness: return 3
        case .voiceDrift: return 2
        case .clarity: return 1
        case .engagement: return 0
        }
    }
}

// MARK: - Flipped Clip / Stack Helpers

private final class FlippedDocumentView: NSView {
    override var isFlipped: Bool { true }
}

// MARK: - Suggestion Card Row

private final class SuggestionCardView: NSView {
    private let card: Card
    private let onApply: (Card) -> Void

    init(card: Card, canApply: Bool, disabledTooltip: String?, onApply: @escaping (Card) -> Void) {
        self.card = card
        self.onApply = onApply
        super.init(frame: .zero)
        setupUI(canApply: canApply, disabledTooltip: disabledTooltip)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    private func setupUI(canApply: Bool, disabledTooltip: String?) {
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        layer?.cornerRadius = 10
        layer?.backgroundColor = NSColor.controlBackgroundColor.withAlphaComponent(0.65).cgColor
        layer?.borderWidth = 0.5
        layer?.borderColor = NSColor.separatorColor.withAlphaComponent(0.5).cgColor

        let accentColor = card.category.nsColor

        // Left taxonomy stripe
        let stripe = NSView()
        stripe.translatesAutoresizingMaskIntoConstraints = false
        stripe.wantsLayer = true
        stripe.layer?.cornerRadius = 2
        stripe.layer?.backgroundColor = accentColor.cgColor

        // Category pill label
        let categoryLabel = NSTextField(labelWithString: card.category.displayLabel.uppercased())
        categoryLabel.translatesAutoresizingMaskIntoConstraints = false
        categoryLabel.font = NSFont.systemFont(ofSize: 10, weight: .bold)
        categoryLabel.textColor = accentColor

        // Message body
        let messageLabel = NSTextField(wrappingLabelWithString: card.message)
        messageLabel.translatesAutoresizingMaskIntoConstraints = false
        messageLabel.font = NSFont.systemFont(ofSize: 12, weight: .regular)
        messageLabel.textColor = .labelColor
        messageLabel.maximumNumberOfLines = 3
        messageLabel.lineBreakMode = .byTruncatingTail

        // Replacement preview + Apply button row
        let fixPreviewText = card.primaryFix.map { "→ \($0)" } ?? "Review manually"
        let fixLabel = NSTextField(labelWithString: fixPreviewText)
        fixLabel.translatesAutoresizingMaskIntoConstraints = false
        fixLabel.font = NSFont.systemFont(ofSize: 11, weight: .medium)
        fixLabel.textColor = .secondaryLabelColor
        fixLabel.lineBreakMode = .byTruncatingTail
        fixLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        let applyButton = NSButton(title: "Apply", target: self, action: #selector(handleApply))
        applyButton.translatesAutoresizingMaskIntoConstraints = false
        applyButton.bezelStyle = .rounded
        applyButton.controlSize = .small
        applyButton.font = NSFont.systemFont(ofSize: 11, weight: .semibold)
        applyButton.setContentCompressionResistancePriority(.required, for: .horizontal)
        applyButton.setContentHuggingPriority(.required, for: .horizontal)

        let hasFix = !(card.fixes.isEmpty)
        applyButton.isEnabled = canApply && hasFix
        if !canApply, let tooltip = disabledTooltip {
            applyButton.toolTip = tooltip
            self.toolTip = tooltip
        } else if !hasFix {
            applyButton.toolTip = "No automatic replacement available"
        }

        addSubview(stripe)
        addSubview(categoryLabel)
        addSubview(messageLabel)
        addSubview(fixLabel)
        addSubview(applyButton)

        NSLayoutConstraint.activate([
            stripe.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            stripe.topAnchor.constraint(equalTo: topAnchor, constant: 8),
            stripe.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -8),
            stripe.widthAnchor.constraint(equalToConstant: 4),

            categoryLabel.leadingAnchor.constraint(equalTo: stripe.trailingAnchor, constant: 8),
            categoryLabel.topAnchor.constraint(equalTo: topAnchor, constant: 8),
            categoryLabel.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -8),

            messageLabel.leadingAnchor.constraint(equalTo: categoryLabel.leadingAnchor),
            messageLabel.topAnchor.constraint(equalTo: categoryLabel.bottomAnchor, constant: 3),
            messageLabel.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),

            fixLabel.leadingAnchor.constraint(equalTo: categoryLabel.leadingAnchor),
            fixLabel.topAnchor.constraint(equalTo: messageLabel.bottomAnchor, constant: 6),
            fixLabel.trailingAnchor.constraint(lessThanOrEqualTo: applyButton.leadingAnchor, constant: -8),
            fixLabel.bottomAnchor.constraint(lessThanOrEqualTo: bottomAnchor, constant: -8),

            applyButton.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            applyButton.centerYAnchor.constraint(equalTo: fixLabel.centerYAnchor),
            applyButton.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -8),
        ])
    }

    @objc private func handleApply() {
        onApply(card)
    }
}

// MARK: - QuillWidgetPanel

final class QuillWidgetPanel: NSPanel {
    // Layout constants
    private enum Metrics {
        static let pillSize = CGSize(width: 44, height: 44)
        static let pillCornerRadius: CGFloat = 22
        static let expandedWidth: CGFloat = 320
        static let expandedCornerRadius: CGFloat = 14
        static let headerHeight: CGFloat = 36
        static let cardRowEstimatedHeight: CGFloat = 86
        static let cardSpacing: CGFloat = 8
        static let listPadding: CGFloat = 16
        static let maxVisibleCards: Int = 5
        static let fieldOffset: CGFloat = 8
        static let screenEdgeInset: CGFloat = 4
        static let animationDuration: TimeInterval = 0.15 // 150ms expand/collapse
    }

    // Callbacks wired by `QuillAppDelegate`
    var onToggleExpand: (() -> Void)?
    var onCollapse: (() -> Void)?
    var onFocusLost: (() -> Void)?
    var onApplyCard: ((Card) -> Void)?

    // State mirrored for layout/rendering
    private var isExpanded = false
    private var currentCards: [Card] = []
    private var currentVerdict: BlocklistVerdict = .deny
    private var lastFieldAppKitRect: CGRect?
    private var lastTargetScreen: NSScreen?
    private var anchoredPillOrigin: CGPoint?

    // Event monitors (global Esc / outside click without stealing key window)
    private var globalKeyMonitor: Any?
    private var localKeyMonitor: Any?
    private var globalClickMonitor: Any?

    // Views
    private let effectView = NSVisualEffectView()
    private let badgeContainer = NSView()
    private let categoryDot = NSView()
    private let countLabel = NSTextField(labelWithString: "0")
    private let badgeClickButton = NSButton()

    private let cardsContainer = NSView()
    private let headerTitleLabel = NSTextField(labelWithString: "Quill")
    private let readOnlyBadgeLabel = NSTextField(labelWithString: "Read-only")
    private let collapseButton = NSButton()
    private let scrollView = NSScrollView()
    private let documentView = FlippedDocumentView()
    private let cardsStack = NSStackView()

    // MAC-COMPILE: `canBecomeKey` and `canBecomeMain` return `false` so clicking
    // buttons inside the panel NEVER steals keyboard focus or activates our
    // LSUIElement helper app. Esc is captured via NSEvent monitors below.
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }

    init() {
        super.init(
            contentRect: NSRect(origin: .zero, size: Metrics.pillSize),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )

        self.level = .floating
        self.isOpaque = false
        self.backgroundColor = .clear
        self.hasShadow = true
        self.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        // MAC-COMPILE: Critical for non-activating floating panels — NSPanel
        // defaults `hidesOnDeactivate` to `true`, which would immediately hide
        // the widget because our helper process never becomes active.
        self.hidesOnDeactivate = false
        self.becomesKeyOnlyIfNeeded = true
        self.isMovableByWindowBackground = false

        setupViews()
        installEventMonitors()
    }

    deinit {
        removeEventMonitors()
    }

    // MARK: - View Hierarchy

    private func setupViews() {
        let root = NSView(frame: NSRect(origin: .zero, size: Metrics.pillSize))
        root.wantsLayer = true
        self.contentView = root

        effectView.translatesAutoresizingMaskIntoConstraints = false
        effectView.material = .hudWindow
        effectView.blendingMode = .behindWindow
        effectView.state = .active
        effectView.wantsLayer = true
        effectView.layer?.cornerRadius = Metrics.pillCornerRadius
        effectView.layer?.masksToBounds = true
        effectView.layer?.borderWidth = 1
        effectView.layer?.borderColor = NSColor.white.withAlphaComponent(0.18).cgColor

        root.addSubview(effectView)
        NSLayoutConstraint.activate([
            effectView.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            effectView.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            effectView.topAnchor.constraint(equalTo: root.topAnchor),
            effectView.bottomAnchor.constraint(equalTo: root.bottomAnchor),
        ])

        setupBadgeView()
        setupCardsView()
        cardsContainer.isHidden = true
        cardsContainer.alphaValue = 0
    }

    private func setupBadgeView() {
        badgeContainer.translatesAutoresizingMaskIntoConstraints = false
        effectView.addSubview(badgeContainer)
        NSLayoutConstraint.activate([
            badgeContainer.leadingAnchor.constraint(equalTo: effectView.leadingAnchor),
            badgeContainer.trailingAnchor.constraint(equalTo: effectView.trailingAnchor),
            badgeContainer.topAnchor.constraint(equalTo: effectView.topAnchor),
            badgeContainer.bottomAnchor.constraint(equalTo: effectView.bottomAnchor),
        ])

        categoryDot.translatesAutoresizingMaskIntoConstraints = false
        categoryDot.wantsLayer = true
        categoryDot.layer?.cornerRadius = 4
        categoryDot.layer?.backgroundColor = NSColor.systemRed.cgColor

        countLabel.translatesAutoresizingMaskIntoConstraints = false
        countLabel.font = NSFont.monospacedDigitSystemFont(ofSize: 15, weight: .bold)
        countLabel.textColor = .labelColor
        countLabel.alignment = .center

        badgeClickButton.translatesAutoresizingMaskIntoConstraints = false
        badgeClickButton.title = ""
        badgeClickButton.isBordered = false
        badgeClickButton.isTransparent = true
        badgeClickButton.target = self
        badgeClickButton.action = #selector(handlePillClicked)

        badgeContainer.addSubview(countLabel)
        badgeContainer.addSubview(categoryDot)
        badgeContainer.addSubview(badgeClickButton)

        NSLayoutConstraint.activate([
            countLabel.centerXAnchor.constraint(equalTo: badgeContainer.centerXAnchor),
            countLabel.centerYAnchor.constraint(equalTo: badgeContainer.centerYAnchor),

            categoryDot.widthAnchor.constraint(equalToConstant: 8),
            categoryDot.heightAnchor.constraint(equalToConstant: 8),
            categoryDot.topAnchor.constraint(equalTo: badgeContainer.topAnchor, constant: 7),
            categoryDot.trailingAnchor.constraint(equalTo: badgeContainer.trailingAnchor, constant: -7),

            badgeClickButton.leadingAnchor.constraint(equalTo: badgeContainer.leadingAnchor),
            badgeClickButton.trailingAnchor.constraint(equalTo: badgeContainer.trailingAnchor),
            badgeClickButton.topAnchor.constraint(equalTo: badgeContainer.topAnchor),
            badgeClickButton.bottomAnchor.constraint(equalTo: badgeContainer.bottomAnchor),
        ])
    }

    private func setupCardsView() {
        cardsContainer.translatesAutoresizingMaskIntoConstraints = false
        effectView.addSubview(cardsContainer)
        NSLayoutConstraint.activate([
            cardsContainer.leadingAnchor.constraint(equalTo: effectView.leadingAnchor),
            cardsContainer.trailingAnchor.constraint(equalTo: effectView.trailingAnchor),
            cardsContainer.topAnchor.constraint(equalTo: effectView.topAnchor),
            cardsContainer.bottomAnchor.constraint(equalTo: effectView.bottomAnchor),
        ])

        // Header bar
        let headerBar = NSView()
        headerBar.translatesAutoresizingMaskIntoConstraints = false

        headerTitleLabel.translatesAutoresizingMaskIntoConstraints = false
        headerTitleLabel.font = NSFont.systemFont(ofSize: 12, weight: .semibold)
        headerTitleLabel.textColor = .labelColor

        readOnlyBadgeLabel.translatesAutoresizingMaskIntoConstraints = false
        readOnlyBadgeLabel.font = NSFont.systemFont(ofSize: 10, weight: .medium)
        readOnlyBadgeLabel.textColor = .secondaryLabelColor
        readOnlyBadgeLabel.wantsLayer = true
        readOnlyBadgeLabel.layer?.cornerRadius = 4
        readOnlyBadgeLabel.layer?.backgroundColor = NSColor.quaternaryLabelColor.cgColor
        readOnlyBadgeLabel.toolTip = WidgetStateMachine.readOnlyTooltip
        readOnlyBadgeLabel.isHidden = true

        collapseButton.translatesAutoresizingMaskIntoConstraints = false
        collapseButton.title = "✕"
        collapseButton.isBordered = false
        collapseButton.font = NSFont.systemFont(ofSize: 12, weight: .medium)
        collapseButton.target = self
        collapseButton.action = #selector(handleCollapseClicked)
        collapseButton.toolTip = "Collapse (Esc)"

        let divider = NSBox()
        divider.translatesAutoresizingMaskIntoConstraints = false
        divider.boxType = .separator

        // Scrollable card stack (max 5 cards visible before scrolling)
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.borderType = .noBorder

        documentView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.documentView = documentView

        cardsStack.translatesAutoresizingMaskIntoConstraints = false
        cardsStack.orientation = .vertical
        cardsStack.alignment = .leading
        cardsStack.spacing = Metrics.cardSpacing
        cardsStack.edgeInsets = NSEdgeInsets(top: 8, left: 8, bottom: 8, right: 8)
        documentView.addSubview(cardsStack)

        cardsContainer.addSubview(headerBar)
        headerBar.addSubview(headerTitleLabel)
        headerBar.addSubview(readOnlyBadgeLabel)
        headerBar.addSubview(collapseButton)
        cardsContainer.addSubview(divider)
        cardsContainer.addSubview(scrollView)

        NSLayoutConstraint.activate([
            headerBar.leadingAnchor.constraint(equalTo: cardsContainer.leadingAnchor),
            headerBar.trailingAnchor.constraint(equalTo: cardsContainer.trailingAnchor),
            headerBar.topAnchor.constraint(equalTo: cardsContainer.topAnchor),
            headerBar.heightAnchor.constraint(equalToConstant: Metrics.headerHeight),

            headerTitleLabel.leadingAnchor.constraint(equalTo: headerBar.leadingAnchor, constant: 12),
            headerTitleLabel.centerYAnchor.constraint(equalTo: headerBar.centerYAnchor),

            readOnlyBadgeLabel.leadingAnchor.constraint(equalTo: headerTitleLabel.trailingAnchor, constant: 6),
            readOnlyBadgeLabel.centerYAnchor.constraint(equalTo: headerBar.centerYAnchor),

            collapseButton.trailingAnchor.constraint(equalTo: headerBar.trailingAnchor, constant: -10),
            collapseButton.centerYAnchor.constraint(equalTo: headerBar.centerYAnchor),
            collapseButton.widthAnchor.constraint(equalToConstant: 24),
            collapseButton.heightAnchor.constraint(equalToConstant: 24),

            divider.leadingAnchor.constraint(equalTo: cardsContainer.leadingAnchor),
            divider.trailingAnchor.constraint(equalTo: cardsContainer.trailingAnchor),
            divider.topAnchor.constraint(equalTo: headerBar.bottomAnchor),

            scrollView.leadingAnchor.constraint(equalTo: cardsContainer.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: cardsContainer.trailingAnchor),
            scrollView.topAnchor.constraint(equalTo: divider.bottomAnchor),
            scrollView.bottomAnchor.constraint(equalTo: cardsContainer.bottomAnchor),

            documentView.leadingAnchor.constraint(equalTo: scrollView.contentView.leadingAnchor),
            documentView.widthAnchor.constraint(equalTo: scrollView.contentView.widthAnchor),
            documentView.topAnchor.constraint(equalTo: scrollView.contentView.topAnchor),

            cardsStack.leadingAnchor.constraint(equalTo: documentView.leadingAnchor),
            cardsStack.trailingAnchor.constraint(equalTo: documentView.trailingAnchor),
            cardsStack.topAnchor.constraint(equalTo: documentView.topAnchor),
            cardsStack.bottomAnchor.constraint(equalTo: documentView.bottomAnchor),
        ])
    }

    // MARK: - Event Monitors (Esc + Outside Click)

    private func installEventMonitors() {
        // MAC-COMPILE: Global key monitor requires Accessibility trust (which
        // Quill already holds for watcher-v2). It lets Esc collapse cards even
        // while key focus remains in the target editor.
        globalKeyMonitor = NSEvent.addGlobalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, self.isExpanded, event.keyCode == 53 else { return }
            DispatchQueue.main.async {
                self.onCollapse?()
            }
        }
        localKeyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, self.isExpanded, event.keyCode == 53 else { return event }
            self.onCollapse?()
            return nil
        }
        globalClickMonitor = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) { [weak self] _ in
            guard let self, self.isExpanded, self.isVisible else { return }
            let screenClick = NSEvent.mouseLocation
            if !self.frame.contains(screenClick) {
                DispatchQueue.main.async {
                    self.onCollapse?()
                }
            }
        }
    }

    private func removeEventMonitors() {
        if let globalKeyMonitor { NSEvent.removeMonitor(globalKeyMonitor) }
        if let localKeyMonitor { NSEvent.removeMonitor(localKeyMonitor) }
        if let globalClickMonitor { NSEvent.removeMonitor(globalClickMonitor) }
        globalKeyMonitor = nil
        localKeyMonitor = nil
        globalClickMonitor = nil
    }

    override func cancelOperation(_ sender: Any?) {
        if isExpanded {
            onCollapse?()
        }
    }

    // MARK: - Docking (AX top-left -> AppKit bottom-left)

    /// Anchor to the focused field's AX frame. Called on Focus events only
    /// (never on edits - repositioning mid-typing is jarring).
    func dock(toFieldFrame axFrame: CGRect) {
        guard axFrame.width > 0, axFrame.height > 0 else { return }
        guard let primaryScreen = NSScreen.screens.first ?? NSScreen.main else { return }

        // MAC-COMPILE: Accessibility coordinates use a top-left origin on the
        // primary display (`NSScreen.screens.first`), whereas AppKit uses a
        // bottom-left origin on that same primary display.
        let screenHeight = primaryScreen.frame.height
        let appKitY = screenHeight - axFrame.maxY
        let appKitFieldRect = CGRect(
            x: axFrame.minX,
            y: appKitY,
            width: axFrame.width,
            height: axFrame.height
        )

        let targetScreen = screenContaining(rect: appKitFieldRect) ?? primaryScreen
        self.lastFieldAppKitRect = appKitFieldRect
        self.lastTargetScreen = targetScreen

        let targetSize = isExpanded ? expandedSize(forCardCount: currentCards.count) : Metrics.pillSize
        let pillOrigin = clampedOrigin(
            forSize: Metrics.pillSize,
            fieldAppKitRect: appKitFieldRect,
            on: targetScreen
        )
        self.anchoredPillOrigin = pillOrigin

        let dockedFrame: CGRect
        if isExpanded {
            dockedFrame = expandedFrame(fromPillOrigin: pillOrigin, size: targetSize, on: targetScreen)
        } else {
            dockedFrame = CGRect(origin: pillOrigin, size: Metrics.pillSize)
        }
        setFrame(dockedFrame, display: true)
    }

    private func screenContaining(rect: CGRect) -> NSScreen? {
        let center = CGPoint(x: rect.midX, y: rect.midY)
        if let exact = NSScreen.screens.first(where: { $0.frame.contains(center) }) {
            return exact
        }
        return NSScreen.screens.max { a, b in
            let ia = a.frame.intersection(rect)
            let ib = b.frame.intersection(rect)
            return (ia.width * ia.height) < (ib.width * ib.height)
        }
    }

    private func clampedOrigin(forSize size: CGSize, fieldAppKitRect: CGRect, on screen: NSScreen) -> CGPoint {
        let visible = screen.visibleFrame
        // Position top-right of the focused field + 8pt offset, then clamp inside
        // the target screen's visible frame (avoids menu bar / Dock / edges).
        let rawX = fieldAppKitRect.maxX + Metrics.fieldOffset
        let rawY = fieldAppKitRect.maxY - size.height
        return clampPoint(CGPoint(x: rawX, y: rawY), size: size, to: visible)
    }

    private func expandedFrame(fromPillOrigin pillOrigin: CGPoint, size: CGSize, on screen: NSScreen) -> CGRect {
        // Keep the top-right corner anchored near the pill while expanding leftward/downward.
        let pillTopRight = CGPoint(
            x: pillOrigin.x + Metrics.pillSize.width,
            y: pillOrigin.y + Metrics.pillSize.height
        )
        let rawOrigin = CGPoint(x: pillTopRight.x - size.width, y: pillTopRight.y - size.height)
        let clamped = clampPoint(rawOrigin, size: size, to: screen.visibleFrame)
        return CGRect(origin: clamped, size: size)
    }

    private func clampPoint(_ point: CGPoint, size: CGSize, to visible: CGRect) -> CGPoint {
        let minX = visible.minX + Metrics.screenEdgeInset
        let maxX = max(minX, visible.maxX - size.width - Metrics.screenEdgeInset)
        let minY = visible.minY + Metrics.screenEdgeInset
        let maxY = max(minY, visible.maxY - size.height - Metrics.screenEdgeInset)
        return CGPoint(
            x: min(max(point.x, minX), maxX),
            y: min(max(point.y, minY), maxY)
        )
    }

    private func expandedSize(forCardCount count: Int) -> CGSize {
        let visibleCount = min(max(count, 1), Metrics.maxVisibleCards)
        let listHeight = CGFloat(visibleCount) * Metrics.cardRowEstimatedHeight
            + CGFloat(max(visibleCount - 1, 0)) * Metrics.cardSpacing
            + Metrics.listPadding
        let totalHeight = Metrics.headerHeight + 1 + listHeight
        return CGSize(width: Metrics.expandedWidth, height: totalHeight)
    }

    // MARK: - Public Presentation API

    func render(stateMachine: WidgetStateMachine) {
        self.currentCards = stateMachine.cards
        self.currentVerdict = stateMachine.verdict

        switch stateMachine.state {
        case .hidden:
            hide(animated: stateMachine.verdict != .deny)
        case .badge(let count):
            show(badgeCount: count)
        case .cards:
            expand(
                withCards: stateMachine.cards,
                canApply: stateMachine.canApplyFixes,
                disabledTooltip: stateMachine.applyDisabledTooltip
            )
        }
    }

    func show(badgeCount: Int) {
        countLabel.stringValue = badgeCount > 99 ? "99+" : "\(badgeCount)"
        let topCategory = currentCards.max(by: { $0.category.severityRank < $1.category.severityRank })?.category
        categoryDot.layer?.backgroundColor = (topCategory?.nsColor ?? .systemRed).cgColor

        let wasExpanded = isExpanded
        isExpanded = false

        let targetScreen = lastTargetScreen ?? NSScreen.main ?? NSScreen.screens.first
        let targetOrigin = anchoredPillOrigin ?? frame.origin
        let pillRect: CGRect
        if let screen = targetScreen {
            let clamped = clampPoint(targetOrigin, size: Metrics.pillSize, to: screen.visibleFrame)
            pillRect = CGRect(origin: clamped, size: Metrics.pillSize)
        } else {
            pillRect = CGRect(origin: targetOrigin, size: Metrics.pillSize)
        }

        if !isVisible {
            alphaValue = 0
            badgeContainer.isHidden = false
            badgeContainer.alphaValue = 1
            cardsContainer.isHidden = true
            cardsContainer.alphaValue = 0
            effectView.layer?.cornerRadius = Metrics.pillCornerRadius
            setFrame(pillRect, display: true)
            orderFrontRegardless()
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = Metrics.animationDuration
                self.animator().alphaValue = 1
            }
            return
        }

        if wasExpanded {
            badgeContainer.isHidden = false
            NSAnimationContext.runAnimationGroup({ ctx in
                ctx.duration = Metrics.animationDuration
                ctx.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
                self.animator().setFrame(pillRect, display: true)
                self.badgeContainer.animator().alphaValue = 1
                self.cardsContainer.animator().alphaValue = 0
                self.effectView.layer?.cornerRadius = Metrics.pillCornerRadius
            }, completionHandler: { [weak self] in
                guard let self, !self.isExpanded else { return }
                self.cardsContainer.isHidden = true
            })
        } else {
            badgeContainer.isHidden = false
            badgeContainer.alphaValue = 1
            cardsContainer.isHidden = true
            effectView.layer?.cornerRadius = Metrics.pillCornerRadius
            setFrame(pillRect, display: true)
            orderFrontRegardless()
        }
    }

    func expand(withCards cards: [Card], canApply: Bool, disabledTooltip: String?) {
        self.currentCards = cards
        self.isExpanded = true

        rebuildCardRows(cards: cards, canApply: canApply, disabledTooltip: disabledTooltip)

        let issueWord = cards.count == 1 ? "issue" : "issues"
        headerTitleLabel.stringValue = "Quill · \(cards.count) \(issueWord)"
        readOnlyBadgeLabel.isHidden = canApply

        let targetSize = expandedSize(forCardCount: cards.count)
        let targetScreen = lastTargetScreen ?? NSScreen.main ?? NSScreen.screens.first
        let pillOrigin = anchoredPillOrigin ?? frame.origin
        let targetFrame: CGRect
        if let screen = targetScreen {
            targetFrame = expandedFrame(fromPillOrigin: pillOrigin, size: targetSize, on: screen)
        } else {
            targetFrame = CGRect(origin: pillOrigin, size: targetSize)
        }

        cardsContainer.isHidden = false
        if !isVisible {
            alphaValue = 0
            orderFrontRegardless()
        }

        NSAnimationContext.runAnimationGroup({ ctx in
            ctx.duration = Metrics.animationDuration
            ctx.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            self.animator().alphaValue = 1
            self.animator().setFrame(targetFrame, display: true)
            self.cardsContainer.animator().alphaValue = 1
            self.badgeContainer.animator().alphaValue = 0
            self.effectView.layer?.cornerRadius = Metrics.expandedCornerRadius
        }, completionHandler: { [weak self] in
            guard let self, self.isExpanded else { return }
            self.badgeContainer.isHidden = true
        })
    }

    func hide(animated: Bool = true) {
        isExpanded = false
        guard isVisible else { return }
        if !animated {
            orderOut(nil)
            alphaValue = 1
            cardsContainer.isHidden = true
            badgeContainer.isHidden = false
            badgeContainer.alphaValue = 1
            return
        }
        NSAnimationContext.runAnimationGroup({ ctx in
            ctx.duration = 0.1
            self.animator().alphaValue = 0
        }, completionHandler: { [weak self] in
            guard let self, !self.isExpanded else { return }
            self.orderOut(nil)
            self.alphaValue = 1
            self.cardsContainer.isHidden = true
            self.badgeContainer.isHidden = false
            self.badgeContainer.alphaValue = 1
        })
    }

    private func rebuildCardRows(cards: [Card], canApply: Bool, disabledTooltip: String?) {
        for subview in cardsStack.arrangedSubviews {
            cardsStack.removeArrangedSubview(subview)
            subview.removeFromSuperview()
        }

        if cards.isEmpty {
            let emptyLabel = NSTextField(labelWithString: "Waiting for suggestion details…")
            emptyLabel.font = NSFont.systemFont(ofSize: 12)
            emptyLabel.textColor = .secondaryLabelColor
            cardsStack.addArrangedSubview(emptyLabel)
            return
        }

        for card in cards {
            let row = SuggestionCardView(
                card: card,
                canApply: canApply,
                disabledTooltip: disabledTooltip
            ) { [weak self] selected in
                self?.onApplyCard?(selected)
            }
            cardsStack.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: cardsStack.widthAnchor, constant: -16).isActive = true
        }
    }

    // MARK: - Actions

    @objc private func handlePillClicked() {
        onToggleExpand?()
    }

    @objc private func handleCollapseClicked() {
        onCollapse?()
    }
}
