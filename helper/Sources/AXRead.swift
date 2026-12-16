import AppKit
import ApplicationServices
import CryptoKit
import Foundation

/// Status of an AX attribute read, separating benign absence from truncating AX errors.
enum AXAttrStatus: Equatable {
    case ok
    case absent
    case error
}

struct AXAttrResult<T> {
    let value: T?
    let status: AXAttrStatus

    static var absent: AXAttrResult<T> { AXAttrResult(value: nil, status: .absent) }
    static var error: AXAttrResult<T> { AXAttrResult(value: nil, status: .error) }
}

/// Batched non-value metadata read in a single `AXUIElementCopyMultipleAttributeValues` IPC call.
/// NEVER requests `kAXValueAttribute` so password bytes from secure fields are never copied across IPC.
struct BatchedNodeAttrs {
    let role: AXAttrResult<String>
    let subrole: AXAttrResult<String>
    let title: AXAttrResult<String>
    let description: AXAttrResult<String>
    let help: AXAttrResult<String>
    let identifier: AXAttrResult<String>
    let placeholder: AXAttrResult<String>
    let enabled: AXAttrResult<Bool>
    let selected: AXAttrResult<Bool>
    let expanded: AXAttrResult<Bool>
    let focused: AXAttrResult<Bool>
    let frame: CGRect?
    let url: AXAttrResult<String>
    let cmdChar: AXAttrResult<String>
    let cmdModifiers: AXAttrResult<Int>
    let hasReadError: Bool
}

/// Minimal read-only Accessibility node protocol shared by live `AXUIElement` trees
/// (`RealAXNode`) and offline JSON fixture trees (`JSONAXNode`) exercised by `--self-test`.
protocol AXNode {
    func belongsToPid(_ expectedPid: pid_t) -> Bool
    func readBatchedAttrs() -> BatchedNodeAttrs
    func stringAttributeWithStatus(_ attr: String) -> (String?, AXAttrStatus)
    func displayValueWithStatus(role: String, maxLen: Int) -> (String?, AXAttrStatus)
    func secureFieldIsFilled() -> Bool
    func frame() -> CGRect?
    func childrenWithStatus() -> ([any AXNode], AXAttrStatus)
    func visibleOrAllChildrenWithStatus() -> ([any AXNode], AXAttrStatus)
    func parentNode() -> (any AXNode)?
    func linkedLabelText(expectedPid: pid_t) -> String?
    func defaultButton() -> (any AXNode)?
    func cancelButton() -> (any AXNode)?
    func closeButton() -> (any AXNode)?
    func isEdited() -> Bool
    func isEqualNode(_ other: any AXNode) -> Bool
}

extension AXNode {
    func stringAttribute(_ attr: String) -> String? {
        stringAttributeWithStatus(attr).0
    }

    func displayValueWithStatus(role: String) -> (String?, AXAttrStatus) {
        displayValueWithStatus(role: role, maxLen: 500)
    }
}

/// Live `AXUIElement` adapter implementing `AXNode` via batched `AXUIElementCopyMultipleAttributeValues`.
struct RealAXNode: AXNode {
    let element: AXUIElement
    let timeoutSeconds: Float

    /// Ordered metadata attributes fetched in a single batched IPC call (zero `kAXValueAttribute`).
    private static let batchedMetadataAttrs: [String] = [
        kAXRoleAttribute,
        kAXSubroleAttribute,
        kAXTitleAttribute,
        kAXDescriptionAttribute,
        kAXHelpAttribute,
        kAXIdentifierAttribute,
        kAXPlaceholderValueAttribute,
        kAXEnabledAttribute,
        kAXSelectedAttribute,
        kAXExpandedAttribute,
        kAXFocusedAttribute,
        kAXPositionAttribute,
        kAXSizeAttribute,
        kAXURLAttribute,
        kAXMenuItemCmdCharAttribute,
        kAXMenuItemCmdModifiersAttribute,
    ]
    private static let batchedMetadataCFAttrs: CFArray = batchedMetadataAttrs as CFArray

    private static func mapStatus(_ err: AXError) -> AXAttrStatus {
        switch err {
        case .success:
            return .ok
        case .noValue, .attributeUnsupported:
            return .absent
        default:
            return .error
        }
    }

    private static func decodeBatchSlot(_ raw: AnyObject?) -> (AnyObject?, AXAttrStatus) {
        guard let raw else { return (nil, .absent) }
        if CFGetTypeID(raw) == AXValueGetTypeID() {
            let axVal = raw as! AXValue
            if AXValueGetType(axVal) == .axError {
                var code: AXError = .success
                AXValueGetValue(axVal, .axError, &code)
                return (nil, mapStatus(code))
            }
        }
        return (raw, .ok)
    }

    private static func decodeString(_ raw: AnyObject?) -> AXAttrResult<String> {
        let (val, st) = decodeBatchSlot(raw)
        guard st == .ok, let val else { return AXAttrResult(value: nil, status: st) }
        if let s = val as? String { return AXAttrResult(value: s, status: .ok) }
        if let u = val as? URL { return AXAttrResult(value: u.absoluteString, status: .ok) }
        if let nsu = val as? NSURL, let s = nsu.absoluteString {
            return AXAttrResult(value: s, status: .ok)
        }
        return AXAttrResult(value: nil, status: .absent)
    }

    private static func decodeBool(_ raw: AnyObject?) -> AXAttrResult<Bool> {
        let (val, st) = decodeBatchSlot(raw)
        guard st == .ok, let val else { return AXAttrResult(value: nil, status: st) }
        if let b = val as? Bool { return AXAttrResult(value: b, status: .ok) }
        if let n = val as? NSNumber { return AXAttrResult(value: n.boolValue, status: .ok) }
        return AXAttrResult(value: nil, status: .absent)
    }

    private static func decodeInt(_ raw: AnyObject?) -> AXAttrResult<Int> {
        let (val, st) = decodeBatchSlot(raw)
        guard st == .ok, let val else { return AXAttrResult(value: nil, status: st) }
        if let i = val as? Int { return AXAttrResult(value: i, status: .ok) }
        if let n = val as? NSNumber { return AXAttrResult(value: n.intValue, status: .ok) }
        return AXAttrResult(value: nil, status: .absent)
    }

    private static func decodeFrame(posRaw: AnyObject?, sizeRaw: AnyObject?) -> CGRect? {
        let (pObj, pSt) = decodeBatchSlot(posRaw)
        let (sObj, sSt) = decodeBatchSlot(sizeRaw)
        guard pSt == .ok, sSt == .ok, let p = pObj, let s = sObj,
              CFGetTypeID(p) == AXValueGetTypeID(),
              CFGetTypeID(s) == AXValueGetTypeID() else {
            return nil
        }
        var pt = CGPoint.zero
        var sz = CGSize.zero
        guard AXValueGetValue(p as! AXValue, .cgPoint, &pt),
              AXValueGetValue(s as! AXValue, .cgSize, &sz) else {
            return nil
        }
        return CGRect(origin: pt, size: sz)
    }

    func belongsToPid(_ expectedPid: pid_t) -> Bool {
        var pid: pid_t = 0
        return AXUIElementGetPid(element, &pid) == .success && pid == expectedPid
    }

    func readBatchedAttrs() -> BatchedNodeAttrs {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var valuesRef: CFArray?
        let err = AXUIElementCopyMultipleAttributeValues(
            element,
            Self.batchedMetadataCFAttrs,
            AXCopyMultipleAttributeOptions(rawValue: 0),
            &valuesRef
        )
        guard err == .success, let arr = valuesRef as? [AnyObject], arr.count == Self.batchedMetadataAttrs.count else {
            return BatchedNodeAttrs(
                role: .error, subrole: .error, title: .error, description: .error,
                help: .error, identifier: .error, placeholder: .error,
                enabled: .error, selected: .error, expanded: .error, focused: .error,
                frame: nil, url: .error, cmdChar: .error, cmdModifiers: .error,
                hasReadError: true
            )
        }
        let role = Self.decodeString(arr[0])
        let subrole = Self.decodeString(arr[1])
        let title = Self.decodeString(arr[2])
        let description = Self.decodeString(arr[3])
        let help = Self.decodeString(arr[4])
        let identifier = Self.decodeString(arr[5])
        let placeholder = Self.decodeString(arr[6])
        let enabled = Self.decodeBool(arr[7])
        let selected = Self.decodeBool(arr[8])
        let expanded = Self.decodeBool(arr[9])
        let focused = Self.decodeBool(arr[10])
        let rect = Self.decodeFrame(posRaw: arr[11], sizeRaw: arr[12])
        let url = Self.decodeString(arr[13])
        let cmdChar = Self.decodeString(arr[14])
        let cmdModifiers = Self.decodeInt(arr[15])
        let anyErr = role.status == .error || subrole.status == .error || title.status == .error
            || description.status == .error || identifier.status == .error
        return BatchedNodeAttrs(
            role: role,
            subrole: subrole,
            title: title,
            description: description,
            help: help,
            identifier: identifier,
            placeholder: placeholder,
            enabled: enabled,
            selected: selected,
            expanded: expanded,
            focused: focused,
            frame: rect,
            url: url,
            cmdChar: cmdChar,
            cmdModifiers: cmdModifiers,
            hasReadError: anyErr
        )
    }

    func stringAttributeWithStatus(_ attr: String) -> (String?, AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attr as CFString, &value)
        if err == .success {
            if let s = value as? String { return (s, .ok) }
            if let u = value as? URL { return (u.absoluteString, .ok) }
            if let nsu = value as? NSURL { return (nsu.absoluteString, .ok) }
        }
        return (nil, Self.mapStatus(err))
    }

    func displayValueWithStatus(role: String, maxLen: Int) -> (String?, AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, kAXValueAttribute as CFString, &value)
        let status = Self.mapStatus(err)
        guard err == .success, let raw = value else {
            return (nil, status)
        }
        if let s = raw as? String {
            return (String(s.prefix(maxLen)), status)
        }
        if let b = raw as? Bool {
            return (b ? "on" : "off", status)
        }
        if let n = raw as? NSNumber {
            if role == "AXCheckBox" || role == "AXRadioButton" {
                return (n.boolValue ? "on" : "off", status)
            }
            return (String(n.stringValue.prefix(maxLen)), status)
        }
        return (nil, status)
    }

    /// Checks whether a secure field is non-empty without exposing its value or length.
    /// Prefers `kAXNumberOfCharactersAttribute` so password bytes are never copied across Mach IPC.
    func secureFieldIsFilled() -> Bool {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var countRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(element, kAXNumberOfCharactersAttribute as CFString, &countRef) == .success,
           let n = countRef as? NSNumber
        {
            return n.intValue > 0
        }
        var rawRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(element, kAXValueAttribute as CFString, &rawRef) == .success,
           let s = rawRef as? String
        {
            return !s.isEmpty
        }
        return false
    }

    func frame() -> CGRect? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var valuesRef: CFArray?
        let attrs: CFArray = [kAXPositionAttribute, kAXSizeAttribute] as CFArray
        let err = AXUIElementCopyMultipleAttributeValues(
            element,
            attrs,
            AXCopyMultipleAttributeOptions(rawValue: 0),
            &valuesRef
        )
        guard err == .success, let arr = valuesRef as? [AnyObject], arr.count == 2 else {
            return nil
        }
        return Self.decodeFrame(posRaw: arr[0], sizeRaw: arr[1])
    }

    func childrenWithStatus() -> ([any AXNode], AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, kAXChildrenAttribute as CFString, &raw)
        let status = Self.mapStatus(err)
        guard err == .success, let list = raw as? [AXUIElement] else {
            return ([], status)
        }
        return (list.map { RealAXNode(element: $0, timeoutSeconds: timeoutSeconds) }, status)
    }

    /// Prefers `AXVisibleChildren` or `AXVisibleRows` when exposed and non-empty so large
    /// virtualized lists (e.g., Finder) inspect on-screen items first.
    func visibleOrAllChildrenWithStatus() -> ([any AXNode], AXAttrStatus) {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        for attr in [kAXVisibleChildrenAttribute, kAXVisibleRowsAttribute] {
            var raw: CFTypeRef?
            let err = AXUIElementCopyAttributeValue(element, attr as CFString, &raw)
            if err == .success, let list = raw as? [AXUIElement], !list.isEmpty {
                return (list.map { RealAXNode(element: $0, timeoutSeconds: timeoutSeconds) }, .ok)
            }
        }
        return childrenWithStatus()
    }

    func parentNode() -> (any AXNode)? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXParentAttribute as CFString, &raw) == .success,
              let p = raw,
              CFGetTypeID(p) == AXUIElementGetTypeID() else {
            return nil
        }
        return RealAXNode(element: p as! AXUIElement, timeoutSeconds: timeoutSeconds)
    }

    /// Resolves linked label text strictly from `AXTitleUIElement` then `AXLabelUIElements`.
    func linkedLabelText(expectedPid: pid_t) -> String? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var titleElRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(element, kAXTitleUIElementAttribute as CFString, &titleElRef) == .success,
           let el = titleElRef,
           CFGetTypeID(el) == AXUIElementGetTypeID()
        {
            let node = RealAXNode(element: el as! AXUIElement, timeoutSeconds: timeoutSeconds)
            if node.belongsToPid(expectedPid), let text = Self.extractLabelFromNode(node), !text.isEmpty {
                return text
            }
        }
        var labelElsRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(element, "AXLabelUIElements" as CFString, &labelElsRef) == .success,
           let list = labelElsRef as? [AXUIElement]
        {
            var parts: [String] = []
            for el in list.prefix(4) {
                let node = RealAXNode(element: el, timeoutSeconds: timeoutSeconds)
                if node.belongsToPid(expectedPid), let text = Self.extractLabelFromNode(node), !text.isEmpty {
                    parts.append(text)
                }
            }
            if !parts.isEmpty {
                return parts.joined(separator: " ")
            }
        }
        return nil
    }

    private static func extractLabelFromNode(_ node: RealAXNode) -> String? {
        let attrs = node.readBatchedAttrs()
        let lowRole = HandsPolicy.asciiLower(attrs.role.value ?? "")
        let lowSub = HandsPolicy.asciiLower(attrs.subrole.value ?? "")
        if AXEngine.secureRoleTokens.contains(lowRole) || AXEngine.secureRoleTokens.contains(lowSub) {
            return nil
        }
        if let t = attrs.title.value, !t.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return AXEngine.cleanDisplayText(t, maxLen: 200)
        }
        if let d = attrs.description.value, !d.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return AXEngine.cleanDisplayText(d, maxLen: 200)
        }
        if AXEngine.staticTextRoles.contains(attrs.role.value ?? ""),
           let v = node.displayValueWithStatus(role: attrs.role.value ?? "", maxLen: 200).0,
           !v.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        {
            return AXEngine.cleanDisplayText(v, maxLen: 200)
        }
        return nil
    }

    func defaultButton() -> (any AXNode)? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXDefaultButtonAttribute as CFString, &raw) == .success,
              let btn = raw,
              CFGetTypeID(btn) == AXUIElementGetTypeID() else {
            return nil
        }
        return RealAXNode(element: btn as! AXUIElement, timeoutSeconds: timeoutSeconds)
    }

    func cancelButton() -> (any AXNode)? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXCancelButtonAttribute as CFString, &raw) == .success,
              let btn = raw,
              CFGetTypeID(btn) == AXUIElementGetTypeID() else {
            return nil
        }
        return RealAXNode(element: btn as! AXUIElement, timeoutSeconds: timeoutSeconds)
    }

    func closeButton() -> (any AXNode)? {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXCloseButtonAttribute as CFString, &raw) == .success,
              let btn = raw,
              CFGetTypeID(btn) == AXUIElementGetTypeID() else {
            return nil
        }
        return RealAXNode(element: btn as! AXUIElement, timeoutSeconds: timeoutSeconds)
    }

    func isEdited() -> Bool {
        AXUIElementSetMessagingTimeout(element, timeoutSeconds)
        var raw: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, "AXEdited" as CFString, &raw) == .success,
              let val = raw else {
            return false
        }
        if let b = val as? Bool { return b }
        if let n = val as? NSNumber { return n.boolValue }
        return false
    }

    func isEqualNode(_ other: any AXNode) -> Bool {
        guard let rhs = other as? RealAXNode else { return false }
        return CFEqual(element, rhs.element)
    }
}

/// Decodable JSON representation of a fixture AX tree node under `helper/Fixtures/`.
struct JSONAXFixture: Decodable {
    let bundleId: String
    let teamId: String
    let windowTitle: String
    let pid: Int32
    let root: JSONAXNodeData

    enum CodingKeys: String, CodingKey {
        case bundleId = "bundle_id"
        case teamId = "team_id"
        case windowTitle = "window_title"
        case pid
        case root
    }
}

struct JSONAXNodeData: Decodable {
    let id: String?
    let pid: Int32?
    let role: String
    let subrole: String?
    let title: String?
    let description: String?
    let help: String?
    let identifier: String?
    let placeholder: String?
    let value: String?
    let url: String?
    let enabled: Bool?
    let selected: Bool?
    let expanded: Bool?
    let focused: Bool?
    let edited: Bool?
    let cmdChar: String?
    let cmdModifiers: Int?
    let frame: [Double]?
    let defaultButtonId: String?
    let cancelButtonId: String?
    let closeButtonId: String?
    let titleUIElementId: String?
    let labelUIElementIds: [String]?
    let axError: Bool?
    let children: [JSONAXNodeData]?
    let visibleChildren: [JSONAXNodeData]?

    enum CodingKeys: String, CodingKey {
        case id, pid, role, subrole, title, description, help, identifier, placeholder
        case value, url, enabled, selected, expanded, focused, edited, frame, children
        case cmdChar = "cmd_char"
        case cmdModifiers = "cmd_modifiers"
        case defaultButtonId = "default_button_id"
        case cancelButtonId = "cancel_button_id"
        case closeButtonId = "close_button_id"
        case titleUIElementId = "title_ui_element_id"
        case labelUIElementIds = "label_ui_element_ids"
        case axError = "ax_error"
        case visibleChildren = "visible_children"
    }
}

/// Offline JSON-tree test adapter implementing `AXNode` without requiring live Accessibility access.
final class JSONAXNode: AXNode {
    let id: String?
    let pid: pid_t
    let role: String
    let subrole: String?
    let title: String?
    let axDescription: String?
    let help: String?
    let identifier: String?
    let placeholder: String?
    let value: String?
    let url: String?
    let enabled: Bool?
    let selected: Bool?
    let expanded: Bool?
    let focused: Bool?
    let edited: Bool
    let cmdChar: String?
    let cmdModifiers: Int?
    let rect: CGRect?
    let defaultButtonId: String?
    let cancelButtonId: String?
    let closeButtonId: String?
    let titleUIElementId: String?
    let labelUIElementIds: [String]
    let axError: Bool
    private var _children: [JSONAXNode] = []
    private var _visibleChildren: [JSONAXNode]?
    weak var parent: JSONAXNode?
    weak var rootRef: JSONAXNode?

    var children: [JSONAXNode] { _children }

    init(data: JSONAXNodeData, inheritedPid: pid_t, parent: JSONAXNode? = nil, rootRef: JSONAXNode? = nil) {
        let resolvedPid = data.pid ?? inheritedPid
        self.id = data.id
        self.pid = resolvedPid
        self.role = data.role
        self.subrole = data.subrole
        self.title = data.title
        self.axDescription = data.description
        self.help = data.help
        self.identifier = data.identifier
        self.placeholder = data.placeholder
        self.value = data.value
        self.url = data.url
        self.enabled = data.enabled
        self.selected = data.selected
        self.expanded = data.expanded
        self.focused = data.focused
        self.edited = data.edited ?? false
        self.cmdChar = data.cmdChar
        self.cmdModifiers = data.cmdModifiers
        if let f = data.frame, f.count == 4 {
            self.rect = CGRect(x: f[0], y: f[1], width: f[2], height: f[3])
        } else {
            self.rect = nil
        }
        self.defaultButtonId = data.defaultButtonId
        self.cancelButtonId = data.cancelButtonId
        self.closeButtonId = data.closeButtonId
        self.titleUIElementId = data.titleUIElementId
        self.labelUIElementIds = data.labelUIElementIds ?? []
        self.axError = data.axError ?? false
        self.parent = parent
        let effectiveRoot = rootRef ?? self
        self.rootRef = effectiveRoot
        self._children = (data.children ?? []).map {
            JSONAXNode(data: $0, inheritedPid: resolvedPid, parent: self, rootRef: effectiveRoot)
        }
        self._visibleChildren = data.visibleChildren?.map {
            JSONAXNode(data: $0, inheritedPid: resolvedPid, parent: self, rootRef: effectiveRoot)
        }
    }

    func findNode(byId targetId: String) -> JSONAXNode? {
        if id == targetId { return self }
        for child in _children {
            if let found = child.findNode(byId: targetId) {
                return found
            }
        }
        if let vis = _visibleChildren {
            for child in vis {
                if let found = child.findNode(byId: targetId) {
                    return found
                }
            }
        }
        return nil
    }

    func belongsToPid(_ expectedPid: pid_t) -> Bool {
        pid == expectedPid
    }

    func readBatchedAttrs() -> BatchedNodeAttrs {
        if axError {
            return BatchedNodeAttrs(
                role: .error, subrole: .error, title: .error, description: .error,
                help: .error, identifier: .error, placeholder: .error,
                enabled: .error, selected: .error, expanded: .error, focused: .error,
                frame: nil, url: .error, cmdChar: .error, cmdModifiers: .error,
                hasReadError: true
            )
        }
        func optStr(_ v: String?) -> AXAttrResult<String> {
            v.map { AXAttrResult(value: $0, status: .ok) } ?? .absent
        }
        func optBool(_ v: Bool?) -> AXAttrResult<Bool> {
            v.map { AXAttrResult(value: $0, status: .ok) } ?? .absent
        }
        func optInt(_ v: Int?) -> AXAttrResult<Int> {
            v.map { AXAttrResult(value: $0, status: .ok) } ?? .absent
        }
        return BatchedNodeAttrs(
            role: AXAttrResult(value: role, status: .ok),
            subrole: optStr(subrole),
            title: optStr(title),
            description: optStr(axDescription),
            help: optStr(help),
            identifier: optStr(identifier),
            placeholder: optStr(placeholder),
            enabled: optBool(enabled),
            selected: optBool(selected),
            expanded: optBool(expanded),
            focused: optBool(focused),
            frame: rect,
            url: optStr(url),
            cmdChar: optStr(cmdChar),
            cmdModifiers: optInt(cmdModifiers),
            hasReadError: false
        )
    }

    func stringAttributeWithStatus(_ attr: String) -> (String?, AXAttrStatus) {
        if axError { return (nil, .error) }
        let raw: String?
        switch attr {
        case kAXRoleAttribute: raw = role
        case kAXSubroleAttribute: raw = subrole
        case kAXTitleAttribute: raw = title
        case kAXDescriptionAttribute: raw = axDescription
        case kAXHelpAttribute: raw = help
        case kAXIdentifierAttribute: raw = identifier
        case kAXPlaceholderValueAttribute: raw = placeholder
        case kAXURLAttribute: raw = url
        case kAXMenuItemCmdCharAttribute: raw = cmdChar
        default: raw = nil
        }
        if let raw { return (raw, .ok) }
        return (nil, .absent)
    }

    func displayValueWithStatus(role: String, maxLen: Int) -> (String?, AXAttrStatus) {
        if axError { return (nil, .error) }
        guard let v = value else { return (nil, .absent) }
        return (String(v.prefix(maxLen)), .ok)
    }

    func secureFieldIsFilled() -> Bool {
        !(value ?? "").isEmpty
    }

    func frame() -> CGRect? {
        rect
    }

    func childrenWithStatus() -> ([any AXNode], AXAttrStatus) {
        if axError { return ([], .error) }
        return (_children, .ok)
    }

    func visibleOrAllChildrenWithStatus() -> ([any AXNode], AXAttrStatus) {
        if axError { return ([], .error) }
        if let vis = _visibleChildren, !vis.isEmpty {
            return (vis, .ok)
        }
        return (_children, .ok)
    }

    func parentNode() -> (any AXNode)? {
        parent
    }

    func linkedLabelText(expectedPid: pid_t) -> String? {
        let searchRoot = rootRef ?? self
        if let tid = titleUIElementId,
           let node = searchRoot.findNode(byId: tid),
           node.belongsToPid(expectedPid)
        {
            let text = node.title ?? node.value ?? node.axDescription
            if let text, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                return AXEngine.cleanDisplayText(text, maxLen: 200)
            }
        }
        if !labelUIElementIds.isEmpty {
            var parts: [String] = []
            for lid in labelUIElementIds.prefix(4) {
                if let node = searchRoot.findNode(byId: lid),
                   node.belongsToPid(expectedPid),
                   let text = node.title ?? node.value ?? node.axDescription,
                   !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                {
                    parts.append(AXEngine.cleanDisplayText(text, maxLen: 200))
                }
            }
            if !parts.isEmpty {
                return parts.joined(separator: " ")
            }
        }
        return nil
    }

    func defaultButton() -> (any AXNode)? {
        guard let targetId = defaultButtonId else { return nil }
        return findNode(byId: targetId)
    }

    func cancelButton() -> (any AXNode)? {
        guard let targetId = cancelButtonId else { return nil }
        return findNode(byId: targetId)
    }

    func closeButton() -> (any AXNode)? {
        guard let targetId = closeButtonId else { return nil }
        return findNode(byId: targetId)
    }

    func isEdited() -> Bool {
        edited
    }

    func isEqualNode(_ other: any AXNode) -> Bool {
        guard let rhs = other as? JSONAXNode else { return false }
        return self === rhs
    }
}

struct SnapshotWalkOutput {
    let elementsJson: [[String: Any]]
    let textsJson: [[String: Any]]
    let indexedMap: [UInt32: IndexedElement]
    let treeNode: [String: Any]?
    let truncated: Bool
    let truncatedBy: [String]
    let readMode: String
    let focusedIndex: Int?
}

extension AXEngine {
    // MARK: - Low-Level AX Readers

    func setAXTimeout(_ element: AXUIElement) {
        AXUIElementSetMessagingTimeout(element, axTimeoutSeconds)
    }

    /// Guards against out-of-process XPC (`NSRemoteView` / `AXRemoteUIElement`) crossings.
    func elementBelongsToPid(_ el: AXUIElement, _ expectedPid: pid_t) -> Bool {
        var pid: pid_t = 0
        return AXUIElementGetPid(el, &pid) == .success && pid == expectedPid
    }

    func hasPopulatedElectronTree(_ appElement: AXUIElement, expectedPid: pid_t) -> Bool {
        let windows = axWindows(of: appElement, expectedPid: expectedPid)
        for win in windows {
            setAXTimeout(win)
            if let children = axAttribute(win, kAXChildrenAttribute) as? [AXUIElement], !children.isEmpty {
                for child in children.prefix(32) where elementBelongsToPid(child, expectedPid) {
                    setAXTimeout(child)
                    let role = axString(child, kAXRoleAttribute) ?? ""
                    if role == "AXWebArea" {
                        return true
                    }
                    if let grand = axAttribute(child, kAXChildrenAttribute) as? [AXUIElement], !grand.isEmpty {
                        return true
                    }
                }
            }
        }
        return false
    }

    func axAttributeWithStatus(_ element: AXUIElement, _ attr: String) -> (CFTypeRef?, AXError) {
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attr as CFString, &value)
        return (err == .success ? value : nil, err)
    }

    func axAttribute(_ element: AXUIElement, _ attr: String) -> CFTypeRef? {
        axAttributeWithStatus(element, attr).0
    }

    func axString(_ element: AXUIElement, _ attr: String) -> String? {
        axAttribute(element, attr) as? String
    }

    /// Returns `nil` when the boolean attribute cannot be read so security checks can fail closed.
    func axBool(_ element: AXUIElement, _ attr: String) -> Bool? {
        guard let raw = axAttribute(element, attr) else { return nil }
        if let b = raw as? Bool { return b }
        if let n = raw as? NSNumber { return n.boolValue }
        return nil
    }

    func axFrame(_ element: AXUIElement) -> CGRect? {
        RealAXNode(element: element, timeoutSeconds: axTimeoutSeconds).frame()
    }

    static func frameHash(for rect: CGRect?) -> String {
        guard let rect else { return "none" }
        let spec = "\(Int(rect.origin.x.rounded())),\(Int(rect.origin.y.rounded())),\(Int(rect.size.width.rounded())),\(Int(rect.size.height.rounded()))"
        let digest = SHA256.hash(data: Data(spec.utf8))
        return digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    static func isSecureAttrs(_ attrs: BatchedNodeAttrs) -> Bool {
        let role = HandsPolicy.asciiLower(attrs.role.value ?? "")
        if secureRoleTokens.contains(role) { return true }
        let subrole = HandsPolicy.asciiLower(attrs.subrole.value ?? "")
        if secureRoleTokens.contains(subrole) { return true }
        return false
    }

    func isSingleSecureNode(_ node: any AXNode) -> Bool {
        Self.isSecureAttrs(node.readBatchedAttrs())
    }

    func isSingleSecureElement(_ element: AXUIElement) -> Bool {
        isSingleSecureNode(RealAXNode(element: element, timeoutSeconds: axTimeoutSeconds))
    }

    func containsSecureChildNode(_ node: any AXNode, remainingDepth: Int) -> Bool {
        guard remainingDepth > 0 else { return false }
        let (children, _) = node.childrenWithStatus()
        for child in children.prefix(64) {
            if isSingleSecureNode(child) {
                return true
            }
            if remainingDepth > 1 && containsSecureChildNode(child, remainingDepth: remainingDepth - 1) {
                return true
            }
        }
        return false
    }

    func containsSecureChild(_ element: AXUIElement, remainingDepth: Int) -> Bool {
        containsSecureChildNode(
            RealAXNode(element: element, timeoutSeconds: axTimeoutSeconds),
            remainingDepth: remainingDepth
        )
    }

    /// Returns `true` if `element` itself, any ancestor up to `maxTreeDepth + 4` levels, or
    /// (for container roles) any direct child/grandchild is an `AXSecureTextField` / password input.
    func isSecureElementOrDescendant(_ element: AXUIElement) -> Bool {
        var current: AXUIElement? = element
        for _ in 0..<(maxTreeDepth + 4) {
            guard let el = current else { break }
            setAXTimeout(el)
            if isSingleSecureElement(el) {
                return true
            }
            guard let parent = axAttribute(el, kAXParentAttribute),
                  CFGetTypeID(parent) == AXUIElementGetTypeID() else {
                break
            }
            current = (parent as! AXUIElement)
        }
        let role = axString(element, kAXRoleAttribute) ?? ""
        if Self.secureContainerRoles.contains(role) && containsSecureChild(element, remainingDepth: 2) {
            return true
        }
        return false
    }

    func defaultButton(of container: AXUIElement) -> AXUIElement? {
        guard let raw = axAttribute(container, kAXDefaultButtonAttribute),
              CFGetTypeID(raw) == AXUIElementGetTypeID() else {
            return nil
        }
        return (raw as! AXUIElement)
    }

    func enclosingSheet(
        of element: AXUIElement,
        window: AXUIElement,
        expectedPid: pid_t
    ) -> AXUIElement? {
        var current: AXUIElement? = element
        for _ in 0..<(maxTreeDepth + 4) {
            guard let el = current, elementBelongsToPid(el, expectedPid) else { break }
            setAXTimeout(el)
            let role = axString(el, kAXRoleAttribute) ?? ""
            if role == "AXSheet" {
                return el
            }
            if CFEqual(el, window) {
                break
            }
            guard let parent = axAttribute(el, kAXParentAttribute),
                  CFGetTypeID(parent) == AXUIElementGetTypeID() else {
                break
            }
            current = (parent as! AXUIElement)
        }
        return nil
    }

    func collectDefaultButtons(
        for element: AXUIElement,
        window: AXUIElement,
        expectedPid: pid_t
    ) -> (sheet: AXUIElement?, buttons: [AXUIElement]) {
        var buttons: [AXUIElement] = []
        if let winBtn = defaultButton(of: window), elementBelongsToPid(winBtn, expectedPid) {
            buttons.append(winBtn)
        }
        let sheet = enclosingSheet(of: element, window: window, expectedPid: expectedPid)
        if let s = sheet, let sheetBtn = defaultButton(of: s), elementBelongsToPid(sheetBtn, expectedPid) {
            buttons.append(sheetBtn)
        }
        return (sheet, buttons)
    }

    func focusedOrMainWindow(
        of appElement: AXUIElement,
        expectedPid: pid_t,
        fallbackWindows: [AXUIElement]
    ) -> AXUIElement? {
        for attr in [kAXFocusedWindowAttribute, kAXMainWindowAttribute] {
            if let raw = axAttribute(appElement, attr),
               CFGetTypeID(raw) == AXUIElementGetTypeID() {
                let win = raw as! AXUIElement
                if elementBelongsToPid(win, expectedPid) {
                    setAXTimeout(win)
                    return win
                }
            }
        }
        if let first = fallbackWindows.first {
            setAXTimeout(first)
            return first
        }
        return nil
    }

    /// Fail-closed minimized check: returns `true` when minimized OR when `AXMinimized` cannot be read.
    func isWindowMinimizedFailClosed(_ window: AXUIElement) -> Bool {
        axBool(window, kAXMinimizedAttribute) != false
    }

    func axWindows(of appElement: AXUIElement, expectedPid: pid_t) -> [AXUIElement] {
        guard let raw = axAttribute(appElement, kAXWindowsAttribute) as? [AXUIElement] else {
            return []
        }
        return raw.filter { elementBelongsToPid($0, expectedPid) }
    }

    func findWindow(appElement: AXUIElement, expectedPid: pid_t, query: String) -> (AXUIElement, String)? {
        let windows = axWindows(of: appElement, expectedPid: expectedPid)
        if windows.isEmpty { return nil }
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            let first = windows[0]
            setAXTimeout(first)
            return (first, axString(first, kAXTitleAttribute) ?? "")
        }
        if let idx = Int(trimmed), idx >= 0, idx < windows.count {
            let w = windows[idx]
            setAXTimeout(w)
            return (w, axString(w, kAXTitleAttribute) ?? "")
        }
        for w in windows {
            setAXTimeout(w)
            let title = axString(w, kAXTitleAttribute) ?? ""
            if title == trimmed || title.localizedCaseInsensitiveContains(trimmed) {
                return (w, title)
            }
        }
        return nil
    }

    func findVerticalScrollBar(
        in element: AXUIElement,
        expectedPid: pid_t,
        depth: Int
    ) -> AXUIElement? {
        if depth > maxTreeDepth { return nil }
        guard elementBelongsToPid(element, expectedPid) else { return nil }
        setAXTimeout(element)
        let role = axString(element, kAXRoleAttribute) ?? ""
        if role == "AXScrollBar" {
            let orientation = axString(element, kAXOrientationAttribute) ?? ""
            if orientation.isEmpty || orientation == kAXVerticalOrientationValue {
                return element
            }
        }
        if let children = axAttribute(element, kAXChildrenAttribute) as? [AXUIElement] {
            for child in children.prefix(64) {
                if let bar = findVerticalScrollBar(in: child, expectedPid: expectedPid, depth: depth + 1) {
                    return bar
                }
            }
        }
        return nil
    }

    // MARK: - Read Verbs & Readable Snapshot v2

    func runApps(args: [String: Any]) throws -> [String: Any] {
        let rawList = args["allowlist"] as? [[String: Any]] ?? []
        var specs: [AllowlistSpec] = []
        for row in rawList {
            guard let b = row["bundle_id"] as? String,
                  let t = row["team_id"] as? String else { continue }
            specs.append(AllowlistSpec(
                bundleId: b,
                teamId: t,
                electron: row["electron"] as? Bool ?? false,
                allowBrowser: row["allow_browser"] as? Bool ?? false
            ))
        }

        var verifiedApps: [[String: Any]] = []
        for running in NSWorkspace.shared.runningApplications {
            guard !running.isTerminated, running.activationPolicy == .regular else { continue }
            guard let bid = running.bundleIdentifier, !bid.isEmpty else { continue }
            guard let spec = specs.first(where: { HandsPolicy.asciiEqualIgnoreCase($0.bundleId, bid) }) else {
                continue
            }
            if let verified = try? HandsPolicy.verifyLiveProcess(
                pid: running.processIdentifier,
                expectedBundleId: spec.bundleId,
                expectedTeamId: spec.teamId,
                electronHint: spec.electron,
                allowBrowser: spec.allowBrowser
            ) {
                verifiedApps.append([
                    "bundle_id": verified.bundleId,
                    "team_id": verified.teamId,
                    "is_apple_platform": verified.isApplePlatform,
                    "name": verified.localizedName,
                    "executable": verified.executableName,
                    "pid": Int(verified.pid),
                    "electron": verified.isElectron,
                    "frontmost": running.isActive,
                ])
            }
        }
        return ["apps": verifiedApps]
    }

    func runWindows(spec: AllowlistSpec) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let proc = try HandsPolicy.findAndVerifyApp(
            bundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron,
            allowBrowser: spec.allowBrowser
        )
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        let procKey = ProcessKey(pid: proc.pid, startStamp: proc.startStamp)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: true) {
            return yield
        }
        defer { releaseManualAXIfUnused(for: procKey) }

        let windows = axWindows(of: appEl, expectedPid: proc.pid)
        var out: [[String: Any]] = []
        for (idx, w) in windows.enumerated() {
            setAXTimeout(w)
            var row: [String: Any] = [
                "index": idx,
                "title": axString(w, kAXTitleAttribute) ?? "",
                "minimized": isWindowMinimizedFailClosed(w),
                "main": axBool(w, kAXMainAttribute) ?? false,
            ]
            if let frame = axFrame(w) {
                row["frame"] = [
                    "x": Int(frame.origin.x.rounded()),
                    "y": Int(frame.origin.y.rounded()),
                    "w": Int(frame.size.width.rounded()),
                    "h": Int(frame.size.height.rounded()),
                ]
            }
            out.append(row)
        }
        return [
            "bundle_id": proc.bundleId,
            "windows": out,
        ]
    }

    private static func isUnlabeledWrapper(_ attrs: BatchedNodeAttrs, childCount: Int) -> Bool {
        guard childCount == 1 else { return false }
        let role = attrs.role.value ?? ""
        guard role == "AXGroup" || role == "AXUnknown" else { return false }
        let hasLabel = !(attrs.title.value ?? "").isEmpty
            || !(attrs.description.value ?? "").isEmpty
            || !(attrs.identifier.value ?? "").isEmpty
        return !hasLabel
    }

    private static func approxDictBytes(_ dict: [String: Any]) -> Int {
        if let data = try? JSONSerialization.data(withJSONObject: dict, options: []) {
            return data.count + 2
        }
        return 128
    }

    /// Walks an `AXNode` tree (live `RealAXNode` or offline `JSONAXNode`) using batched attribute
    /// reads, semantic wrapper depth collapse, secure-field stubs (zero value/length), Luhn redaction,
    /// `read_text` gating, and explicit `truncated_by` accounting.
    func walkSnapshotNodes(
        root: any AXNode,
        expectedPid: pid_t,
        bundleId: String,
        teamId: String,
        windowTitle: String,
        includeTree: Bool,
        readText: Bool = false,
        maxReplyBytesOverride: Int? = nil
    ) -> SnapshotWalkOutput {
        let replyCap = maxReplyBytesOverride ?? maxSnapshotReplyBytes
        let deadline = Date().addingTimeInterval(maxSnapshotSeconds)
        var visited = 0
        var nextIdx: UInt32 = 0
        var indexedMap: [UInt32: IndexedElement] = [:]
        var elementsJson: [[String: Any]] = []
        var textsJson: [[String: Any]] = []
        var truncatedReasons: Set<String> = []
        var focusedIndex: Int?
        var estimatedBytes = 512

        var initialDefaultButtons: [any AXNode] = []
        if let winBtn = root.defaultButton(), winBtn.belongsToPid(expectedPid) {
            initialDefaultButtons.append(winBtn)
        }

        func walk(
            _ node: any AXNode,
            rawDepth: Int,
            semanticDepth: Int,
            activeDefaults: [any AXNode],
            precedingStaticText: String?
        ) -> (tree: [String: Any]?, staticText: String?) {
            if Date() >= deadline {
                truncatedReasons.insert("time")
                return (nil, nil)
            }
            if rawDepth > maxTreeDepth || semanticDepth > maxSemanticTreeDepth {
                truncatedReasons.insert("depth")
                return (nil, nil)
            }
            if visited >= maxVisitedNodes {
                truncatedReasons.insert("nodes")
                return (nil, nil)
            }
            if estimatedBytes >= replyCap {
                truncatedReasons.insert("reply_size")
                return (nil, nil)
            }
            // Refuse out-of-process XPC (`NSRemoteView` / `AXRemoteUIElement`) nodes.
            guard node.belongsToPid(expectedPid) else {
                truncatedReasons.insert("other_process")
                return (nil, nil)
            }
            visited += 1

            let attrs = node.readBatchedAttrs()
            if attrs.hasReadError {
                truncatedReasons.insert("ax_error")
            }
            let role = attrs.role.value ?? ""
            let subrole = attrs.subrole.value ?? ""

            // Secure field stub: index + label + filled: bool ONLY (ZERO value, ZERO length, never descend).
            if Self.isSecureAttrs(attrs) {
                guard nextIdx < UInt32(maxIndexedElements) else {
                    truncatedReasons.insert("nodes")
                    return (nil, nil)
                }
                let linked = node.linkedLabelText(expectedPid: expectedPid) ?? ""
                let rawTitle = attrs.title.value ?? ""
                let desc = attrs.description.value ?? ""
                let help = attrs.help.value ?? ""
                let ident = attrs.identifier.value ?? ""
                let labelFrom = !linked.isEmpty ? linked : (precedingStaticText ?? "")
                let resolvedLabel = !rawTitle.isEmpty ? rawTitle
                    : (!desc.isEmpty ? desc
                        : (!linked.isEmpty ? linked
                            : (!help.isEmpty ? help : (!labelFrom.isEmpty ? labelFrom : ident))))
                let cleanLabel = Self.cleanDisplayText(resolvedLabel, maxLen: 200)
                let filled = node.secureFieldIsFilled()
                let idx = nextIdx
                let stub: [String: Any] = [
                    "index": Int(idx),
                    "role": role.isEmpty ? "AXSecureTextField" : role,
                    "subrole": subrole,
                    "label": cleanLabel,
                    "secure": true,
                    "filled": filled,
                ]
                let cost = Self.approxDictBytes(stub)
                if estimatedBytes + cost > replyCap {
                    truncatedReasons.insert("reply_size")
                    return (nil, nil)
                }
                nextIdx += 1
                estimatedBytes += cost
                let stubWitness = ElementWitness(
                    role: role.isEmpty ? "AXSecureTextField" : role,
                    subrole: subrole,
                    title: cleanLabel,
                    label: cleanLabel,
                    linkedLabel: linked,
                    description: "",
                    identifier: ident,
                    frameHash: Self.frameHash(for: attrs.frame),
                    isDefaultButton: false
                )
                if let real = node as? RealAXNode {
                    indexedMap[idx] = IndexedElement(
                        index: idx,
                        witness: stubWitness,
                        element: real.element,
                        isSecure: true
                    )
                }
                if attrs.focused.value == true {
                    focusedIndex = Int(idx)
                }
                elementsJson.append(stub)
                return (includeTree ? ["role": role, "index": Int(idx), "secure": true] : nil, nil)
            }

            var nextDefaults = activeDefaults
            if role == "AXSheet",
               let sheetBtn = node.defaultButton(),
               sheetBtn.belongsToPid(expectedPid)
            {
                nextDefaults.append(sheetBtn)
            }

            let linked = node.linkedLabelText(expectedPid: expectedPid) ?? ""
            let labelFrom = !linked.isEmpty ? linked : (precedingStaticText ?? "")
            let witness = computeWitnessFromBatched(
                node: node,
                attrs: attrs,
                linkedLabel: linked,
                defaultButtons: nextDefaults
            )

            // Emit readable static text when `readText == true` (Luhn redacted, 2,000 char cap).
            var ownStaticText: String?
            if Self.staticTextRoles.contains(role) {
                let (valRaw, valSt) = node.displayValueWithStatus(role: role, maxLen: readText ? 2000 : 200)
                if valSt == .error {
                    truncatedReasons.insert("ax_error")
                }
                let rawText = (valRaw?.isEmpty == false) ? valRaw! : (attrs.title.value ?? "")
                let cleaned = Self.redactLuhnCardNumbers(Self.cleanDisplayText(rawText, maxLen: readText ? 2000 : 200))
                if !cleaned.isEmpty {
                    ownStaticText = String(cleaned.prefix(200))
                    if readText {
                        let row: [String: Any] = ["role": role, "text": cleaned]
                        let cost = Self.approxDictBytes(row)
                        if estimatedBytes + cost > replyCap {
                            truncatedReasons.insert("reply_size")
                        } else {
                            estimatedBytes += cost
                            textsJson.append(row)
                        }
                    }
                }
            }

            var assignedIndex: UInt32?
            if Self.interactiveRoles.contains(witness.role),
               !(Self.secureContainerRoles.contains(witness.role) && containsSecureChildNode(node, remainingDepth: 2))
            {
                if nextIdx >= UInt32(maxIndexedElements) {
                    truncatedReasons.insert("nodes")
                } else {
                    let idx = nextIdx
                    let wh = witness.witnessHash(
                        bundleId: bundleId,
                        teamId: teamId,
                        windowTitle: windowTitle
                    )
                    var elDict: [String: Any] = [
                        "index": Int(idx),
                        "role": witness.role,
                        "subrole": witness.subrole,
                        "title": witness.title,
                        "label": witness.label,
                        "description": witness.description,
                        "identifier": witness.identifier,
                        "frame_hash": witness.frameHash,
                        "is_default_button": witness.isDefaultButton,
                        "window_title": windowTitle,
                        "witness_hash": wh,
                    ]
                    if !labelFrom.isEmpty {
                        elDict["label_from"] = Self.cleanDisplayText(labelFrom, maxLen: 200)
                    }
                    if let ph = attrs.placeholder.value, !ph.isEmpty {
                        elDict["placeholder"] = Self.cleanDisplayText(ph, maxLen: 200)
                    }
                    var stateDict: [String: Bool] = [:]
                    if attrs.enabled.value == true { stateDict["enabled"] = true }
                    if attrs.selected.value == true { stateDict["selected"] = true }
                    if attrs.expanded.value == true { stateDict["expanded"] = true }
                    if attrs.focused.value == true {
                        stateDict["focused"] = true
                        focusedIndex = Int(idx)
                    }
                    if !stateDict.isEmpty {
                        elDict["state"] = stateDict
                    }
                    if readText && Self.valueFieldRoles.contains(witness.role) {
                        let (valRaw, valSt) = node.displayValueWithStatus(role: witness.role, maxLen: 500)
                        if valSt == .error {
                            truncatedReasons.insert("ax_error")
                        }
                        if let v = valRaw, !v.isEmpty {
                            let redacted = Self.redactLuhnCardNumbers(Self.cleanDisplayText(v, maxLen: 500))
                            elDict["value"] = redacted
                        }
                    }
                    let cost = Self.approxDictBytes(elDict)
                    if estimatedBytes + cost > replyCap {
                        truncatedReasons.insert("reply_size")
                    } else {
                        nextIdx += 1
                        assignedIndex = idx
                        estimatedBytes += cost
                        if let real = node as? RealAXNode {
                            indexedMap[idx] = IndexedElement(
                                index: idx,
                                witness: witness,
                                element: real.element,
                                isSecure: false
                            )
                        }
                        elementsJson.append(elDict)
                    }
                }
            }

            var childNodes: [[String: Any]] = []
            let (children, childStatus) = node.visibleOrAllChildrenWithStatus()
            if childStatus == .error {
                truncatedReasons.insert("ax_error")
            }
            let wrapper = Self.isUnlabeledWrapper(attrs, childCount: children.count)
            let nextSemanticDepth = wrapper ? semanticDepth : semanticDepth + 1
            var lastStaticInGroup: String?
            for child in children {
                if Date() >= deadline {
                    truncatedReasons.insert("time")
                    break
                }
                if visited >= maxVisitedNodes {
                    truncatedReasons.insert("nodes")
                    break
                }
                if estimatedBytes >= replyCap {
                    truncatedReasons.insert("reply_size")
                    break
                }
                let childRes = walk(
                    child,
                    rawDepth: rawDepth + 1,
                    semanticDepth: nextSemanticDepth,
                    activeDefaults: nextDefaults,
                    precedingStaticText: lastStaticInGroup
                )
                if let st = childRes.staticText {
                    lastStaticInGroup = st
                }
                if let treeChild = childRes.tree, includeTree {
                    childNodes.append(treeChild)
                }
            }
            guard includeTree else { return (nil, ownStaticText) }
            var outNode: [String: Any] = [
                "role": witness.role,
                "title": witness.title,
            ]
            if let idx = assignedIndex {
                outNode["index"] = Int(idx)
            }
            if !childNodes.isEmpty {
                outNode["children"] = childNodes
            }
            return (outNode, ownStaticText)
        }

        let rootRes = walk(root, rawDepth: 0, semanticDepth: 0, activeDefaults: initialDefaultButtons, precedingStaticText: nil)
        let sortedReasons = truncatedReasons.sorted()
        return SnapshotWalkOutput(
            elementsJson: elementsJson,
            textsJson: textsJson,
            indexedMap: indexedMap,
            treeNode: rootRes.tree,
            truncated: !sortedReasons.isEmpty,
            truncatedBy: sortedReasons,
            readMode: readText ? "full" : "labels_only",
            focusedIndex: focusedIndex
        )
    }

    func runSnapshot(
        spec: AllowlistSpec,
        callerKey: String,
        windowQuery: String,
        includeTree: Bool,
        readText: Bool = false
    ) throws -> [String: Any] {
        if let handoff = preflightActiveDisplay() { return handoff }
        try requireAccessibilityTrust()
        let proc = try HandsPolicy.findAndVerifyApp(
            bundleId: spec.bundleId,
            expectedTeamId: spec.teamId,
            electronHint: spec.electron,
            allowBrowser: spec.allowBrowser
        )
        let appEl = AXUIElementCreateApplication(proc.pid)
        setAXTimeout(appEl)
        let procKey = ProcessKey(pid: proc.pid, startStamp: proc.startStamp)
        if let yield = ensureElectronManualAX(proc: proc, appElement: appEl, waitForTree: true) {
            return yield
        }
        var keptSnapshot = false
        defer {
            if !keptSnapshot {
                releaseManualAXIfUnused(for: procKey)
            }
        }

        guard let (windowEl, windowTitle) = findWindow(
            appElement: appEl,
            expectedPid: proc.pid,
            query: windowQuery
        ) else {
            return [
                "handoff": true,
                "reason": "window_not_found",
                "window": windowQuery,
            ]
        }
        guard axString(windowEl, kAXRoleAttribute) != nil else {
            return [
                "handoff": true,
                "reason": "ref_stale",
                "window": windowTitle,
            ]
        }
        if isWindowMinimizedFailClosed(windowEl) {
            return [
                "handoff": true,
                "reason": "window_minimized",
                "window": windowTitle,
            ]
        }

        let rootNode = RealAXNode(element: windowEl, timeoutSeconds: axTimeoutSeconds)
        let walked = walkSnapshotNodes(
            root: rootNode,
            expectedPid: proc.pid,
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            windowTitle: windowTitle,
            includeTree: includeTree,
            readText: readText
        )

        let snapId = UUID().uuidString.lowercased()
        let stored = StoredSnapshot(
            snapshotId: snapId,
            callerKey: callerKey,
            pid: proc.pid,
            startStamp: proc.startStamp,
            bundleId: proc.bundleId,
            teamId: proc.teamId,
            electron: proc.isElectron,
            allowBrowser: spec.allowBrowser,
            windowTitle: windowTitle,
            windowElement: windowEl,
            elements: walked.indexedMap
        )
        storeSnapshot(stored)
        keptSnapshot = true

        var out: [String: Any] = [
            "snapshot_id": snapId,
            "bundle_id": proc.bundleId,
            "app_name": proc.localizedName,
            "window": windowTitle,
            "window_title": windowTitle,
            "elements": walked.elementsJson,
            "read": walked.readMode,
            "truncated": walked.truncated,
            "truncated_by": walked.truncatedBy,
        ]
        if let focused = walked.focusedIndex {
            out["focused_index"] = focused
        }
        if readText && !walked.textsJson.isEmpty {
            out["texts"] = walked.textsJson
        }
        if includeTree, let tree = walked.treeNode {
            out["tree"] = tree
        }
        return out
    }
}
