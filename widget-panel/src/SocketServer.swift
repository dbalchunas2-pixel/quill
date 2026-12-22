// IPC half of the Quill widget helper: Unix domain socket server at
// ~/Library/Application Support/Quill/widget.sock speaking 4-byte length-prefixed
// JSON frames mirroring `quill-everywhere-common/src/protocol.rs`.

import CoreGraphics
import Darwin
import Foundation

// MARK: - Protocol Types (mirrors quill-everywhere-common/src/protocol.rs)

/// Mirrors `quill_everywhere_common::protocol::FieldRole` with serde's default
/// externally-tagged JSON representation ("Text", "WebArea", "ReadOnly", {"Unknown": "..."}).
enum FieldRole: Equatable, Codable {
    case text
    case webArea
    case readOnly
    case unknown(String)

    private enum CodingKeys: String, CodingKey {
        case Unknown
    }

    init(from decoder: Decoder) throws {
        if let single = try? decoder.singleValueContainer(),
           let raw = try? single.decode(String.self) {
            switch raw {
            case "Text": self = .text
            case "WebArea": self = .webArea
            case "ReadOnly": self = .readOnly
            default: self = .unknown(raw)
            }
            return
        }
        let keyed = try decoder.container(keyedBy: CodingKeys.self)
        let unknownRole = try keyed.decode(String.self, forKey: .Unknown)
        self = .unknown(unknownRole)
    }

    func encode(to encoder: Encoder) throws {
        switch self {
        case .text:
            var c = encoder.singleValueContainer()
            try c.encode("Text")
        case .webArea:
            var c = encoder.singleValueContainer()
            try c.encode("WebArea")
        case .readOnly:
            var c = encoder.singleValueContainer()
            try c.encode("ReadOnly")
        case .unknown(let value):
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(value, forKey: .Unknown)
        }
    }

    var defaultVerdict: BlocklistVerdict {
        switch self {
        case .text: return .allow
        case .webArea, .readOnly: return .readOnly
        case .unknown: return .deny
        }
    }
}

/// Mirrors `quill_everywhere_common::protocol::FieldSnapshot` using its exact
/// field names (`app_id`, `app_name`, `role`, `ax_role`, `text`, `selection`).
struct FieldSnapshot: Codable, Equatable {
    let app_id: String
    let app_name: String
    let role: FieldRole
    let ax_role: String
    let text: String
    /// Serde serializes `Option<(usize, usize)>` as a 2-element array `[start, end]` or `null`.
    let selection: [Int]?
}

/// Accessibility frame (top-left primary screen origin) attached to focus events.
struct AXRect: Codable, Equatable {
    let x: Double
    let y: Double
    let width: Double
    let height: Double

    var cgRect: CGRect {
        CGRect(x: x, y: y, width: width, height: height)
    }
}

struct FocusChangedPayload: Codable, Equatable {
    let snapshot: FieldSnapshot
    let ax_frame: AXRect?
    let verdict: BlocklistVerdict?
    let snapshot_id: String?

    var effectiveVerdict: BlocklistVerdict {
        verdict ?? snapshot.role.defaultVerdict
    }

    private enum CodingKeys: String, CodingKey {
        case snapshot
        case ax_frame
        case frame
        case verdict
        case snapshot_id
    }

    init(
        snapshot: FieldSnapshot,
        ax_frame: AXRect? = nil,
        verdict: BlocklistVerdict? = nil,
        snapshot_id: String? = nil
    ) {
        self.snapshot = snapshot
        self.ax_frame = ax_frame
        self.verdict = verdict
        self.snapshot_id = snapshot_id
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let frame = try c.decodeIfPresent(AXRect.self, forKey: .ax_frame)
            ?? (try c.decodeIfPresent(AXRect.self, forKey: .frame))
        self.ax_frame = frame
        self.verdict = try c.decodeIfPresent(BlocklistVerdict.self, forKey: .verdict)
        self.snapshot_id = try c.decodeIfPresent(String.self, forKey: .snapshot_id)

        // MAC-COMPILE: Accept either a nested `snapshot` object or flat
        // `FieldSnapshot` fields at the top level of the `FocusChanged` object.
        if let nested = try c.decodeIfPresent(FieldSnapshot.self, forKey: .snapshot) {
            self.snapshot = nested
        } else {
            self.snapshot = try FieldSnapshot(from: decoder)
        }
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(snapshot, forKey: .snapshot)
        try c.encodeIfPresent(ax_frame, forKey: .ax_frame)
        try c.encodeIfPresent(verdict, forKey: .verdict)
        try c.encodeIfPresent(snapshot_id, forKey: .snapshot_id)
    }
}

struct SuggestionsPayload: Codable, Equatable {
    let cards: [Card]
    let snapshot_id: String?

    private enum CodingKeys: String, CodingKey {
        case cards
        case suggestions
        case snapshot_id
    }

    init(cards: [Card], snapshot_id: String? = nil) {
        self.cards = cards
        self.snapshot_id = snapshot_id
    }

    init(from decoder: Decoder) throws {
        // Accept bare array `[Card]` (matching `Suggestions([Card])`) as well as
        // wrapped `{ snapshot_id, cards }` objects.
        if let list = try? [Card](from: decoder) {
            self.cards = list
            self.snapshot_id = nil
            return
        }
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.snapshot_id = try c.decodeIfPresent(String.self, forKey: .snapshot_id)
        if let cards = try c.decodeIfPresent([Card].self, forKey: .cards) {
            self.cards = cards
        } else {
            self.cards = try c.decode([Card].self, forKey: .suggestions)
        }
    }

    func encode(to encoder: Encoder) throws {
        if let snapshot_id {
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(snapshot_id, forKey: .snapshot_id)
            try c.encode(cards, forKey: .cards)
        } else {
            var c = encoder.singleValueContainer()
            try c.encode(cards)
        }
    }
}

/// Reserved for Sprint 5 menu-bar per-app toggle.
struct AppTogglePayload: Codable, Equatable {
    let app_id: String
    let enabled: Bool
}

/// Reserved for Sprint 5 menu-bar health/state response.
struct StatusPongPayload: Codable, Equatable {
    let paused: Bool
    let watchable: Bool
}

/// Serde-compatible IPC messages exchanged over `widget.sock`.
/// Accepts the exact `WatcherEvent` JSON-line contract emitted by `watcher-v2`
/// (`Focused`, `Changed`, `Blurred`) alongside panel-specific messages.
enum SocketMessage: Equatable, Codable {
    case focusChanged(FocusChangedPayload)
    case changed(FieldSnapshot)
    case blurred
    case count(Int)
    case suggestions(SuggestionsPayload)
    case applyRequest(ApplyRequest)

    // Reserved Sprint 5 menu-bar status item messages
    case setPaused(Bool)
    case setAppEnabled(AppTogglePayload)
    case statusPing
    case statusPong(StatusPongPayload)

    private enum CodingKeys: String, CodingKey {
        case FocusChanged
        case Focused
        case Changed
        case Blurred
        case Count
        case Suggestions
        case ApplyRequest
        case SetPaused
        case SetAppEnabled
        case StatusPing
        case StatusPong
    }

    init(from decoder: Decoder) throws {
        if let single = try? decoder.singleValueContainer(),
           let tag = try? single.decode(String.self) {
            switch tag {
            case "Blurred":
                self = .blurred
                return
            case "StatusPing":
                self = .statusPing
                return
            default:
                break
            }
        }

        let c = try decoder.container(keyedBy: CodingKeys.self)
        if let payload = try c.decodeIfPresent(FocusChangedPayload.self, forKey: .FocusChanged) {
            self = .focusChanged(payload)
        } else if let snap = try c.decodeIfPresent(FieldSnapshot.self, forKey: .Focused) {
            self = .focusChanged(FocusChangedPayload(snapshot: snap))
        } else if let snap = try c.decodeIfPresent(FieldSnapshot.self, forKey: .Changed) {
            self = .changed(snap)
        } else if let n = try c.decodeIfPresent(Int.self, forKey: .Count) {
            self = .count(n)
        } else if let payload = try c.decodeIfPresent(SuggestionsPayload.self, forKey: .Suggestions) {
            self = .suggestions(payload)
        } else if let req = try c.decodeIfPresent(ApplyRequest.self, forKey: .ApplyRequest) {
            self = .applyRequest(req)
        } else if let paused = try c.decodeIfPresent(Bool.self, forKey: .SetPaused) {
            self = .setPaused(paused)
        } else if let toggle = try c.decodeIfPresent(AppTogglePayload.self, forKey: .SetAppEnabled) {
            self = .setAppEnabled(toggle)
        } else if let pong = try c.decodeIfPresent(StatusPongPayload.self, forKey: .StatusPong) {
            self = .statusPong(pong)
        } else {
            throw DecodingError.dataCorrupted(
                DecodingError.Context(codingPath: c.codingPath, debugDescription: "Unknown SocketMessage variant")
            )
        }
    }

    func encode(to encoder: Encoder) throws {
        switch self {
        case .focusChanged(let payload):
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(payload, forKey: .FocusChanged)
        case .changed(let snap):
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(snap, forKey: .Changed)
        case .blurred:
            var c = encoder.singleValueContainer()
            try c.encode("Blurred")
        case .count(let n):
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(n, forKey: .Count)
        case .suggestions(let payload):
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(payload, forKey: .Suggestions)
        case .applyRequest(let req):
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(req, forKey: .ApplyRequest)
        case .setPaused(let paused):
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(paused, forKey: .SetPaused)
        case .setAppEnabled(let toggle):
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(toggle, forKey: .SetAppEnabled)
        case .statusPing:
            var c = encoder.singleValueContainer()
            try c.encode("StatusPing")
        case .statusPong(let pong):
            var c = encoder.container(keyedBy: CodingKeys.self)
            try c.encode(pong, forKey: .StatusPong)
        }
    }
}

// MARK: - Unix Domain Socket Server

final class SocketServer {
    /// 4-byte big-endian unsigned length prefix, capped at 1 MiB per frame.
    // MAC-COMPILE: Both the Swift widget helper and the Rust client must agree
    // on 4-byte big-endian (`u32::to_be_bytes` / `u32::from_be_bytes`) framing.
    static let maxFrameBytes = 1_048_576

    static var defaultSocketURL: URL {
        let appSupport = FileManager.default.urls(
            for: .applicationSupportDirectory,
            in: .userDomainMask
        ).first!
        return appSupport
            .appendingPathComponent("Quill", isDirectory: true)
            .appendingPathComponent("widget.sock", isDirectory: false)
    }

    enum ServerError: Error, LocalizedError {
        case pathTooLong(String)
        case socketFailed(Int32)
        case bindFailed(Int32, String)
        case listenFailed(Int32)

        var errorDescription: String? {
            switch self {
            case .pathTooLong(let path):
                return "Unix socket path exceeds sockaddr_un limit: \(path)"
            case .socketFailed(let err):
                return "socket() failed: \(String(cString: strerror(err)))"
            case .bindFailed(let err, let path):
                return "bind(\(path)) failed: \(String(cString: strerror(err)))"
            case .listenFailed(let err):
                return "listen() failed: \(String(cString: strerror(err)))"
            }
        }
    }

    private final class ClientConnection {
        let fd: Int32
        var readSource: DispatchSourceRead?
        var receiveBuffer = Data()

        init(fd: Int32) {
            self.fd = fd
        }
    }

    let socketURL: URL
    var onMessage: ((SocketMessage) -> Void)?
    var onError: ((Error) -> Void)?

    private let ioQueue = DispatchQueue(label: "com.quill.widget.socket", qos: .userInteractive)
    private let ioQueueKey = DispatchSpecificKey<UInt8>()
    private let decoder = JSONDecoder()
    private let encoder = JSONEncoder()

    private var listenFD: Int32 = -1
    private var acceptSource: DispatchSourceRead?
    private var clients: [Int32: ClientConnection] = [:]

    init(socketURL: URL = SocketServer.defaultSocketURL) {
        self.socketURL = socketURL
        ioQueue.setSpecific(key: ioQueueKey, value: 1)
    }

    deinit {
        stop()
    }

    func start() throws {
        // Prevent SIGPIPE from terminating the helper if a peer disconnects mid-write.
        signal(SIGPIPE, SIG_IGN)

        let dirURL = socketURL.deletingLastPathComponent()
        try FileManager.default.createDirectory(at: dirURL, withIntermediateDirectories: true)

        let path = socketURL.path
        // Remove stale socket file left over from an ungraceful exit.
        unlink(path)

        let fd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else {
            throw ServerError.socketFailed(errno)
        }

        configureSocket(fd)

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let pathBytes = Array(path.utf8)
        let maxSunPath = MemoryLayout.size(ofValue: addr.sun_path)
        guard pathBytes.count < maxSunPath else {
            Darwin.close(fd)
            throw ServerError.pathTooLong(path)
        }

        // MAC-COMPILE: `sun_path` is a fixed tuple `(Int8, ...)` of 104 bytes on
        // macOS; `withUnsafeMutableBytes` copies the null-terminated UTF-8 path.
        withUnsafeMutableBytes(of: &addr.sun_path) { rawBuf in
            rawBuf.initializeMemory(as: UInt8.self, repeating: 0)
            pathBytes.withUnsafeBytes { src in
                rawBuf.copyBytes(from: src)
            }
        }
        addr.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)

        let bindResult = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.bind(fd, sockPtr, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard bindResult == 0 else {
            let err = errno
            Darwin.close(fd)
            throw ServerError.bindFailed(err, path)
        }

        // Restrict socket permissions to the current user (0600).
        Darwin.chmod(path, S_IRUSR | S_IWUSR)

        guard Darwin.listen(fd, 16) == 0 else {
            let err = errno
            Darwin.close(fd)
            unlink(path)
            throw ServerError.listenFailed(err)
        }

        self.listenFD = fd

        let source = DispatchSource.makeReadSource(fileDescriptor: fd, queue: ioQueue)
        source.setEventHandler { [weak self] in
            self?.acceptPendingClients()
        }
        source.setCancelHandler { [weak self] in
            guard let self, self.listenFD >= 0 else { return }
            Darwin.close(self.listenFD)
            self.listenFD = -1
        }
        self.acceptSource = source
        source.resume()
    }

    func stop() {
        let cleanup = {
            for (_, client) in self.clients {
                client.readSource?.cancel()
            }
            self.clients.removeAll()

            self.acceptSource?.cancel()
            self.acceptSource = nil

            if self.listenFD >= 0 {
                Darwin.close(self.listenFD)
                self.listenFD = -1
            }
            unlink(self.socketURL.path)
        }
        if DispatchQueue.getSpecific(key: ioQueueKey) != nil {
            cleanup()
        } else {
            ioQueue.sync(execute: cleanup)
        }
    }

    /// Sends a length-prefixed JSON frame to all connected app-side peers
    /// (e.g. `ApplyRequest` back to `quill-gui` / `apply-fix`).
    func send(_ message: SocketMessage) {
        ioQueue.async { [weak self] in
            guard let self else { return }
            guard let json = try? self.encoder.encode(message) else { return }
            let frame = Self.encodeFrame(payload: json)
            var failedFDs: [Int32] = []

            for (fd, _) in self.clients {
                if !self.writeAll(fd: fd, data: frame) {
                    failedFDs.append(fd)
                }
            }
            for fd in failedFDs {
                self.disconnectClient(fd: fd)
            }
        }
    }

    // MARK: - Frame Codec

    enum FrameError: Error, Equatable {
        case emptyFrame
        case frameTooLarge(Int)
    }

    static func encodeFrame(payload: Data) -> Data {
        var len = UInt32(payload.count).bigEndian
        var frame = Data(bytes: &len, count: 4)
        frame.append(payload)
        return frame
    }

    /// Alignment-safe 4-byte big-endian `UInt32` header decode.
    static func decodeLengthPrefix(from data: Data) -> UInt32 {
        let i0 = data.startIndex
        let b0 = UInt32(data[i0])
        let b1 = UInt32(data[data.index(i0, offsetBy: 1)])
        let b2 = UInt32(data[data.index(i0, offsetBy: 2)])
        let b3 = UInt32(data[data.index(i0, offsetBy: 3)])
        return (b0 << 24) | (b1 << 16) | (b2 << 8) | b3
    }

    /// Extracts the next message payload from `buffer`.
    ///
    /// Supports both wire formats used by `watcher-v2`:
    /// - 4-byte big-endian length-prefixed JSON (`widget.sock` binary framing)
    /// - newline-delimited JSON lines (`WatcherEvent` stdout format)
    ///
    /// Distinguishing them is unambiguous because valid binary headers are
    /// `<= 0x0010_0000` (1 MiB), whereas JSON lines start with `{`, `"`, or whitespace.
    static func extractFrame(from buffer: inout Data) throws -> Data? {
        while let first = buffer.first {
            let isJsonLineLead = first == 0x7B // '{'
                || first == 0x22 // '"'
                || first == 0x20 // ' '
                || first == 0x09 // '\t'
                || first == 0x0D // '\r'
                || first == 0x0A // '\n'

            if isJsonLineLead {
                guard let newlineIdx = buffer.firstIndex(of: 0x0A) else {
                    if buffer.count > Self.maxFrameBytes {
                        throw FrameError.frameTooLarge(buffer.count)
                    }
                    return nil
                }
                var endIdx = newlineIdx
                if endIdx > buffer.startIndex && buffer[buffer.index(before: endIdx)] == 0x0D {
                    endIdx = buffer.index(before: endIdx)
                }
                let line = Data(buffer[buffer.startIndex..<endIdx])
                buffer.removeSubrange(buffer.startIndex...newlineIdx)

                if line.count > Self.maxFrameBytes {
                    throw FrameError.frameTooLarge(line.count)
                }
                if line.allSatisfy({ $0 == 0x20 || $0 == 0x09 || $0 == 0x0D }) {
                    continue
                }
                return line
            }

            guard buffer.count >= 4 else {
                return nil
            }
            let frameLength = Int(Self.decodeLengthPrefix(from: buffer))
            guard frameLength > 0 else {
                throw FrameError.emptyFrame
            }
            guard frameLength <= Self.maxFrameBytes else {
                throw FrameError.frameTooLarge(frameLength)
            }
            let totalNeeded = 4 + frameLength
            guard buffer.count >= totalNeeded else {
                return nil
            }
            let start = buffer.startIndex
            let payloadStart = buffer.index(start, offsetBy: 4)
            let payloadEnd = buffer.index(start, offsetBy: totalNeeded)
            let payload = Data(buffer[payloadStart..<payloadEnd])
            buffer.removeSubrange(start..<payloadEnd)
            return payload
        }
        return nil
    }

    static func decodeMessage(from payload: Data, using decoder: JSONDecoder = JSONDecoder()) throws -> SocketMessage {
        try decoder.decode(SocketMessage.self, from: payload)
    }

    // MARK: - Connection & Read Loop

    private func configureSocket(_ fd: Int32) {
        var yes: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &yes, socklen_t(MemoryLayout<Int32>.size))
        let flags = fcntl(fd, F_GETFL, 0)
        if flags >= 0 {
            _ = fcntl(fd, F_SETFL, flags | O_NONBLOCK)
        }
    }

    private func acceptPendingClients() {
        while listenFD >= 0 {
            var clientAddr = sockaddr_un()
            var len = socklen_t(MemoryLayout<sockaddr_un>.size)
            let clientFD = withUnsafeMutablePointer(to: &clientAddr) { ptr in
                ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                    Darwin.accept(listenFD, sockPtr, &len)
                }
            }
            if clientFD < 0 {
                if errno == EAGAIN || errno == EWOULDBLOCK {
                    break
                }
                break
            }

            configureSocket(clientFD)
            let conn = ClientConnection(fd: clientFD)
            let readSource = DispatchSource.makeReadSource(fileDescriptor: clientFD, queue: ioQueue)
            readSource.setEventHandler { [weak self] in
                self?.readFromClient(fd: clientFD)
            }
            readSource.setCancelHandler {
                Darwin.close(clientFD)
            }
            conn.readSource = readSource
            clients[clientFD] = conn
            readSource.resume()
        }
    }

    private func readFromClient(fd: Int32) {
        guard let conn = clients[fd] else { return }
        var temp = [UInt8](repeating: 0, count: 8192)

        while true {
            let n = Darwin.read(fd, &temp, temp.count)
            if n > 0 {
                conn.receiveBuffer.append(temp, count: n)
            } else if n == 0 {
                disconnectClient(fd: fd)
                return
            } else {
                if errno == EAGAIN || errno == EWOULDBLOCK {
                    break
                }
                disconnectClient(fd: fd)
                return
            }
        }

        drainFrames(from: conn, fd: fd)
    }

    private func drainFrames(from conn: ClientConnection, fd: Int32) {
        while true {
            let payload: Data?
            do {
                payload = try Self.extractFrame(from: &conn.receiveBuffer)
            } catch {
                // Corrupt or oversized frame — drop connection safely.
                disconnectClient(fd: fd)
                return
            }
            guard let payload else {
                return
            }

            do {
                let message = try Self.decodeMessage(from: payload, using: decoder)
                DispatchQueue.main.async { [weak self] in
                    self?.onMessage?(message)
                }
            } catch {
                DispatchQueue.main.async { [weak self] in
                    self?.onError?(error)
                }
            }
        }
    }

    private func disconnectClient(fd: Int32) {
        guard let conn = clients.removeValue(forKey: fd) else { return }
        conn.readSource?.cancel()
    }

    private func writeAll(fd: Int32, data: Data) -> Bool {
        return data.withUnsafeBytes { rawBuf in
            guard let base = rawBuf.baseAddress else { return true }
            var sent = 0
            while sent < data.count {
                let n = Darwin.write(fd, base.advanced(by: sent), data.count - sent)
                if n > 0 {
                    sent += n
                } else if errno == EAGAIN || errno == EWOULDBLOCK || errno == EINTR {
                    continue
                } else {
                    return false
                }
            }
            return true
        }
    }
}
